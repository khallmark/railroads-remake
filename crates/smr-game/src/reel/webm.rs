//! Feral's WebM films. Keep only the current video frame and read the Vorbis
//! soundtrack separately, so the menu can loop without reloading its audio.
use super::{Clip, Relaxed, Shared, Source};
use lewton::{audio, header, samples::InterleavedSamples};
use matroska_demuxer::{Frame, MatroskaFile};
use oxideav_core::{CodecId, Decoder, Packet, TimeBase, VideoFrame};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

enum Video {
    Vp8(Box<oxideav_vp8::Vp8Decoder>, Option<VideoFrame>),
    Vp9(sk_vpx_sys::Decoder),
}

pub(super) struct Webm {
    path: PathBuf,
    file: MatroskaFile<BufReader<File>>,
    track: u64,
    size: (u16, u16),
    duration: f64,
    video: Video,
}

impl Webm {
    pub(super) fn open(path: &Path) -> Option<Self> {
        let file = MatroskaFile::open(BufReader::new(File::open(path).ok()?)).ok()?;
        let t = file.tracks().iter().find(|t| t.video().is_some())?;
        let video = match t.codec_id() {
            "V_VP8" => Video::Vp8(Box::new(oxideav_vp8::Vp8Decoder::new(CodecId("vp8".into()))), None),
            "V_VP9" => Video::Vp9(sk_vpx_sys::Decoder::new().ok()?),
            _ => return None,
        };
        let v = t.video()?;
        let size = (u16::try_from(v.pixel_width().get()).ok()?, u16::try_from(v.pixel_height().get()).ok()?);
        if size.0 > 4096 || size.1 > 4096 {
            return None;
        }
        let duration = t.default_duration().map_or(1. / 30., |n| n.get() as f64 * 1e-9);
        Some(Self { path: path.to_owned(), track: t.track_number().get(), size, duration, video, file })
    }
}

impl Source for Webm {
    fn restart(&mut self) -> Option<()> {
        *self = Self::open(&self.path)?;
        Some(())
    }

    fn next(&mut self) -> Option<(f64, f64)> {
        let mut f = Frame::default();
        while self.file.next_frame(&mut f).ok()? {
            if f.track != self.track {
                continue;
            }
            match &mut self.video {
                Video::Vp9(dec) => {
                    if !dec.decode(&f.data).ok()? {
                        continue;
                    }
                }
                Video::Vp8(dec, last) => {
                    let packet = Packet::new(0, TimeBase::new(1, 1000), std::mem::take(&mut f.data));
                    dec.send_packet(&packet).ok()?;
                    match dec.receive_frame() {
                        Ok(oxideav_core::Frame::Video(v)) => *last = Some(v),
                        Err(oxideav_core::Error::NeedMore) => continue,
                        _ => return None,
                    }
                }
            }
            let tick = self.file.info().timestamp_scale().get() as f64 * 1e-9;
            return Some((f.timestamp as f64 * tick, f.duration.map_or(self.duration, |d| d as f64 * tick)));
        }
        None
    }

    fn picture(&self, rgba: &mut Vec<u8>) -> Option<(u16, u16)> {
        let (planes, full) = match &self.video {
            Video::Vp9(dec) => {
                let f = dec.frame()?;
                if !matches!(f.format, sk_vpx_sys::Format::I420) || (f.width, f.height) != (self.size.0.into(), self.size.1.into()) {
                    return None;
                }
                (f.planes.map(|p| (p.data, p.stride)), f.full_range)
            }
            Video::Vp8(_, Some(f)) if f.planes.len() >= 3 => {
                (std::array::from_fn(|i| (f.planes[i].data.as_slice(), f.planes[i].stride)), false)
            }
            _ => return None,
        };
        convert(self.size, planes, full, rgba)?;
        Some(self.size)
    }

