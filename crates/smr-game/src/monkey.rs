//! `--monkey SEED`: a player who tries everything, decades of play in minutes (checks). It makes up
//! what the hand and the keyboard do in every frame and now and then lays a line or buys a train as
//! one would who knows the game, while the world runs `--pace N` steps a frame. All of it comes from
//! the seed, the clock too, so the same seed does the same again; `--frames N` is how long, or
//! `--seconds N`, whichever comes first. It plays
//! in a folder of its own, is not heard and sends nothing. What it finds it tells in lines that
//! begin with `MONKEY:`, and a crash comes with its last deeds.

use crate::{perf, project};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::keys;
use smr_game::stocks::SHARES;
use smr_game::train::Look;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

static SEED: LazyLock<Option<u64>> = LazyLock::new(|| asked("--monkey").filter(|_| cfg!(windows)));
/// The frame it is at, and where and when the game played now is.
static FRAME: AtomicU64 = AtomicU64::new(0);
static SCENE: Mutex<String> = Mutex::new(String::new());
static DEEDS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
const KEPT: usize = 40;

/// Time of a frame by its clock.
const FRAME_TIME: f64 = 1.0 / 30.0;
/// A frame with more own work than this (ms) is told of, and one that never ends (s).
const SLOW: f64 = 1000.0;
const STUCK: u64 = 90;

/// The keys it knows: what the keyboard sends for each, and the letter it makes.
const KEYBOARD: [(KeyCode, u16, char); 76] = {
    use KeyCode::*;
    [
        (Key1, 0x02, '1'),
        (Key2, 0x03, '2'),
        (Key3, 0x04, '3'),
        (Key4, 0x05, '4'),
        (Key5, 0x06, '5'),
        (Key6, 0x07, '6'),
        (Key7, 0x08, '7'),
        (Key8, 0x09, '8'),
        (Key9, 0x0A, '9'),
        (Key0, 0x0B, '0'),
        (Minus, 0x0C, '-'),
        (Equal, 0x0D, '='),
        (Q, 0x10, 'q'),
        (W, 0x11, 'w'),
        (E, 0x12, 'e'),
        (R, 0x13, 'r'),
        (T, 0x14, 't'),
        (Y, 0x15, 'y'),
        (U, 0x16, 'u'),
        (I, 0x17, 'i'),
        (O, 0x18, 'o'),
        (P, 0x19, 'p'),
        (A, 0x1E, 'a'),
        (S, 0x1F, 's'),
        (D, 0x20, 'd'),
        (F, 0x21, 'f'),
        (G, 0x22, 'g'),
        (H, 0x23, 'h'),
        (J, 0x24, 'j'),
        (K, 0x25, 'k'),
        (L, 0x26, 'l'),
        (Z, 0x2C, 'z'),
        (X, 0x2D, 'x'),
        (C, 0x2E, 'c'),
        (V, 0x2F, 'v'),
        (B, 0x30, 'b'),
        (N, 0x31, 'n'),
        (M, 0x32, 'm'),
        (Comma, 0x33, ','),
        (Period, 0x34, '.'),
        (Slash, 0x35, '/'),
        (Space, 0x39, ' '),
        (Escape, 0x01, '\u{1b}'),
        (Backspace, 0x0E, '\u{8}'),
        (Tab, 0x0F, '\t'),
        (Enter, 0x1C, '\r'),
        (KpEnter, 0x11C, '\r'),
        (LeftControl, 0x1D, '\0'),
        (LeftShift, 0x2A, '\0'),
        (Pause, 0x45, '\0'),
        (ScrollLock, 0x46, '\0'),
        (Home, 0x147, '\0'),
        (Up, 0x148, '\0'),
        (PageUp, 0x149, '\0'),
        (Left, 0x14B, '\0'),
        (Right, 0x14D, '\0'),
        (End, 0x14F, '\0'),
        (Down, 0x150, '\0'),
        (PageDown, 0x151, '\0'),
        (Delete, 0x153, '\0'),
        (KpAdd, 0x4E, '+'),
        (KpSubtract, 0x4A, '-'),
        (PrintScreen, 0x137, '\0'),
        (F1, 0x3B, '\0'),
        (F2, 0x3C, '\0'),
        (F3, 0x3D, '\0'),
        (F4, 0x3E, '\0'),
        (F5, 0x3F, '\0'),
        (F6, 0x40, '\0'),
        (F7, 0x41, '\0'),
        (F8, 0x42, '\0'),
        (F9, 0x43, '\0'),
        (F10, 0x44, '\0'),
        (F11, 0x57, '\0'),
        (F12, 0x58, '\0'),
        (Insert, 0x152, '\0'),
    ]
};

