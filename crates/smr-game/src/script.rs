//! `--script FILE`: the player's hand for checks, through the menus, the windows and every game of
//! the run. The file has a line for each thing to do in turn: `wait SECONDS`, `frames N`, `game`
//! (until one goes on), `move X Y`, `click X Y`, `double X Y`, `down X Y`, `drag X Y` (still down), `up X Y`, `key K` (as
//! in `--keys`; also `Enter`, `Escape`, the arrows, `Delete`), `type TEXT` (in place of what the line had), `wheel N`, `shot FILE.png`, `quit`.
//! On the map: `go DISTANCE NAME` (the camera over a city or an industry), `at X Y NAME` (that far
//! from it; `@` in place of X Y is there from then on), `dot N` (the same for the N-th station on the
//! routing screen). `*N` for a name is the N-th nearest city to the player's first station, `#N` the
//! N-th train, `&N` an industry of the N-th kind. `line` and `train ENGINE:GOOD,GOOD` build a line and
//! buy a train with full wagons, `event` and `mission` bring the news of one (see `answer` in main.rs).

use crate::pace::get_time;
use crate::{HAND, KEYS};
use macroquad::prelude::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI8, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

/// Is there a script? Then nobody has the window in front or a hand on the mouse.
pub static ON: LazyLock<bool> = LazyLock::new(|| std::env::args().any(|a| a == "--script"));
/// A game goes on, not a menu or the loading of one.
pub static PLAYING: AtomicBool = AtomicBool::new(false);
/// What the game is to answer, and the place it has told.
pub static ASKED: Mutex<Option<String>> = Mutex::new(None);
pub static PLACE: Mutex<Vec2> = Mutex::new(Vec2::ZERO);

#[derive(Default)]
struct Script {
    lines: VecDeque<String>,
    /// Nothing until then: a time, and a number of frames.
    until: f64,
    frames: u32,
    /// The picture this frame is for, and what is typed in it.
    shot: Option<String>,
    typed: String,
}

thread_local! {
    static SCRIPT: RefCell<Script> = RefCell::new(Script { lines: read(), ..Script::default() });
}

fn read() -> VecDeque<String> {
    let args: Vec<String> = std::env::args().collect();
    let file = args.iter().position(|a| a == "--script").and_then(|i| args.get(i + 1));
    let text = file.map(|f| std::fs::read_to_string(f).expect("script")).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
}

fn key(name: &str) -> Option<KeyCode> {
    Some(match name {
        "Enter" => KeyCode::Enter,
        "Escape" => KeyCode::Escape,
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        "Delete" => KeyCode::Delete,
        _ => return crate::key_named(name),
    })
}

/// The city or industry `name`, the N-th from the player's first station for `*N`, the middle of train N for `#N`, an
/// industry of the N-th kind in the country for `&N`.
pub fn place(game: &smr_game::game::Game, name: &str) -> Option<[f32; 3]> {
    if let Some(t) = name.strip_prefix('#') {
        let t = game.trains.get(t.parse::<usize>().ok()?)?;
        let [x, y, z] = if t.cars.is_empty() { t.pose(&game.net, t.dist).0 } else { t.car_xyz(&game.net, t.cars.len() / 2) };
        return Some([x, y, z + 80.0]);
    }
    let p = on_land(game, name)?;
    Some([p[0], p[1], smr_game::structures::surface(&game.world, p).0])
}

fn on_land(game: &smr_game::game::Game, name: &str) -> Option<[f32; 2]> {
    if let Some(n) = name.strip_prefix('&') {
        let mut kinds: Vec<&smr_game::industries::Industry> = Vec::new();
        for i in game.world.industries.iter().filter(|i| i.city.is_none()) {
            if !kinds.iter().any(|k| k.ty == i.ty) {
                kinds.push(i);
            }
        }
        let i = kinds.get(n.parse::<usize>().ok()? % kinds.len().max(1))?;
        eprintln!("{} at {}, {}", game.world.industry_types[i.ty].name, i.pos[0], i.pos[1]);
        return Some(i.at());
    }
    let Some(n) = name.strip_prefix('*') else { return game.city(name).or_else(|| crate::industry_named(&game.world, name)) };
    let home = game.net.station_centre(game.net.stations.iter().position(|s| s.owner == 0)?);
    let mut all: Vec<[f32; 2]> = game.world.cities.iter().map(|c| c.pos).collect();
    all.sort_by_key(|p| (p[0] - home[0]).hypot(p[1] - home[1]) as i32);
    all.get(n.parse::<usize>().ok()?).copied()
}