    fn clip(&mut self, shared: &Shared) -> Option<Clip> {
        let mut file = MatroskaFile::open(BufReader::new(File::open(&self.path).ok()?)).ok()?;
        let track = file.tracks().iter().find(|t| t.codec_id() == "A_VORBIS")?;
        let number = track.track_number().get();
        let (id, setup) = headers(track.codec_private()?)?;
        let id = header::read_header_ident(id).ok()?;
        let setup = header::read_header_setup(setup, id.audio_channels, (id.blocksize_0, id.blocksize_1)).ok()?;
        let mut previous = audio::PreviousWindowRight::new();
        let mut samples = Vec::new();
        let mut f = Frame::default();
        while file.next_frame(&mut f).ok()? {
            if shared.left.load(Relaxed) {
                return None;
            }
            if f.track == number {
                let block: InterleavedSamples<i16> = audio::read_audio_packet_generic(&id, &setup, &f.data, &mut previous).ok()?;
                samples.extend(block.samples);
            }
        }
        Clip::new(samples, id.audio_channels.into(), id.audio_sample_rate)
    }
}

// Xiph lacing gives the lengths of the identification and comment headers.
// The setup header takes the rest of CodecPrivate.
fn headers(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut bytes = data.strip_prefix(&[2])?.iter();
    let mut length = || {
        let mut n = 0usize;
        loop {
            let b = *bytes.next()?;
            n += usize::from(b);
            if b != 255 {
                return Some(n);
            }
        }
    };
    let id = length()?;
    let comment = length()?;
    let (first, rest) = bytes.as_slice().split_at_checked(id)?;
    Some((first, rest.get(comment..)?))
}

// BT.601, planar 4:2:0. The decoders can pad each row independently.
fn convert(size: (u16, u16), planes: [(&[u8], usize); 3], full: bool, out: &mut Vec<u8>) -> Option<()> {
    let (w, h) = (usize::from(size.0), usize::from(size.1));
    let row = |i: usize, y: usize, n: usize| {
        let (data, stride) = planes[i];
        data.get(y.checked_mul(stride)?..)?.get(..n)
    };
    out.clear();
    out.reserve(w * h * 4);
    let (offset, scale, rv, gu, gv, bu) = if full { (0, 256, 359, 88, 183, 454) } else { (16, 298, 409, 100, 208, 516) };
    let byte = |v: i32| ((v + 128) >> 8).clamp(0, 255) as u8;
    for y in 0..h {
        let luma = row(0, y, w)?;
        let u = row(1, y / 2, w.div_ceil(2))?;
        let v = row(2, y / 2, w.div_ceil(2))?;
        for (x, &l) in luma.iter().enumerate() {
            let c = scale * (i32::from(l) - offset);
            let d = i32::from(u[x / 2]) - 128;
            let e = i32::from(v[x / 2]) - 128;
            out.extend_from_slice(&[byte(c + rv * e), byte(c - gu * d - gv * e), byte(c + bu * d), 255]);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laced_headers() {
        let mut bytes = vec![2, 1, 255, 1, 42];
        bytes.extend([0; 256]);
        bytes.push(99);
        assert_eq!(headers(&bytes), Some((&[42][..], &[99][..])));
        assert_eq!(headers(&bytes[..10]), None);
        assert_eq!(headers(&[2, 255]), None);
    }

    #[test]
    fn studio_levels_and_padded_rows() {
        let mut out = Vec::new();
        convert((2, 2), [(&[16, 235, 0, 235, 16], 3), (&[128], 1), (&[128], 1)], false, &mut out).unwrap();
        assert_eq!(out, [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255]);
    }

    #[test]
    #[ignore = "needs the Mac game"]
    fn mac_films_play_to_the_end() {
        let root = smr_game::world::install_dir();
        for name in ["feral", "2kg_ntsc", "firaxislogosplash", "legal", "railroad_tycoon_intro_640x480", "rr_menu"] {
            let path = super::super::film_path(&root, name);
            let mut film = Webm::open(&path).unwrap_or_else(|| panic!("cannot open {name}"));
            let info = film.file.info();
            let expected = info.duration().unwrap() * info.timestamp_scale().get() as f64 * 1e-9;
            let mut rgba = Vec::new();
            let mut end = 0.;
            let mut frames = 0;
            while let Some((at, duration)) = film.next() {
                film.picture(&mut rgba).unwrap();
                end = at + duration;
                frames += 1;
            }
            eprintln!("{name}: {:?}, {frames} frames, {end:.3}/{expected:.3}s", film.size);
            assert!(frames > 1 && (end - expected).abs() < 0.25, "{name}");
            assert!(film.clip(&Shared::default()).is_some(), "{name} audio");
            film.restart().unwrap();
            assert!(film.next().unwrap().0 < 0.1);
        }
    }
}