/// The number after `flag` on the command line.
fn asked(flag: &str) -> Option<u64> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)?.parse().ok())
}

pub fn on() -> bool {
    SEED.is_some()
}

struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 8) as usize % n.max(1)
    }

    fn unit(&mut self) -> f32 {
        self.below(10_000) as f32 / 10_000.0
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> Option<T> {
        of.get(self.below(of.len())).copied()
    }
}

/// What it does next, one of these a frame.
#[derive(Clone, Copy, Debug)]
enum Do {
    Press(usize),
    Release(usize),
    Roll(i32),
    Down(KeyCode),
    Up(KeyCode),
    Letter(char),
    Rest(u32),
    /// The window that big, or minimized.
    Size(Option<(u32, u32)>),
    /// The hand goes to a control, to a thing on the map or just somewhere.
    Spot,
    Thing(Kind),
    Anywhere,
    Deed(Deed),
}

/// Things on the map it looks for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    End,
    Track,
    Station,
    Train,
    Place,
}
const KINDS: [Kind; 5] = [Kind::End, Kind::Track, Kind::Station, Kind::Train, Kind::Place];

/// What it does without hand and keys: by chance few trains would ever run. Also what the years and
/// the rivals bring: a new engine or paint, trains sold, railroads bought out, news and auctions.
#[derive(Clone, Copy, Debug)]
enum Deed {
    Line,
    Train,
    Money,
    Engine,
    Paint,
    Sell,
    Shares,
    Merger,
    News,
    Build,
}

struct Monkey {
    dice: Dice,
    /// The game's own draws: apart, so that what is asked for them does not change the input.
    draws: Dice,
    frames: u64,
    /// When it began, and after how many seconds it is done.
    began: Instant,
    seconds: u64,
    pace: u32,
    /// Steps a frame now, and until which frame.
    speed: (u32, u64),
    at: Vec2,
    todo: VecDeque<Do>,
    /// Controls drawn in this frame, and all of the one before.
    spots: Vec<Rect>,
    seen: Vec<Rect>,
    things: [Vec<Vec2>; KINDS.len()],
    deed: Option<Deed>,
    /// The game has just begun; frames since the world last went on, and since the game began.
    new: bool,
    idle: u32,
    played: u64,
    /// Frames of loading left: those may take long.
    loading: u32,
    black: u32,
    last: Instant,
    slowest: Duration,
    /// Own work, in ms: at the end of the last frame, the steps of this one, the most in a frame.
    own: f64,
    stepping: f64,
    hardest: f64,
    steps: u64,
    /// Every game: its map, the first and the last year.
    games: Vec<(String, u32, u32)>,
    clipboard: Option<String>,
}

thread_local!(static MONKEY: RefCell<Monkey> = RefCell::new(Monkey::new()));

fn with<T>(f: impl FnOnce(&mut Monkey) -> T) -> Option<T> {
    on().then(|| MONKEY.with_borrow_mut(f))
}

/// Before anything is read or written: a folder of its own in place of the player's.
pub fn start() {
    if !on() {
        return;
    }
    let own = smr_game::health::documents().join("monkey");
    let _ = std::fs::remove_dir_all(&own);
    let _ = std::fs::create_dir_all(&own);
    // SAFETY: the program has one thread yet
    unsafe {
        for home in ["USERPROFILE", "HOME"] {
            std::env::set_var(home, &own);
        }
    }
    quad_snd::voice::hush();
    window::hurry();
    std::thread::spawn(|| {
        let (mut at, mut since) = (0, Instant::now());
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = FRAME.load(Relaxed);
            if now != at {
                (at, since) = (now, Instant::now());
            } else if since.elapsed().as_secs() > STUCK {
                eprintln!("MONKEY: stuck, no frame for {STUCK} s\n{}", last_deeds());
                std::process::exit(3);
            }
        }
    });
}

/// Where it is and what it did last.
pub fn last_deeds() -> String {
    // a crash may come while they are held
    let scene = SCENE.try_lock().map(|s| s.clone()).unwrap_or_default();
    let deeds: Vec<String> = DEEDS.try_lock().map(|d| d.iter().cloned().collect()).unwrap_or_default();
    format!("MONKEY: seed {}, frame {}, {scene}\n{}", SEED.unwrap_or(0), FRAME.load(Relaxed), deeds.join("\n"))
}