/// The frame is drawn.
pub fn drawn() {
    if let Some(file) = SCRIPT.with_borrow_mut(|s| s.shot.take()) {
        crate::screen_picture().export_png(&file);
    }
}

/// The letters typed in this frame.
pub fn typed() -> String {
    SCRIPT.with_borrow_mut(|s| std::mem::take(&mut s.typed))
}

static WHEEL: AtomicI8 = AtomicI8::new(0);

/// The notches it turns the wheel in this frame.
pub fn wheel() -> i8 {
    WHEEL.load(Relaxed)
}

/// What the next frame gets.
pub fn next() {
    if *ON {
        WHEEL.store(0, Relaxed);
        SCRIPT.with_borrow_mut(Script::next);
    }
}

fn hand(button: u8, at: &str) {
    let at: Vec<f32> =
        if at == "@" { PLACE.lock().unwrap().to_array().to_vec() } else { at.split_whitespace().filter_map(|v| v.parse().ok()).collect() };
    if let Ok(mut h) = crate::SCRIPT.lock() {
        h.at = Some((at[0], at[1]));
    }
    HAND.store(button, Relaxed);
}

impl Script {
    fn next(&mut self) {
        if let Ok(mut k) = KEYS.lock() {
            k.clear();
        }
        // a press is one frame long
        if HAND.load(Relaxed) == 3 {
            HAND.store(2, Relaxed);
        }
        if self.frames > 0 {
            self.frames -= 1;
            return;
        }
        if get_time() < self.until {
            return;
        }
        let Some(line) = self.lines.pop_front() else {
            if crate::headless::on()
                && self.shot.is_none()
                && crate::headless::cli().shots.is_none()
                && crate::headless::cli().frames.is_none()
            {
                eprintln!("script ended without quit");
                crate::headless::exit(1);
            }
            return;
        };
        let (what, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let mut then = |lines: &[String]| lines.iter().rev().for_each(|l| self.lines.push_front(l.clone()));
        if !matches!(what, "." | "down" | "up" | "frames") {
            eprintln!("{:8.2} {line}", get_time());
        }
        match what {
            "wait" => self.until = get_time() + rest.parse::<f64>().expect("seconds"),
            "frames" => self.frames = rest.parse().expect("frames"),
            "game" if !PLAYING.load(Relaxed) => {
                self.lines.push_front(line);
                self.until = get_time() + 0.5;
            }
            "game" => {}
            "move" | "up" => hand(1, rest),
            "down" => hand(3, rest),
            // on its way with the button held
            "drag" => hand(2, rest),
            "click" => then(&[format!("move {rest}"), "frames 2".into(), format!("down {rest}"), format!("up {rest}"), "frames 2".into()]),
            "double" => then(&[
                format!("move {rest}"),
                "frames 2".into(),
                format!("down {rest}"),
                format!("up {rest}"),
                format!("down {rest}"),
                format!("up {rest}"),
            ]),
            "key" => {
                if let Ok(mut k) = KEYS.lock() {
                    k.push(key(rest.trim_start_matches('^')).expect("key"));
                    k.extend(rest.starts_with('^').then_some(KeyCode::LeftControl));
                }
            }
            "wheel" => WHEEL.store(rest.parse().expect("turns"), Relaxed),
            "type" => self.typed = rest.into(),
            "go" | "at" | "dot" | "line" | "train" | "event" | "mission" => {
                *ASKED.lock().unwrap() = Some(line);
                self.frames = 2;
            }
            "shot" => self.shot = Some(rest.into()),
            "quit" => crate::headless::exit(0),
            _ => panic!("script: {line}"),
        }
    }
}
