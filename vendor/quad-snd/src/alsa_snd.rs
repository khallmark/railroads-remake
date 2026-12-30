// roughly based on http://equalarea.com/paul/alsa-audio.html

use crate::{error::Error, PlaySoundParams};

use quad_alsa_sys as sys;

use std::sync::mpsc;

pub use crate::mixer::Playback;

mod consts {
    pub const DEVICES: &[&str] = &["default\0", "pipewire\0"];
    pub const RATE: u32 = 44100;
    pub const CHANNELS: u32 = 2;
    pub const PCM_BUFFER_SIZE: ::std::os::raw::c_ulong = 4096;
}

/// The sound card, ready to play, or what is wrong with it.
unsafe fn setup_pcm_device() -> Result<*mut sys::snd_pcm_t, &'static str> {
    let mut pcm_handle = std::ptr::null_mut();

    // Open the PCM device in playback mode
    if !consts::DEVICES.iter().any(|device| {
        sys::snd_pcm_open(
            &mut pcm_handle,
            device.as_ptr() as _,
            sys::SND_PCM_STREAM_PLAYBACK,
            0,
        ) >= 0
    }) {
        return Err("no device to play on");
    }

    let ready = setup_params(pcm_handle);
    if ready.is_err() {
        sys::snd_pcm_close(pcm_handle);
    }
    ready.map(|()| pcm_handle)
}

unsafe fn setup_params(pcm_handle: *mut sys::snd_pcm_t) -> Result<(), &'static str> {
    let done = |code: ::std::os::raw::c_int, what| if code < 0 { Err(what) } else { Ok(()) };

    let mut hw_params: *mut sys::snd_pcm_hw_params_t = std::ptr::null_mut();
    done(sys::snd_pcm_hw_params_malloc(&mut hw_params), "no memory")?;
    let mut rate = consts::RATE;
    let set = done(sys::snd_pcm_hw_params_any(pcm_handle, hw_params), "no way to play")
        .and_then(|()| done(sys::snd_pcm_hw_params_set_access(pcm_handle, hw_params, sys::SND_PCM_ACCESS_RW_INTERLEAVED), "interleaved mode"))
        .and_then(|()| done(sys::snd_pcm_hw_params_set_format(pcm_handle, hw_params, sys::SND_PCM_FORMAT_FLOAT_LE), "the format"))
        .and_then(|()| done(sys::snd_pcm_hw_params_set_buffer_size(pcm_handle, hw_params, consts::PCM_BUFFER_SIZE), "the size of the buffer"))
        .and_then(|()| done(sys::snd_pcm_hw_params_set_channels(pcm_handle, hw_params, consts::CHANNELS), "two channels"))
        .and_then(|()| done(sys::snd_pcm_hw_params_set_rate_near(pcm_handle, hw_params, &mut rate, std::ptr::null_mut()), "the rate"))
        .and_then(|()| done(sys::snd_pcm_hw_params(pcm_handle, hw_params), "the settings together"));
    sys::snd_pcm_hw_params_free(hw_params);
    set?;

    // tell ALSA that we'll start the device ourselves
    let mut sw_params: *mut sys::snd_pcm_sw_params_t = std::ptr::null_mut();
    done(sys::snd_pcm_sw_params_malloc(&mut sw_params), "no memory")?;
    let set = done(sys::snd_pcm_sw_params_current(pcm_handle, sw_params), "the software settings")
        .and_then(|()| done(sys::snd_pcm_sw_params_set_start_threshold(pcm_handle, sw_params, 0), "the start mode"))
        .and_then(|()| done(sys::snd_pcm_sw_params(pcm_handle, sw_params), "the software settings"));
    sys::snd_pcm_sw_params_free(sw_params);
    set?;

    done(sys::snd_pcm_prepare(pcm_handle), "the start")
}

unsafe fn audio_thread(mut mixer: crate::mixer::Mixer) {
    let mut buffer: Vec<f32> = vec![0.0; consts::PCM_BUFFER_SIZE as usize * 2];

    let problem = match setup_pcm_device() {
        Ok(pcm_handle) => play(pcm_handle, &mut mixer, &mut buffer),
        Err(what) => what,
    };

    // Without a sound card the sounds still run, and end when they should; only nobody hears them.
    eprintln!("no sound: {problem}");
    let time = std::time::Duration::from_secs_f64(consts::PCM_BUFFER_SIZE as f64 / consts::RATE as f64);
    loop {
        mixer.fill_audio_buffer(&mut buffer, consts::PCM_BUFFER_SIZE as usize);
        std::thread::sleep(time);
    }
}

/// Plays until the card is gone; returns what happened to it.
unsafe fn play(pcm_handle: *mut sys::snd_pcm_t, mixer: &mut crate::mixer::Mixer, buffer: &mut [f32]) -> &'static str {
    loop {
        // Wait for PCM to be ready for next write (no timeout)
        let ready = sys::snd_pcm_wait(pcm_handle, -1);
        if ready < 0 && sys::snd_pcm_recover(pcm_handle, ready, 1) < 0 {
            break;
        }

        let frames_to_deliver = consts::PCM_BUFFER_SIZE as i64;

        // ask mixer to fill the buffer
        mixer.fill_audio_buffer(buffer, frames_to_deliver as usize);

        // send filled buffer back to alsa
        let frames_writen = sys::snd_pcm_writei(
            pcm_handle,
            buffer.as_ptr() as *const _,
            frames_to_deliver as _,
        );
        if frames_writen < 0 && sys::snd_pcm_recover(pcm_handle, frames_writen as _, 1) < 0 {
            break;
        }
    }
    sys::snd_pcm_close(pcm_handle);
    "the sound card is gone"
}

pub struct AudioContext {
    pub(crate) mixer_ctrl: crate::mixer::MixerControl,
}

impl AudioContext {
    pub fn new() -> AudioContext {
        if crate::voice::disabled() {
            return AudioContext {
                mixer_ctrl: crate::mixer::MixerControl::disabled(),
            };
        }
        use crate::mixer::Mixer;

        let (mixer_builder, mixer_ctrl) = Mixer::new();
        std::thread::spawn(move || unsafe {
            audio_thread(mixer_builder.build());
        });

        AudioContext { mixer_ctrl }
    }
}

pub struct Sound {
    sound_id: u32,
}

impl Sound {
    pub fn load(ctx: &AudioContext, data: &[u8]) -> Sound {
        let sound_id = ctx.mixer_ctrl.load(data);

        Sound { sound_id }
    }

    pub fn play(&self, ctx: &AudioContext, params: PlaySoundParams) -> Playback {
        ctx.mixer_ctrl.play(self.sound_id, params)
    }

    pub fn stop(&self, ctx: &AudioContext) {
        ctx.mixer_ctrl.stop_all(self.sound_id);
    }

    pub fn set_volume(&self, ctx: &AudioContext, volume: f32) {
        ctx.mixer_ctrl.set_volume_all(self.sound_id, volume);
    }

    pub fn delete(&self, ctx: &AudioContext) {
        ctx.mixer_ctrl.delete(self.sound_id);
    }
}
