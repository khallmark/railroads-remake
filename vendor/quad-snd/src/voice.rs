//! Sounds that change while they play: loudness, side and speed (railroads-re). They go to the
//! audio context opened last, next to its ordinary sounds.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};

/// Frames a second of what goes out.
const RATE: f32 = 44100.0;

static OPEN: Mutex<Option<mpsc::Sender<Message>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(0);
/// Everything plays, nothing is heard.
static HUSHED: AtomicBool = AtomicBool::new(false);
/// No sound device is opened at all.
static DISABLED: AtomicBool = AtomicBool::new(false);

/// Nothing is heard from now on (checks).
pub fn hush() {
    HUSHED.store(true, Ordering::Relaxed);
}

/// Do not open a sound device at all (headless).
pub fn disable() {
    DISABLED.store(true, Ordering::Relaxed);
}

pub(crate) fn disabled() -> bool {
    DISABLED.load(Ordering::Relaxed)
}

enum Message {
    Play(State),
    Set(u32, Tone),
    Stop(u32),
    Silence,
}

fn send(message: Message) {
    if let Some(tx) = OPEN.lock().unwrap().as_ref() {
        let _ = tx.send(message);
    }
}

/// How a voice sounds: loudness on the left and on the right, how fast it runs (1 = as recorded,
/// 0 = held), and how loud it goes into the echo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub sides: [f32; 2],
    pub speed: f32,
    pub echo: f32,
}

impl Tone {
    fn levels(&self) -> [f32; 3] {
        [self.sides[0], self.sides[1], self.echo]
    }
}

/// 16-bit samples as they were recorded, one or two a frame.
#[derive(Debug)]
struct Recording {
    samples: Vec<i16>,
    channels: usize,
    rate: f32,
}

/// A sound ready to be played. Its memory goes with the last clone of it and the last voice.
#[derive(Clone, Debug)]
pub struct Clip(Arc<Recording>);

impl Clip {
    pub fn new(samples: Vec<i16>, channels: usize, rate: u32) -> Option<Self> {
        let good = (1..=2).contains(&channels) && rate > 0 && samples.len() >= channels;
        good.then(|| Self(Arc::new(Recording { samples, channels, rate: rate as f32 })))
    }

    /// A PCM WAV file of 8 or 16 bits.
    pub fn wav(bytes: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        let long = |at: usize| Some(u32::from(word(at)?) | u32::from(word(at + 2)?) << 16);
        if bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
            return None;
        }
        let (mut at, mut form) = (12, None);
        loop {
            let len = long(at + 4)? as usize;
            match bytes.get(at..at + 4)? {
                b"fmt " if word(at + 8)? == 1 => form = Some((word(at + 10)? as usize, long(at + 12)?, word(at + 22)?)),
                b"data" => {
                    let data = &bytes[at + 8..(at + 8).saturating_add(len).min(bytes.len())];
                    let (channels, rate, bits) = form?;
                    let samples = match bits {
                        8 => data.iter().map(|&b| (i16::from(b) - 128) << 8).collect(),
                        16 => data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect(),
                        _ => return None,
                    };
                    return Self::new(samples, channels, rate);
                }
                _ => {}
            }
            at += 8 + len + len % 2;
        }
    }

    /// Frames a second at speed 1.
    pub fn rate(&self) -> f32 {
        self.0.rate
    }

    /// Seconds at speed 1.
    pub fn secs(&self) -> f32 {
        (self.0.samples.len() / self.0.channels) as f32 / self.0.rate
    }
}

/// Goes on until [`Voice::stop`] or, when it does not go round, its end.
#[derive(Debug)]
pub struct Voice(u32);

pub fn play(clip: &Clip, looped: bool, tone: Tone) -> Voice {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    send(Message::Play(State { id, clip: clip.clone(), looped, at: 0.0, tone, levels: tone.levels(), ending: false }));
    Voice(id)
}

/// Stops all that play now.
pub fn silence() {
    send(Message::Silence);
}

impl Voice {
    pub fn set(&self, tone: Tone) {
        send(Message::Set(self.0, tone));
    }