fn note(what: String) {
    if let Ok(mut d) = DEEDS.lock() {
        d.push_back(format!("  {}: {what}", FRAME.load(Relaxed)));
        if d.len() > KEPT {
            d.pop_front();
        }
    }
}

/// Something is wrong, but the game goes on.
fn tell(what: String) {
    eprintln!("MONKEY: {what}\n{}", last_deeds());
}

/// Its clock.
pub fn time() -> f64 {
    FRAME.load(Relaxed) as f64 * FRAME_TIME
}

pub fn frame_time() -> f32 {
    FRAME_TIME as f32
}

/// In place of the clock that makes every game another one.
pub fn draw() -> Option<usize> {
    with(|m| m.draws.below(1 << 30))
}

/// A control stands at `r` in this frame.
pub fn spot(r: Rect) {
    crate::hold::control(r);
    with(|m| {
        if m.spots.last() != Some(&r) && r.w > 0.0 && r.h > 0.0 {
            m.spots.push(r);
        }
    });
}

/// The picture shown while a game is loaded.
pub fn loading() {
    with(|m| (m.loading, m.played, m.new) = (2, 0, true));
}

/// It leaves a game only after some time.
pub fn stays() -> bool {
    with(|m| m.played < m.frames.min(6_000) / 2).unwrap_or(false)
}

/// Files are written and read only in its folder.
pub fn may(path: &Path) -> bool {
    !on() || path.starts_with(smr_game::health::documents()) && !path.components().any(|c| c == Component::ParentDir)
}

pub fn clipboard_get() -> Option<String> {
    if on() {
        with(|m| m.clipboard.clone()).flatten()
    } else if crate::headless::on() {
        crate::headless::clipboard_get()
    } else {
        macroquad::miniquad::window::clipboard_get()
    }
}

pub fn clipboard_set(text: &str) {
    if with(|m| m.clipboard = Some(text.into())).is_none() {
        if crate::headless::on() {
            crate::headless::clipboard_set(text);
        } else {
            macroquad::miniquad::window::clipboard_set(text);
        }
    }
}

/// Where its hand is, and the size of the window.
pub fn pointer() -> Option<([f32; 2], [f32; 2])> {
    with(|m| (m.at.to_array(), [screen_width(), screen_height()]))
}

/// The world goes on, faster than its own clock says.
pub fn run(game: &mut Game) {
    let Some(n) = with(|m| {
        m.idle = 0;
        m.know(game);
        m.speed.0
    }) else {
        return;
    };
    let all = perf::own();
    for _ in 0..n {
        let from = perf::own();
        game.step();
        let took = perf::own() - from;
        if took > SLOW {
            tell(format!("a step took {took:.0} ms"));
        }
    }
    with(|m| (m.steps, m.stepping) = (m.steps + u64::from(n), perf::own() - all));
}

/// What stands on the map in sight.
pub fn see(game: &Game, view: &Mat4) {
    with(|m| m.look(game, view));
}

/// The end of a frame: tells of a long or a black one and sets the hand and the keys for the next.
pub fn frame() {
    with(Monkey::frame);
}

impl Monkey {
    fn new() -> Self {
        let seed = SEED.unwrap_or(0);
        Self {
            dice: Dice::new(seed),
            draws: Dice::new(seed + 1_000_003),
            frames: asked("--frames").unwrap_or(3_000),
            began: Instant::now(),
            seconds: asked("--seconds").unwrap_or(u64::MAX),
            pace: asked("--pace").unwrap_or(40) as u32,
            speed: (1, 0),
            at: vec2(200.0, 200.0),
            todo: VecDeque::new(),
            spots: Vec::new(),
            seen: Vec::new(),
            things: Default::default(),
            deed: None,
            new: true,
            idle: 0,
            played: 0,
            loading: 2,
            black: 0,
            last: Instant::now(),
            slowest: Duration::ZERO,
            own: perf::own(),
            stepping: 0.0,
            hardest: 0.0,
            steps: 0,
            games: Vec::new(),
            clipboard: None,
        }
    }

