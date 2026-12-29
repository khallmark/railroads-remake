//! A film on the screen, over all of it. It is read, and its sound played, on a thread of its own:
//! it goes on whatever the menu does, and the menu never waits for it.

use crate::options::Options;
use crate::pace::{self, next_frame};
use macroquad::prelude::*;
use quad_snd::voice::{self, Clip, Tone};
use smr_game::film::Film;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Reel {
    shared: Arc<Shared>,
    texture: Option<Texture2D>,
}

struct Picture {
    size: (u16, u16),
    rgba: Vec<u8>,
}

#[derive(Default)]
struct Shared {
    /// The newest picture, until it is on the screen; and the room of an old one, to be used again.
    newest: Mutex<Option<Picture>>,
    room: Mutex<Vec<u8>>,
    /// Loudness, 0 to 1 (an `f32`).
    volume: AtomicU32,
    begun: AtomicBool,
    ended: AtomicBool,
    /// Nobody watches any more.
    left: AtomicBool,
}

impl Reel {
    /// Made ready for [`Self::begin`]; `again`: from the start whenever it is over.
    pub fn new(path: PathBuf, again: bool, opts: &Options) -> Self {
        let shared = Arc::<Shared>::default();
        let theirs = shared.clone();
        std::thread::spawn(move || {
            let _ = show(&path, again, &theirs);
            theirs.ended.store(true, Relaxed);
        });
        let film = Self { shared, texture: None };
        film.hear(opts);
        film
    }

    pub fn begin(&self) {
        self.shared.begun.store(true, Relaxed);
    }

    /// It is over, or there is no such film.
    pub fn ended(&self) -> bool {
        self.shared.ended.load(Relaxed)
    }

    /// As loud as the options say; a run that only makes a picture is silent.
    pub fn hear(&self, opts: &Options) {
        let volume = if *pace::UNWATCHED { 0.0 } else { opts.master() };
        self.shared.volume.store(volume.to_bits(), Relaxed);
    }

    /// Over the whole window, whatever its shape; `false`: there is no picture yet.
    pub fn draw(&mut self) -> bool {
        let new = self.shared.newest.lock().unwrap().take();
        if let Some(Picture { size: (w, h), rgba }) = new {
            match &self.texture {
                Some(t) => t.update_from_bytes(w.into(), h.into(), &rgba),
                None => {
                    let t = Texture2D::from_rgba8(w, h, &rgba);
                    t.set_filter(FilterMode::Linear);
                    self.texture = Some(t);
                }
            }
            *self.shared.room.lock().unwrap() = rgba;
        }
        clear_background(BLACK);
        let Some(t) = &self.texture else { return false };
        draw_texture_ex(
            t,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(screen_width(), screen_height())), ..Default::default() },
        );
        true
    }
}

impl Drop for Reel {
    fn drop(&mut self) {
        self.shared.left.store(true, Relaxed);
    }
}

/// The films before the main menu, without a cursor. A key goes on to the next one, a click straight to the menu.
/// `--main-menu-shot <png> --opening` saves its `--frames`-th frame.
pub async fn opening(install: &Path, opts: &Options) {
    const FILMS: [&str; 5] = ["2KG_NTSC", "FiraxisLogoSplash", "TWIMTBP_640x480", "Legal", "railroad_tycoon_intro_640x480"];
    let mut films =
        FILMS.iter().map(|name| Reel::new(smr_game::files::file(install, &format!("Assets/Cinematics/{name}.bik")), false, opts));
    let mut frame = 0;
    show_mouse(false);
    // the next one is made ready while this one goes
    let mut next = films.next();
    'all: while let Some(mut film) = next {
        next = films.next();
        film.begin();
        while !film.ended() {
            crate::screen::fill(opts.full_screen, opts.window, opts.ui_scale);
            frame += u32::from(film.draw());
            if crate::fame::shot(frame) {
                break 'all;
            }
            next_frame().await;
            if is_mouse_button_released(MouseButton::Left) || is_mouse_button_released(MouseButton::Right) {
                break 'all;
            }
            if get_last_key_pressed().is_some() {
                break;
            }
        }
    }
    show_mouse(true);
}

/// A clock that stands while another program is in front.
struct Clock {
    at: f64,
    asked: Instant,
}

impl Clock {
    fn new() -> Self {
        Self { at: 0.0, asked: Instant::now() }
    }

    fn now(&mut self) -> f64 {
        let asked = Instant::now();
        if !pace::left() {
            self.at += (asked - self.asked).as_secs_f64();
        }
        self.asked = asked;
        self.at
    }
}

/// `None`: the film cannot be read, or nobody watches any more.
fn show(path: &Path, again: bool, shared: &Shared) -> Option<()> {
    let mut film = Film::open(path)?;
    let picture = |film: &Film| {
        let mut rgba = std::mem::take(&mut *shared.room.lock().unwrap());
        film.picture(&mut rgba);
        Some(Picture { size: (film.wide as u16, film.high as u16), rgba })
    };
    // the first picture can be seen while the sound is read
    film.read()?;
    *shared.newest.lock().unwrap() = picture(&film);
    let clip = film.sound().and_then(|s| Clip::new(s.samples, s.channels, s.rate));
    while !shared.begun.load(Relaxed) {
        rest(shared, 0.005)?;
    }
    let tone = || {
        let (k, speed) = if pace::left() { (0.0, 0.0) } else { (f32::from_bits(shared.volume.load(Relaxed)), 1.0) };
        Tone { sides: [k; 2], speed, echo: 0.0 }
    };
    loop {
        let mut clock = Clock::new();
        let mut sound = Playing(clip.as_ref().map(|c| voice::play(c, false, tone())), tone());
        film.rewind();
        while film.at < film.pictures() {
            let time = film.at as f64 * film.every;
            film.read()?;
            // left out when the next one is due already
            let ready = if clock.now() < time + film.every { picture(&film) } else { None };
            while clock.now() < time {
                sound.set(tone());
                rest(shared, time - clock.now())?;
            }
            if ready.is_some() {
                *shared.newest.lock().unwrap() = ready;
            }
        }
        // the last one has its time too
        while clock.now() < film.at as f64 * film.every {
            sound.set(tone());
            rest(shared, 0.01)?;
        }
        if !again {
            return Some(());
        }
    }
}

/// So long at most; `None`: nobody watches any more.
fn rest(shared: &Shared, seconds: f64) -> Option<()> {
    std::thread::sleep(Duration::from_secs_f64(seconds.clamp(0.0, 0.01)));
    (!shared.left.load(Relaxed)).then_some(())
}

/// The film's sound, silent as soon as this is dropped.
struct Playing(Option<voice::Voice>, Tone);

impl Playing {
    fn set(&mut self, tone: Tone) {
        if let Some(v) = &self.0
            && tone != self.1
        {
            v.set(tone);
            self.1 = tone;
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        if let Some(v) = self.0.take() {
            v.stop();
        }
    }
}