    pub fn stop(self) {
        send(Message::Stop(self.0));
    }
}

#[derive(Debug)]
struct State {
    id: u32,
    clip: Clip,
    looped: bool,
    /// Frame it has got to.
    at: f64,
    tone: Tone,
    /// Loudness left, right and in the echo at the end of the last buffer: changes are spread over
    /// the next one.
    levels: [f32; 3],
    ending: bool,
}

impl State {
    /// Adds itself to `buffer` and, one value a frame, to what echoes; false once it is over.
    fn mix(&mut self, buffer: &mut [f32], wet: &mut [f32]) -> bool {
        let Recording { samples, channels, rate } = &*self.clip.0;
        let (count, long) = (buffer.len() / 2, samples.len() / channels);
        let target = if self.ending { [0.0; 3] } else { self.tone.levels() };
        let step = f64::from(self.tone.speed * rate / RATE);
        if step == 0.0 && self.levels == [0.0; 3] && target == [0.0; 3] {
            return !self.ending;
        }
        for (k, (out, wet)) in buffer.chunks_exact_mut(2).zip(wet).enumerate() {
            if self.at >= long as f64 {
                if !self.looped {
                    return false;
                }
                self.at %= long as f64;
            }
            let (i, part) = (self.at as usize, self.at.fract() as f32);
            let next = if i + 1 < long { i + 1 } else if self.looped { 0 } else { i };
            let along = (k + 1) as f32 / count as f32;
            let level = |c: usize| self.levels[c] + (target[c] - self.levels[c]) * along;
            for c in 0..2 {
                let [a, b] = [i, next].map(|f| f32::from(samples[f * channels + c.min(channels - 1)]) / 32768.0);
                let v = a + (b - a) * part;
                out[c] += v * level(c);
                *wet += v * 0.5 * level(2);
            }
            self.at += step;
        }
        self.levels = target;
        !self.ending
    }
}

/// What comes out of it went in as long ago as it is.
struct Line {
    ring: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(secs: f32) -> Self {
        Self { ring: vec![0.0; (secs * RATE).round() as usize], at: 0 }
    }

    /// Takes one value out and puts back what `back` makes of it.
    fn turn(&mut self, back: impl FnOnce(f32) -> f32) -> f32 {
        let out = self.ring[self.at];
        self.ring[self.at] = back(out);
        self.at = (self.at + 1) % self.ring.len();
        out
    }
}

/// The room every voice echoes in, as the original's library makes a forest (of Mss32.dll 7.0): a wait, a low pass, four combs side by side and two
/// all-passes in a row.
struct Echo {
    wait: Line,
    /// Its last two frames, before and after the low pass.
    low: [f32; 4],
    combs: [Line; 4],
    passes: [Line; 2],
    /// Frames until nothing of it is left.
    rings: usize,
}

impl Echo {
    /// Seconds before it comes, and until a thousandth of it is left.
    const WAIT: f32 = 0.088;
    const TIME: f32 = 3.145;
    /// How little it dims high tones.
    const DAMPING: f32 = 0.472;
    const COMBS: [f32; 4] = [0.0297, 0.0371, 0.0411, 0.0437];
    const PASSES: [f32; 2] = [0.005, 0.0017];
    const PASS: f32 = 0.7;

    fn new() -> Self {
        Self { wait: Line::new(Self::WAIT), low: [0.0; 4], combs: Self::COMBS.map(Line::new), passes: Self::PASSES.map(Line::new), rings: 0 }
    }