    fn frame(&mut self) {
        let now = FRAME.load(Relaxed);
        // what other programs take does not count
        let (took, own) = (self.last.elapsed(), perf::own() - self.own);
        if self.loading > 0 {
            self.loading -= 1;
            if own > SLOW * 20.0 {
                tell(format!("loading held the window up for {own:.0} ms"));
            }
        } else {
            (self.slowest, self.hardest) = (self.slowest.max(took), self.hardest.max(own));
            if own > SLOW {
                tell(format!("a frame took {own:.0} ms, {:.0} of them steps", self.stepping));
            }
            if now % 97 == 0 {
                self.check_picture();
            }
        }
        self.stepping = 0.0;
        if now >= self.frames || self.began.elapsed().as_secs() >= self.seconds {
            let games: Vec<String> = self.games.iter().map(|g| format!("{} {}-{}", g.0, g.1, g.2)).collect();
            eprintln!(
                "MONKEY: done, seed {}, {now} frames, {} steps, longest frame {:.0?}, own work {:.0} ms; {}",
                SEED.unwrap_or(0),
                self.steps,
                self.slowest,
                self.hardest,
                games.join(", ")
            );
            std::process::exit(0);
        }
        (self.idle, self.played) = (self.idle + 1, self.played + 1);
        self.seen = std::mem::take(&mut self.spots);
        if now >= self.speed.1 {
            let p = self.pace;
            let speed = self.dice.one(&[0, 1, 2, p / 4, p, p, p, p * 3]).unwrap_or(p);
            self.speed = (speed, now + 100 + self.dice.below(400) as u64);
        }
        // a real mouse that passes over the window changes nothing
        window::point(self.at);
        self.go_on();
        FRAME.store(now + 1, Relaxed);
        (self.last, self.own) = (Instant::now(), perf::own());
    }

    /// Nearly all of it black, twice in a row?
    fn check_picture(&mut self) {
        let p = crate::screen_picture();
        let dark = p.bytes.chunks_exact(4).filter(|c| c[..3].iter().all(|&v| v < 8)).count();
        self.black = if dark * 100 > p.bytes.len() / 4 * 97 { self.black + 1 } else { 0 };
        if self.black == 2 {
            let to = smr_game::health::reports_dir();
            let _ = std::fs::create_dir_all(&to);
            let to = to.join(format!("black-{}.png", FRAME.load(Relaxed)));
            p.export_png(&to.to_string_lossy());
            tell(format!("the picture is black: {}", to.display()));
        }
    }

    fn look(&mut self, game: &Game, view: &Mat4) {
        let c = &game.calendar;
        let map = &game.world.files.folder;
        if self.games.last().is_none_or(|g| g.0 != *map || c.year < g.2) {
            self.games.push((map.clone(), c.year, c.year));
        }
        if let Some(g) = self.games.last_mut() {
            g.2 = c.year;
        }
        if let Ok(mut s) = SCENE.lock() {
            *s = format!("{map} {}/{} tick {}", c.month, c.year, game.ticks);
        }
        if self.todo.len() > 1 {
            return;
        }
        let all = Rect::new(0.0, 0.0, screen_width(), screen_height());
        let seen = |p: [f32; 3]| project(view, Vec3::from(p)).filter(|&p| all.contains(p));
        let net = &game.net;
        let few = net.pieces.len() / 60 + 1;
        self.things = [
            net.open_ends(0).into_iter().filter_map(|n| seen(net.nodes[n].pos)).collect(),
            net.pieces.iter().skip(self.idle as usize % few).step_by(few).filter_map(|p| seen(p.curve.point(0.5))).collect(),
            (0..net.stations.len()).filter_map(|s| seen(net.station_centre(s))).collect(),
            game.trains.iter().filter_map(|t| seen(t.pose(net, t.shown).0)).collect(),
            game.producers.iter().filter_map(|p| seen(p.pos)).collect(),
        ];
    }

    /// What it does as one who knows the game.
    fn know(&mut self, game: &mut Game) {
        // the first thing in most games is a line that earns
        if std::mem::take(&mut self.new) && self.dice.below(10) < 8 {
            self.todo.extend([Do::Deed(Deed::Money), Do::Deed(Deed::Line), Do::Deed(Deed::Train), Do::Deed(Deed::Train)]);
        }
        let Some(deed) = self.deed.take() else { return };
        let own: Vec<usize> = (0..game.net.stations.len()).filter(|&s| game.net.stations[s].owner == 0).collect();
        let rivals: Vec<usize> = (1..game.players.len()).filter(|&p| !game.players[p].out).collect();
        let done = match deed {
            Deed::Money => {
                game.players[0].cash += 3_000_000;
                Ok(())
            }
            Deed::Line => {
                let at: Vec<[f32; 2]> = game.world.cities.iter().map(|c| c.pos).collect();
                let long = |&(a, b): &(usize, usize)| (at[a][0] - at[b][0]).hypot(at[a][1] - at[b][1]);
                let mut pairs: Vec<(usize, usize)> = (0..at.len()).flat_map(|a| (0..a).map(move |b| (a, b))).collect();
                pairs.sort_by(|a, b| long(a).total_cmp(&long(b)));
                match pairs.get(self.dice.below(pairs.len().min(12))) {
                    Some(&(a, b)) if self.dice.below(3) > 0 => {
                        let [a, b] = [a, b].map(|c| game.world.cities[c].name.clone());
                        game.demo(&a, &b)
                    }
                    _ => game.demo_freight(None).map(|_| ()),
                }
            }
            Deed::Train => {
                let mut stops: Vec<usize> = (0..2 + self.dice.below(3)).filter_map(|_| self.dice.one(&own)).collect();
                stops.dedup();
                let cars: Vec<usize> = (0..self.dice.below(8)).map(|_| self.dice.below(game.world.goods.len())).collect();
                let sale = game.engines_for_sale();
                match self.dice.one(&sale) {
                    Some(e) if stops.len() > 1 => game.buy_train_route(e, &stops, &cars).map(|_| ()),
                    _ => Err(anyhow::anyhow!("no stations")),
                }
            }
            Deed::Engine => {
                let (t, sale) = (self.dice.below(game.trains.len()), game.engines_for_sale());
                match game.trains.get(t).map(|t| t.owner).zip(self.dice.one(&sale)) {
                    Some((owner, e)) => {
                        game.players[owner].cash += 300_000;
                        game.actor = owner;
                        let done = game.upgrade_train(t, e);
                        game.actor = 0;
                        done.map(|_| ())
                    }
                    None => Err(anyhow::anyhow!("no trains")),
                }
            }
            Deed::Paint | Deed::Sell => {
                let mine: Vec<usize> = (0..game.trains.len()).filter(|&t| game.trains[t].owner == 0).collect();
                match (self.dice.one(&mine), deed) {
                    (Some(t), Deed::Sell) => game.sell_train(t).map(|_| ()),
                    (Some(t), _) => {
                        let color = [0; 3].map(|_| self.dice.below(256) as u8);
                        let look = Look { color, logo: 1 + self.dice.below(20) as u8, ..game.trains[t].look() };
                        game.paint_train(t, look, [0; 2].map(|_| self.dice.below(2) == 0));
                        Ok(())
                    }
                    _ => Err(anyhow::anyhow!("no trains")),
                }
            }
            Deed::Shares => match self.dice.one(&rivals) {
                Some(c) => {
                    game.players[0].cash += 100_000_000;
                    let mut done = Ok(());
                    while done.is_ok() && game.pending_takeover.is_none() && game.companies[c].held[0] < SHARES {
                        game.companies[c].cooldown[0] = 0;
                        done = game.buy_share(c);
                    }
                    done
                }
                None => Err(anyhow::anyhow!("no rivals")),
            },
            Deed::Merger => match (self.dice.one(&rivals), self.dice.one(&rivals)) {
                (Some(a), Some(b)) if a != b => {
                    game.take_over(a, b);
                    Ok(())
                }
                _ => Err(anyhow::anyhow!("no rivals")),
            },
            Deed::News => match self.dice.below(4) {
                0 => {
                    game.offer_mayor();
                    Ok(())
                }
                1 => {
                    game.offer_patent();
                    Ok(())
                }
                2 => {
                    let i = self.dice.below(game.world.industries.len());
                    game.start_auction(i).map(|_| ())
                }
                _ => {
                    game.fire_event();
                    Ok(())
                }
            },
            Deed::Build => match self.dice.one(&own) {
                Some(s) if self.dice.below(2) == 0 => game.upgrade_station(s),
                _ => {
                    let (c, ty) = (self.dice.below(game.world.cities.len()), self.dice.below(game.world.industry_types.len()));
                    game.build_industry(c, ty).map(|_| ())
                }
            },
        };
        note(format!("{deed:?}: {}", done.map_or_else(|e| e.to_string(), |()| "done".into())));
    }