    /// Adds the echo of `wet` to `buffer`.
    fn mix(&mut self, wet: &[f32], buffer: &mut [f32]) {
        if wet.iter().any(|w| *w != 0.0) {
            self.rings = ((Self::WAIT + Self::TIME + 0.1) * RATE) as usize;
        }
        if self.rings == 0 {
            return;
        }
        let c = 1.0 / (Self::DAMPING * std::f32::consts::FRAC_PI_8).tan();
        let root = std::f32::consts::SQRT_2 * c;
        let b = 1.0 / (1.0 + root + c * c);
        let (a1, a2) = (2.0 * b * (1.0 - c * c), b * (1.0 - root + c * c));
        let keep = Self::COMBS.map(|secs| 0.001f32.powf(secs / Self::TIME));
        for (wet, out) in wet.iter().zip(buffer.chunks_exact_mut(2)) {
            let x = self.wait.turn(|_| *wet);
            let [x1, x2, y1, y2] = self.low;
            let y = b * (x + 2.0 * x1 + x2) - a1 * y1 - a2 * y2;
            self.low = [x, x1, y, y1];
            let sum: f32 = self.combs.iter_mut().zip(keep).map(|(line, keep)| line.turn(|v| keep * v + y)).sum();
            let v = self.passes[0].turn(|v| Self::PASS * v + sum);
            let mid = v - Self::PASS * (Self::PASS * v + sum);
            let v = self.passes[1].turn(|v| Self::PASS * v + 0.25 * mid);
            for (out, share) in out.iter_mut().zip([0.25, 0.15]) {
                *out += v - Self::PASS * (Self::PASS * v + share * mid);
            }
        }
        self.rings = self.rings.saturating_sub(wet.len());
        if self.rings == 0 {
            *self = Self::new();
        }
    }
}

/// The voices of one audio context.
pub(crate) struct Voices {
    rx: mpsc::Receiver<Message>,
    playing: Vec<State>,
    echo: Echo,
    wet: Vec<f32>,
}

impl Voices {
    pub fn open() -> Self {
        let (tx, rx) = mpsc::channel();
        *OPEN.lock().unwrap() = Some(tx);
        Self { rx, playing: Vec::new(), echo: Echo::new(), wet: Vec::new() }
    }