    /// The next thing to do. A hand is often quicker than a frame: it comes and presses in one,
    /// now and then lets go in it too.
    fn go_on(&mut self) {
        if self.todo.is_empty() {
            self.think();
        }
        while let Some(next) = self.todo.pop_front() {
            let quick = match (next, self.todo.front()) {
                (Do::Spot | Do::Thing(_) | Do::Anywhere, Some(Do::Press(_))) => self.dice.below(4) > 0,
                (Do::Press(_), Some(Do::Release(_))) => self.dice.below(8) == 0,
                _ => false,
            };
            self.act(next);
            if !quick {
                break;
            }
        }
    }

    fn act(&mut self, next: Do) {
        match next {
            Do::Rest(0) => {}
            Do::Rest(n) => self.todo.push_front(Do::Rest(n - 1)),
            Do::Size(to) => {
                note(format!("window {to:?}"));
                window::size(to);
            }
            Do::Spot => match self.dice.one(&self.seen) {
                Some(r) => {
                    let p = if self.dice.below(6) == 0 { vec2(self.dice.unit(), self.dice.unit()) } else { Vec2::splat(0.5) };
                    self.point(r.point() + r.size() * p);
                }
                None => self.anywhere(),
            },
            Do::Thing(k) => {
                let k = KINDS.iter().position(|&x| x == k).unwrap_or(0);
                match self.dice.one(&self.things[k]) {
                    Some(p) => self.point(p),
                    None => self.anywhere(),
                }
            }
            Do::Anywhere => self.anywhere(),
            Do::Press(b) => {
                note(format!("{} at {:.0},{:.0}", ["click", "right click", "middle click"][b], self.at.x, self.at.y));
                window::button(b, true);
            }
            Do::Release(b) => window::button(b, false),
            Do::Roll(n) => {
                note(format!("wheel {n}"));
                window::wheel(n);
            }
            Do::Down(k) => {
                note(format!("key {k:?}"));
                window::key(k, true);
            }
            Do::Up(k) => window::key(k, false),
            Do::Letter(c) => window::letter(c),
            Do::Deed(d) => self.deed = Some(d),
        }
    }

    fn point(&mut self, p: Vec2) {
        self.at = p.clamp(Vec2::ZERO, vec2(screen_width(), screen_height()) - 1.0).round();
        window::point(self.at);
    }

    fn anywhere(&mut self) {
        let p = vec2(self.dice.unit() * screen_width(), self.dice.unit() * screen_height());
        self.point(p);
    }

    fn click(&mut self, to: Do) {
        self.todo.extend([to, Do::Press(0), Do::Release(0)]);
    }

    fn strike(&mut self, k: KeyCode, with: Option<KeyCode>) {
        self.todo.extend(with.map(Do::Down));
        self.todo.extend([Do::Down(k), Do::Up(k)]);
        self.todo.extend(with.map(Do::Up));
    }

    /// A key of a command, as the player has set it, with what is held for it.
    fn command(&mut self, id: KeyCode, ctrl: bool) {
        let Some(c) = keys::bound(id, ctrl) else { return };
        let held = [KeyCode::LeftControl, KeyCode::LeftShift, KeyCode::LeftAlt].into_iter().zip(c.held).filter(|k| k.1).map(|k| k.0);
        self.todo.extend(held.clone().map(Do::Down));
        self.todo.extend([Do::Down(c.key), Do::Up(c.key)]);
        self.todo.extend(held.map(Do::Up));
    }

    fn some_thing(&mut self) -> Do {
        match self.dice.below(8) {
            0 => Do::Thing(Kind::End),
            1 | 2 => Do::Thing(Kind::Track),
            3 | 4 => Do::Thing(Kind::Station),
            5 | 6 => Do::Thing(Kind::Train),
            _ => Do::Thing(Kind::Place),
        }
    }

    /// Make up what to do.
    fn think(&mut self) {
        // a window that has long held the world up is closed, a stopped game goes on
        if self.idle > 260 {
            self.idle -= 12;
            match self.dice.below(8) {
                0..3 => self.strike(KeyCode::Escape, None),
                3 | 4 => self.strike(KeyCode::Enter, None),
                5 => self.command(KeyCode::P, false),
                _ => self.click(Do::Spot),
            }
            return;
        }
        match self.dice.below(100) {
            0..30 => {
                self.click(Do::Spot);
                if self.dice.below(10) == 0 {
                    self.todo.extend([Do::Press(0), Do::Release(0)]);
                }
            }
            30..42 => {
                let to = self.some_thing();
                self.click(to);
            }
            42..45 => self.click(Do::Anywhere),
            45..51 => {
                let b = self.dice.one(&[0, 0, 0, 1, 2]).unwrap_or(0);
                let from = if self.dice.below(2) == 0 { Do::Spot } else { self.some_thing() };
                let mut to = Do::Anywhere;
                if self.dice.below(3) == 0 {
                    to = self.some_thing();
                }
                self.todo.extend([from, Do::Press(b), Do::Anywhere, Do::Rest(1), to, Do::Release(b)]);
            }
            51..53 => {
                let b = 1 + self.dice.below(2);
                let to = if self.dice.below(2) == 0 { Do::Spot } else { self.some_thing() };
                self.todo.extend([to, Do::Press(b), Do::Release(b)]);
            }
            53..56 => {
                let n = if self.dice.below(2) == 0 { 1 } else { -1 };
                let to = if self.dice.below(2) == 0 { Do::Spot } else { Do::Anywhere };
                self.todo.push_back(to);
                self.todo.extend(std::iter::repeat_n(Do::Roll(n), 1 + self.dice.below(6)));
            }
            56..68 => {
                let (_, _, id, ctrl, _) = keys::COMMANDS[self.dice.below(keys::COMMANDS.len())];
                self.command(id, ctrl);
            }
            68..73 => {
                let (k, ..) = KEYBOARD[self.dice.below(KEYBOARD.len())];
                let with = self.dice.one(&[None, None, None, Some(KeyCode::LeftControl), Some(KeyCode::LeftShift)]).flatten();
                if self.dice.below(3) == 0 {
                    // held for a while
                    self.todo.extend([Do::Down(k), Do::Rest(self.dice.below(30) as u32), Do::Up(k)]);
                } else if k != KeyCode::LeftControl && k != KeyCode::LeftShift {
                    self.strike(k, with);
                }
            }
            73..76 => {
                const LETTERS: &[char] = &[
                    'a',
                    'B',
                    'c',
                    'ø',
                    'Å',
                    'é',
                    'ß',
                    '7',
                    '0',
                    ' ',
                    ' ',
                    '.',
                    '.',
                    '-',
                    '_',
                    '/',
                    '\\',
                    ':',
                    '*',
                    '?',
                    '"',
                    '<',
                    '|',
                    '%',
                    '\'',
                    '&',
                    '日',
                    '\u{1f682}',
                ];
                for _ in 0..1 + self.dice.below(12) {
                    self.todo.extend(self.dice.one(LETTERS).map(Do::Letter));
                }
                if self.dice.below(2) == 0 {
                    self.strike(KeyCode::Enter, None);
                }
            }
            76..82 => {
                let (tool, first) = self
                    .dice
                    .one(&[(KeyCode::T, Kind::End), (KeyCode::T, Kind::Track), (KeyCode::T, Kind::Station), (KeyCode::D, Kind::Track)])
                    .unwrap_or((KeyCode::T, Kind::End));
                self.command(tool, false);
                self.click(Do::Thing(first));
                for _ in 0..1 + self.dice.below(3) {
                    let to = if self.dice.below(3) == 0 { self.some_thing() } else { Do::Anywhere };
                    self.todo.extend([to, Do::Rest(2), Do::Press(0), Do::Release(0)]);
                }
                if self.dice.below(3) > 0 {
                    self.strike(KeyCode::Escape, None);
                }
            }
            82..86 => {
                self.command(KeyCode::B, false);
                let to = if self.dice.below(3) == 0 {
                    Do::Anywhere
                } else {
                    Do::Thing(self.dice.one(&[Kind::Place, Kind::Track]).unwrap_or(Kind::Place))
                };
                self.todo.extend([to, Do::Rest(2), Do::Press(0), Do::Release(0)]);
            }
            86 => {
                self.strike(KeyCode::Key4, None);
                self.click(Do::Thing(Kind::Track));
            }
            87..90 => {
                self.strike(KeyCode::Escape, None);
                self.command(KeyCode::R, false);
                self.todo.push_back(Do::Rest(2));
                for _ in 0..3 + self.dice.below(6) {
                    self.click(Do::Spot);
                }
                self.strike(KeyCode::Enter, None);
            }
            90 => self.todo.extend([Do::Deed(Deed::Money), Do::Deed(Deed::Line), Do::Deed(Deed::Train)]),
            91..94 => {
                use Deed::*;
                let d = self.dice.one(&[
                    Money, Train, Train, Train, Engine, Engine, Engine, Engine, Paint, Sell, News, News, News, Build, Build, Build, Shares,
                    Merger,
                ]);
                self.todo.extend(d.map(Do::Deed));
            }
            94 => self.strike(KeyCode::Escape, None),
            95 => {
                // the rules of the game, and what is done at once there
                self.strike(KeyCode::Escape, None);
                self.strike(KeyCode::R, Some(KeyCode::LeftControl));
                self.todo.push_back(Do::Rest(3));
                for _ in 0..4 + self.dice.below(16) {
                    self.click(Do::Spot);
                    self.todo.push_back(Do::Rest(1));
                }
                let end = self.dice.one(&[KeyCode::Enter, KeyCode::Enter, KeyCode::Escape]);
                self.strike(end.unwrap_or(KeyCode::Escape), None);
            }
            96 if self.dice.below(3) == 0 => {
                let was = (screen_width() as u32, screen_height() as u32);
                self.todo.push_back(Do::Size(self.dice.one(&[None, None, Some((640, 480)), Some((320, 700)), Some((900, 160))]).flatten()));
                for _ in 0..4 {
                    self.click(Do::Spot);
                    self.todo.push_back(Do::Roll(1));
                }
                self.todo.extend([Do::Size(Some(was)), Do::Rest(3)]);
            }
            _ => self.todo.push_back(Do::Rest(5 + self.dice.below(60) as u32)),
        }
    }
}