    /// Adds them to `buffer`.
    pub fn mix(&mut self, buffer: &mut [f32]) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Play(state) => self.playing.push(state),
                Message::Set(id, tone) => {
                    if let Some(v) = self.playing.iter_mut().find(|v| v.id == id) {
                        v.tone = tone;
                    }
                }
                Message::Stop(id) => {
                    if let Some(v) = self.playing.iter_mut().find(|v| v.id == id) {
                        v.ending = true;
                    }
                }
                Message::Silence => self.playing.iter_mut().for_each(|v| v.ending = true),
            }
        }
        let Self { playing, echo, wet, .. } = self;
        wet.clear();
        wet.resize(buffer.len() / 2, 0.0);
        playing.retain_mut(|v| v.mix(buffer, wet));
        echo.mix(wet, buffer);
        if HUSHED.load(Ordering::Relaxed) {
            buffer.fill(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Clip, Echo, RATE, State, Tone};

    // The machines that run the tests have no sound card.
    #[test]
    #[cfg(target_os = "linux")]
    fn sounds_end_without_a_sound_card() {
        let _open = crate::AudioContext::new();
        let clip = Clip::new(vec![0; 4410], 1, 44100).unwrap();
        super::play(&clip, false, Tone { sides: [1.0; 2], speed: 1.0, echo: 0.0 });
        // a voice holds its clip for as long as it plays
        let playing = || std::sync::Arc::strong_count(&clip.0) > 1;
        assert!(playing());
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while playing() && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!playing());
    }

    #[test]
    fn voices_run_at_their_speed_and_change_smoothly() {
        let ramp = Clip::new((0..8).map(|i| i * 4096).collect(), 1, 44100).unwrap();
        let voice = |looped, speed, sides| {
            let tone = Tone { sides, speed, echo: 0.0 };
            State { id: 0, clip: ramp.clone(), looped, at: 0.0, tone, levels: tone.levels(), ending: false }
        };
        let wet = &mut [0.0; 6];
        // in steps of the ramp
        let heard = |b: &[f32]| b.iter().map(|v| v * 8.0).collect::<Vec<_>>();
        let left = |b: &[f32]| b.chunks(2).map(|c| c[0] * 8.0).collect::<Vec<_>>();
        let mut out = [0.0; 8];
        assert!(voice(false, 1.5, [1.0, 0.5]).mix(&mut out, wet));
        assert_eq!(heard(&out), [0.0, 0.0, 1.5, 0.75, 3.0, 1.5, 4.5, 2.25]);
        // round and round, or over at the end
        let mut out = [0.0; 12];
        assert!(voice(true, 2.0, [1.0; 2]).mix(&mut out, wet));
        assert_eq!(left(&out), [0.0, 2.0, 4.0, 6.0, 0.0, 2.0]);
        assert!(!voice(false, 2.0, [1.0; 2]).mix(&mut [0.0; 12], wet));
        // stopped: down to nothing within the buffer
        let mut v = voice(true, 0.0, [1.0; 2]);
        (v.at, v.ending) = (1.0, true);
        let mut out = [0.0; 8];
        assert!(!v.mix(&mut out, wet));
        assert_eq!(left(&out), [0.75, 0.5, 0.25, 0.0]);
        // silent and held: it stays where it is
        assert!(voice(true, 0.0, [0.0; 2]).mix(&mut [0.0; 8], wet));
    }

    #[test]
    fn wav_files_are_kept_as_they_are() {
        let wav = |rate: u32, channels: u16, bits: u16, data: &[u8]| {
            let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
            b.extend(channels.to_le_bytes());
            b.extend(rate.to_le_bytes());
            b.extend((rate * u32::from(channels * bits / 8)).to_le_bytes());
            b.extend((channels * bits / 8).to_le_bytes());
            b.extend(bits.to_le_bytes());
            b.extend(b"data");
            b.extend((data.len() as u32).to_le_bytes());
            b.extend(data);
            b
        };
        let two = Clip::wav(&wav(44100, 2, 16, &[1, 0, 2, 0, 3, 0, 4, 0])).unwrap();
        assert_eq!((&two.0.samples[..], two.0.channels, two.rate()), (&[1, 2, 3, 4][..], 2, 44100.0));
        let one = Clip::wav(&wav(22050, 1, 8, &[128, 255, 0])).unwrap();
        assert_eq!((&one.0.samples[..], one.0.channels, one.secs()), (&[0, 127 << 8, -128 << 8][..], 1, 3.0 / 22050.0));
        // at half the rate every frame lasts for two
        let mut out = [0.0; 8];
        let (tone, mut wet) = (Tone { sides: [1.0; 2], speed: 1.0, echo: 0.5 }, [0.0; 4]);
        State { id: 0, clip: one, looped: false, at: 0.0, tone, levels: tone.levels(), ending: false }.mix(&mut out, &mut wet);
        assert!((out[2] - 127.0 / 256.0).abs() < 1e-6 && out[2] == out[3], "{out:?}");
        assert_eq!(wet, [0.0, 2.0, 4.0, 6.0].map(|k| out[k as usize] * 0.5));
    }

    #[test]
    fn echoes_come_late_and_die_away() {
        let mut echo = Echo::new();
        let frames = |secs: f32| (secs * RATE) as usize;
        // a click, then silence
        let mut wet = vec![0.0; frames(4.0)];
        wet[0] = 1.0;
        let mut out = vec![0.0; wet.len() * 2];
        echo.mix(&wet, &mut out);
        let loud = |from: f32, to: f32, side: usize| {
            let part = &out[frames(from) * 2..frames(to) * 2];
            (part.iter().skip(side).step_by(2).map(|v| v * v).sum::<f32>() / frames(to - from) as f32).sqrt()
        };
        assert_eq!(loud(0.0, 0.117, 0), 0.0, "the wait and the shortest comb");
        let first = loud(0.12, 0.42, 0);
        assert!(first > 0.0);
        // to a tenth in a third of its time, on both sides
        for side in 0..2 {
            let fall = loud(0.12 + Echo::TIME / 3.0, 0.42 + Echo::TIME / 3.0, side) / loud(0.12, 0.42, side);
            assert!((fall - 0.1).abs() < 0.02, "{fall}");
        }
        assert_ne!(loud(0.12, 0.42, 1), first);
        assert_eq!(echo.rings, 0);
    }
}