/// Its hand and keys reach the program as Windows would send them, so everything after that is the
/// player's own way; nothing else on the computer sees them.
#[cfg(windows)]
mod window {
    use super::KEYBOARD;
    use macroquad::miniquad::window::dpi_scale;
    use macroquad::prelude::*;

    #[link(name = "opengl32")]
    unsafe extern "system" {
        fn wglGetCurrentDC() -> isize;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn WindowFromDC(dc: isize) -> isize;
        fn PostMessageW(window: isize, what: u32, w: usize, l: isize) -> i32;
        fn ShowWindowAsync(window: isize, how: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetPriorityClass(process: isize, class: u32) -> i32;
    }

    /// Other work on the computer holds it up less.
    pub fn hurry() {
        const ABOVE_NORMAL: u32 = 0x8000;
        // SAFETY: the program itself
        unsafe {
            SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL);
        }
    }

    fn send(what: u32, w: usize, l: isize) {
        // SAFETY: render thread; the program's own window
        unsafe {
            PostMessageW(WindowFromDC(wglGetCurrentDC()), what, w, l);
        }
    }

    pub fn point(at: Vec2) {
        let [x, y] = (at * dpi_scale()).to_array().map(|v| v as i32 & 0xFFFF);
        send(0x200, 0, (y << 16 | x) as isize);
    }

    /// The left, right or middle one.
    pub fn button(which: usize, down: bool) {
        send([0x201, 0x204, 0x207][which] + u32::from(!down), 0, 0);
    }

    pub fn wheel(notches: i32) {
        send(0x20A, ((notches * 120) as u16 as usize) << 16, 0);
    }

    pub fn key(k: KeyCode, down: bool) {
        let Some(&(_, scan, letter)) = KEYBOARD.iter().find(|x| x.0 == k) else { return };
        // a key Windows itself knows nothing of, so that it does nothing about it
        const NONE: usize = 0xFF;
        send(if down { 0x100 } else { 0x101 }, NONE, isize::from(scan as i16) << 16 | 1);
        if down && letter != '\0' && !is_key_down(KeyCode::LeftControl) {
            self::letter(letter);
        }
    }

    pub fn letter(c: char) {
        send(0x102, c as usize, 1);
    }

    /// That big, or minimized; the window in front stays there.
    pub fn size(to: Option<(u32, u32)>) {
        let [minimized, back] = [7, 4];
        // SAFETY: as in `send`
        unsafe {
            ShowWindowAsync(WindowFromDC(wglGetCurrentDC()), if to.is_some() { back } else { minimized });
        }
        if let Some((w, h)) = to {
            request_new_screen_size(w as f32, h as f32);
        }
    }
}

#[cfg(not(windows))]
mod window {
    use macroquad::prelude::*;

    pub fn hurry() {}
    pub fn point(_: Vec2) {}
    pub fn button(_: usize, _: bool) {}
    pub fn wheel(_: i32) {}
    pub fn key(_: KeyCode, _: bool) {}
    pub fn letter(_: char) {}
    pub fn size(_: Option<(u32, u32)>) {}
}
