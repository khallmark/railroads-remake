//! F11 debugging (ours): a panel with what is under the mouse, the track, blocks and train
//! routes drawn over the map, a health check every two seconds, and bug reports (Ctrl+B) that
//! `--replay <folder>` opens again.

use crate::{is_mouse_button_pressed, mouse_position};
use crate::{monkey, project, ui};
use macroquad::prelude::*;

use crate::pace::{get_frame_time, get_time, next_frame};
use smr_game::game::Game;
use smr_game::health::{self, Problem};
use smr_game::train::TrainState;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

/// The commit this program was built from.
pub const BUILD: &str = env!("SMR_BUILD");

#[derive(Default)]
pub struct Debug {
    /// 0 off (a small FPS counter), 1 the panel, 2 the panel and the map markers.
    pub level: u8,
    pub meter: crate::frame_meter::Meter,
    seen: u64,
    frames: VecDeque<f32>,
    problems: Vec<Problem>,
    checked: f64,
    /// Problems already logged, so each is told once.
    told: HashSet<String>,
    log: VecDeque<String>,
    message: String,
    news: usize,
    /// Write a report at the end of this frame (the health check asks for it).
    pub report: bool,
    /// Ask for a comment, then report (Ctrl+B).
    pub ask: bool,
    reported_by_itself: bool,
}

/// State of the game screen a report records.
pub struct Screen {
    pub camera: String,
    pub tool: &'static str,
    pub speed: f32,
    pub paused: bool,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A crash leaves its message and backtrace beside the bug reports, and the player is told where.
pub fn catch_crashes(dir: PathBuf) {
    let default = std::panic::take_hook();
    let main = std::thread::current().id();
    // nobody is there to read it when the command line asks for a picture or a check
    let watched = std::env::args().skip(1).all(|a| !a.starts_with("--") || a == "--game-dir" || a == "--choose-game-dir");
    std::panic::set_hook(Box::new(move |info| {
        let text = format!("build {BUILD}\n{info}\n{}", std::backtrace::Backtrace::force_capture());
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join(format!("crash-{}.txt", now()));
        let _ = std::fs::write(&file, health::without_home(&text));
        default(info);
        if monkey::on() {
            eprintln!("{}", monkey::last_deeds());
        } else if watched && std::thread::current().id() == main {
            tell_of_crash(&file);
        }
    }));
}

/// A window of the system with where the details are and what the player can do.
fn tell_of_crash(file: &Path) {
    let original = smr_game::locate::known()
        .map(|d| format!("\nOriginal game: {}, version {}", d.display(), smr_game::locate::version(&d)))
        .unwrap_or_default();
    let text = format!(
        "railroads-re has stopped because of an error.\n\nDetails: {}{original}\n\nIf it happens at every start, let Steam or GOG Galaxy verify the files of the original, or install it again from the disc.\n\nPlease report it and attach the file with the details:\ngithub.com/gluchy1/railroads-remake/issues",
        file.display()
    );
    if crate::headless::on() {
        eprintln!("{text}");
        return;
    }
    // on a thread of its own: the window of the game must not be drawn again meanwhile
    let _ = std::thread::spawn(move || message(&text)).join();
}

#[cfg(windows)]
fn message(text: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(owner: isize, text: *const u16, title: *const u16, how: u32) -> i32;
    }
    const ERROR_IN_FRONT: u32 = 0x10 | 0x1_0000 | 0x4_0000;
    let [text, title] = [text, "railroads-re"].map(|s| s.encode_utf16().chain([0]).collect::<Vec<u16>>());
    // SAFETY: both texts end with a zero and live until the window is closed
    unsafe { MessageBoxW(0, text.as_ptr(), title.as_ptr(), ERROR_IN_FRONT) };
}

#[cfg(not(windows))]
fn message(text: &str) {
    let show = "display dialog (item 1 of a) with title \"railroads-re\" buttons {\"OK\"} default button 1 with icon stop";
    let (program, args): (_, &[&str]) = if cfg!(target_os = "macos") {
        ("osascript", &["-e", "on run a", "-e", show, "-e", "end run", text])
    } else {
        ("zenity", &["--error", "--no-markup", "--text", text])
    };
    let _ = std::process::Command::new(program).args(args).output();
}

/// The camera (x y z dist yaw pitch) and the track shaping switch a report was made with.
pub fn replay_view(folder: &Path) -> Option<([f32; 6], bool)> {
    let text = std::fs::read_to_string(folder.join("report.txt")).ok()?;
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key));
    let camera: Vec<f32> = value("camera: ")?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    Some((camera.try_into().ok()?, value("shaping: ") == Some("true")))
}

impl Debug {
    /// Once a frame. Returns a message when the health check found something new.
    pub fn watch(&mut self, game: &Game, message: &str) -> Option<String> {
        // the first frames are the loading
        self.seen += 1;
        self.meter.tick(self.seen > 3);
        if self.seen > 3 {
            self.frames.push_back(get_frame_time() * 1000.0);
        }
        if self.frames.len() > 3600 {
            self.frames.pop_front();
        }
        // what the player pressed, for retracing the steps to a fault
        for k in get_keys_pressed() {
            self.note(game, format!("key {k:?}"));
        }
        for b in [MouseButton::Left, MouseButton::Right] {
            if is_mouse_button_pressed(b) {
                let (x, y) = mouse_position();
                self.note(game, format!("{b:?} click at {x:.0},{y:.0}"));
            }
        }
        if message != self.message {
            self.message = message.to_string();
            if !message.is_empty() {
                self.note(game, message.replace('\n', " / "));
            }
        }
        if game.news.len() < self.news {
            self.news = 0;
        }
        for n in &game.news[self.news..] {
            self.note(game, format!("news: {n}"));
        }
        self.news = game.news.len();
        if get_time() - self.checked < 2.0 {
            return None;
        }
        self.checked = get_time();
        self.problems = health::check(game);
        let fresh: Vec<String> = self.problems.iter().map(|p| p.what.clone()).filter(|w| self.told.insert(w.clone())).collect();
        for w in &fresh {
            eprintln!("problem: {w}");
            if monkey::on() {
                eprintln!("{}", monkey::last_deeds());
            }
            self.note(game, format!("PROBLEM: {w}"));
        }
        // the first one writes its own report: it may be gone by the time anyone looks
        if !fresh.is_empty() && !self.reported_by_itself {
            (self.report, self.reported_by_itself) = (true, true);
        }
        fresh.first().map(|w| format!("Problem found\n{w} (Ctrl+B saves a report)"))
    }

    fn note(&mut self, game: &Game, line: String) {
        self.log.push_back(format!("{:>7} {line}", game.ticks));
        if self.log.len() > 300 {
            self.log.pop_front();
        }
    }

    /// Average and worst of the last three seconds.
    fn times(&self) -> (f32, f32) {
        let last = || self.frames.iter().rev().take(180);
        (last().sum::<f32>() / last().count().max(1) as f32, last().copied().fold(0.0, f32::max))
    }

    /// One line for a scripted run: the middle and the worst frame.
    pub fn frame_summary(&self) -> String {
        let mut f: Vec<f32> = self.frames.iter().copied().collect();
        f.sort_by(f32::total_cmp);
        let at = |q: f32| f.get((f.len() as f32 * q) as usize).or(f.last()).copied().unwrap_or(0.0);
        let average = f.iter().sum::<f32>() / f.len().max(1) as f32;
        format!(
            "frame ms: average {average:.1}, median {:.1}, one in twenty over {:.1}, one in a hundred over {:.1}, worst {:.1}",
            at(0.5),
            at(0.95),
            at(0.99),
            at(1.0)
        )
    }

    /// Picture with the marks, save, the player's words and the state into `<dir>/<time>/`;
    /// returns that folder.
    #[allow(clippy::too_many_arguments)]
    pub fn write_report(
        &mut self,
        dir: &Path,
        game: &Game,
        screen: &Screen,
        matrix: &Mat4,
        mut picture: Image,
        comment: &str,
        marks: &[Vec2],
    ) -> Result<PathBuf, String> {
        let folder = dir.join(now().to_string());
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        for &m in marks {
            ring(&mut picture, m);
        }
        picture.export_png(&folder.join("screen.png").to_string_lossy());
        std::fs::write(folder.join("comment.txt"), comment).map_err(|e| e.to_string())?;
        game.save_game(&folder.join("save.json")).map_err(|e| format!("{e:#}"))?;
        let (avg, worst) = self.times();
        let mut text = format!(
            "build: {BUILD}\nsystem: {}\ngame files: {}\nmap: {}\ncamera: {}\nshaping: {}\nscreen: {}x{}\nmouse: {:?}\ntool: {}\nframe ms: avg {avg:.1}, worst {worst:.1}\nticks: {}  speed {}  paused {}\npieces {}  nodes {}  stations {}  trains {}\n",
            std::env::consts::OS,
            smr_game::locate::version(&smr_game::world::install_dir()),
            game.world.name,
            screen.camera,
            smr_game::network::shaping(),
            screen_width(),
            screen_height(),
            mouse_position(),
            screen.tool,
            game.ticks,
            screen.speed,
            screen.paused,
            game.net.pieces.len(),
            game.net.nodes.len(),
            game.net.stations.len(),
            game.trains.len(),
        );
        text += &format!("\ncomment:\n{comment}\n");
        for (k, &m) in marks.iter().enumerate() {
            text += &format!("\nmark {} at {:.0},{:.0} (red ring on screen.png):\n", k + 1, m.x, m.y);
            for l in self.under_mouse(game, matrix, m) {
                text += &format!("  {l}\n");
            }
        }
        text += "\nproblems:\n";
        for p in health::check(game).iter().chain(&health::stuck(game)) {
            text += &format!("  {} at {:?}\n", p.what, p.at);
        }
        text += "\ntrains:\n";
        for (i, t) in game.trains.iter().enumerate() {
            text += &format!("  {i} owner {} speed {:.0} stuck {}: {}\n", t.owner, t.speed, t.stuck, health::describe(game, t));
        }
        text += "\nlog (tick, what happened):\n";
        for l in &self.log {
            text += l;
            text += "\n";
        }
        std::fs::write(folder.join("report.txt"), health::without_home(&text)).map_err(|e| e.to_string())?;
        Ok(folder)
    }

    /// Lines about the train, station or track nearest the mouse.
    fn under_mouse(&self, game: &Game, m: &Mat4, mouse: Vec2) -> Vec<String> {
        let near = |p: [f32; 3]| project(m, vec3(p[0], p[1], p[2])).map(|s| s.distance(mouse)).filter(|&d| d < 40.0);
        let train = game
            .trains
            .iter()
            .enumerate()
            .filter(|(_, t)| t.total() > 0.0)
            .filter_map(|(i, t)| Some((near(t.pose(&game.net, t.dist).0)?, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i)) = train {
            let t = &game.trains[i];
            let state = match t.state {
                TrainState::Running => "running".to_string(),
                TrainState::Stopped(n) => format!("stopped {n}"),
            };
            return vec![
                format!("train {i} of railroad {}: {state}, speed {:.0}, stuck {} ticks", t.owner, t.speed, t.stuck),
                format!(
                    "  route {:.0} of {:.0}, clear to {:.0}, stops {:?} leg {}",
                    t.dist,
                    t.total(),
                    t.block_limit.min(t.total()),
                    t.stops,
                    t.leg
                ),
            ];
        }
        let mut best: Option<(f32, usize, f32)> = None;
        for (k, p) in game.net.pieces.iter().enumerate() {
            for j in 0..=20 {
                let t = j as f32 / 20.0;
                if let Some(d) = near(p.curve.point(t))
                    && best.is_none_or(|b| d < b.0)
                {
                    best = Some((d, k, t));
                }
            }
        }
        let Some((_, k, t)) = best else { return Vec::new() };
        let p = &game.net.pieces[k];
        let (a, b) = (p.curve.point(0.0), p.curve.point(1.0));
        let q = p.curve.point(t);
        vec![
            format!(
                "piece {k} of railroad {}: stations {:?}, nodes {} - {}, block {:?}",
                p.owner,
                game.net.stations_on(k),
                p.a,
                p.b,
                game.blocks.get(k)
            ),
            format!(
                "  length {:.0}, rise {:.0}, structures {}, at {:.0},{:.0},{:.0}",
                p.curve.length,
                b[2] - a[2],
                p.spans.len(),
                q[0],
                q[1],
                q[2]
            ),
        ]
    }

    fn markers(&self, game: &Game, m: &Mat4) {
        let on = |p: [f32; 3]| project(m, vec3(p[0], p[1], p[2] + 10.0));
        let line = |a: Option<Vec2>, b: Option<Vec2>, w: f32, c: Color| {
            if let (Some(a), Some(b)) = (a, b) {
                draw_line(a.x, a.y, b.x, b.y, w, c);
            }
        };
        const BLOCKS: [Color; 6] = [SKYBLUE, ORANGE, LIME, PINK, VIOLET, GOLD];
        for (k, p) in game.net.pieces.iter().enumerate() {
            let c = BLOCKS[game.blocks.get(k).copied().unwrap_or(0) % BLOCKS.len()];
            let points: Vec<Option<Vec2>> = (0..=12).map(|j| on(p.curve.point(j as f32 / 12.0))).collect();
            points.windows(2).for_each(|w| line(w[0], w[1], 2.0, c));
        }
        for n in &game.net.nodes {
            let Some(s) = on(n.pos) else { continue };
            let c = match n.pieces.len() {
                0 => continue,
                1 => GREEN,
                2 => WHITE,
                _ => YELLOW,
            };
            draw_circle(s.x, s.y, 3.5, c);
            if n.signal {
                draw_rectangle(s.x - 4.0, s.y - 14.0, 8.0, 8.0, RED);
            }
        }
        for (i, st) in game.net.stations.iter().enumerate() {
            if let Some(s) = on(game.station_xyz(i)) {
                ui::text_shadow(&format!("S{i} r{} x{}", st.owner, 1 + st.extra.len()), s.x + 6.0, s.y + 18.0, 15.0, WHITE);
            }
        }
        for (i, t) in game.trains.iter().enumerate() {
            if t.total() <= 0.0 {
                continue;
            }
            // the route ahead as far as the signals allow
            let to = t.block_limit.min(t.total()).max(t.dist);
            let points: Vec<Option<Vec2>> = (0..=40).map(|j| on(t.pose(&game.net, t.dist + (to - t.dist) * j as f32 / 40.0).0)).collect();
            points.windows(2).for_each(|w| line(w[0], w[1], 4.0, Color::new(0.0, 1.0, 1.0, 0.8)));
            if t.block_limit < t.total()
                && let Some(s) = on(t.pose(&game.net, t.block_limit.max(0.0)).0)
            {
                line(Some(s - vec2(6.0, 6.0)), Some(s + vec2(6.0, 6.0)), 3.0, RED);
                line(Some(s - vec2(6.0, -6.0)), Some(s + vec2(6.0, -6.0)), 3.0, RED);
            }
            if let Some(s) = on(t.pose(&game.net, t.dist).0) {
                ui::text_shadow(&format!("T{i} {:.0}", t.speed), s.x + 6.0, s.y - 6.0, 15.0, SKYBLUE);
            }
        }
        for p in &self.problems {
            if let Some(at) = p.at
                && let Some(s) = on([at[0], at[1], game.world.height_at(at)])
            {
                draw_circle_lines(s.x, s.y, 18.0, 3.0, RED);
                ui::text_shadow(&p.what, s.x + 22.0, s.y, 15.0, RED);
            }
        }
    }

    pub fn draw(&self, game: &Game, matrix: &Mat4, mouse: Vec2, screen: &Screen) {
        if self.level == 0 {
            self.meter.draw();
            return;
        }
        if self.level > 1 {
            self.markers(game, matrix);
        }
        let (avg, worst) = self.times();
        let waiting = health::stuck(game).len();
        let mut lines = vec![
            format!(
                "FPS {:.1}  loop {:.1} ms (avg {avg:.1}, worst {worst:.1})  build {BUILD}",
                self.meter.fps(),
                get_frame_time() * 1000.0
            ),
            format!(
                "ticks {}  speed {:.2}x {}  tool {}",
                game.ticks,
                screen.speed,
                if screen.paused { "PAUSED" } else { "" },
                screen.tool.split(':').next().unwrap_or("")
            ),
            format!(
                "pieces {}  nodes {}  stations {}  trains {} ({waiting} waiting long)",
                game.net.pieces.len(),
                game.net.nodes.len(),
                game.net.stations.len(),
                game.trains.len()
            ),
            format!(
                "health: {}",
                self.problems.first().map_or("OK".into(), |p| format!("{} problems, first: {}", self.problems.len(), p.what))
            ),
            smr_game::keys::by_system(
                "Cmd+B report a bug   Cmd+Shift+M +$1,000,000   Cmd+Shift+T skip 1 minute",
                "Ctrl+B report a bug   Ctrl+M +$1,000,000   Ctrl+T skip 1 minute",
            )
            .into(),
            format!(
                "{} {}   {} track shaping: {}",
                smr_game::keys::by_system("Cmd+D", "F11"),
                if self.level == 1 { "show track, blocks and routes" } else { "close" },
                smr_game::keys::by_system("Cmd+Shift+K", "F10"),
                if smr_game::network::shaping() { "ours" } else { "original" }
            ),
        ];
        lines.extend(self.under_mouse(game, matrix, mouse));
        let h = 20.0 * lines.len() as f32 + 10.0;
        let y = screen_height() - 282.0 - h;
        draw_rectangle(8.0, y, 640.0, h, Color::new(0.0, 0.0, 0.0, 0.72));
        for (k, l) in lines.iter().enumerate() {
            let c = if l.starts_with("health:") && !self.problems.is_empty() { RED } else { YELLOW };
            ui::text(l, 16.0, y + 22.0 + 20.0 * k as f32, 17.0, c);
        }
        // frame time graph
        for (k, ms) in self.frames.iter().skip(self.frames.len().saturating_sub(180)).enumerate() {
            let c = if *ms > 33.0 {
                RED
            } else if *ms > 17.0 {
                ORANGE
            } else {
                GREEN
            };
            draw_rectangle(8.0 + k as f32 * 2.0, screen_height() - 225.0 - (ms * 1.2).min(50.0), 1.5, (ms * 1.2).min(50.0), c);
        }
    }
}

/// A red ring into a screen picture (its rows run bottom-up).
fn ring(picture: &mut Image, at: Vec2) {
    let scale = picture.width as f32 / screen_width();
    let (w, h) = (picture.width as i32, picture.height as i32);
    let (cx, cy, r) = ((at.x * scale) as i32, h - 1 - (at.y * scale) as i32, (22.0 * scale) as i32);
    for y in (cy - r - 4).max(0)..(cy + r + 5).min(h) {
        for x in (cx - r - 4).max(0)..(cx + r + 5).min(w) {
            if (((x - cx) as f32).hypot((y - cy) as f32) - r as f32).abs() <= 2.5 * scale {
                let i = ((y * w + x) * 4) as usize;
                picture.bytes[i..i + 4].copy_from_slice(&[255, 30, 30, 255]);
            }
        }
    }
}

/// A system font for the player's words: the game's lacks many letters.
pub fn typing_font() -> Option<Font> {
    [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ]
    .iter()
    .find_map(|p| load_ttf_font_from_bytes(&std::fs::read(p).ok()?).ok())
}

/// The frozen picture with a comment box: a click marks the spot (right click takes the last
/// mark back), Enter saves, Esc gives up. Returns the comment and the marks.
pub async fn ask_comment() -> Option<(String, Vec<Vec2>)> {
    let back = crate::Behind::new();
    let font = typing_font();
    let (mut text, mut marks, mut top) = (String::new(), Vec::<Vec2>::new(), false);
    let mut erase_at = f64::MAX;
    while get_char_pressed().is_some() {}
    next_frame().await;
    loop {
        back.draw();
        if is_key_pressed(KeyCode::Escape) {
            return None;
        }
        let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            if !shift {
                return Some((text, marks));
            }
            text.push('\n');
        }
        while let Some(c) = get_char_pressed() {
            if !c.is_control() && text.chars().count() < 1000 {
                text.push(c);
            }
        }
        // Backspace repeats while held
        if is_key_pressed(KeyCode::Backspace) {
            text.pop();
            erase_at = get_time() + 0.4;
        } else if is_key_down(KeyCode::Backspace) && get_time() > erase_at {
            text.pop();
            erase_at = get_time() + 0.04;
        }
        if is_key_pressed(KeyCode::Tab) {
            top = !top;
        }
        let (w, h) = (screen_width(), screen_height());
        let lines = wrap(&text, 640.0, font.as_ref(), 17);
        let high = 104.0 + 20.0 * lines.len().max(3) as f32;
        let r = Rect::new(w * 0.5 - 340.0, if top { 50.0 } else { h - high - 20.0 }, 680.0, high);
        let mouse = Vec2::from(mouse_position());
        if is_mouse_button_pressed(MouseButton::Left) && !r.contains(mouse) {
            marks.push(mouse);
        }
        if is_mouse_button_pressed(MouseButton::Right) {
            marks.pop();
        }
        for m in &marks {
            draw_circle_lines(m.x, m.y, 22.0, 5.0, RED);
        }
        draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(30, 24, 18, 235));
        draw_rectangle_lines(r.x, r.y, r.w, r.h, 2.0, Color::from_rgba(215, 180, 110, 255));
        ui::text("BUG REPORT - what happened, what did you expect?", r.x + 16.0, r.y + 28.0, 20.0, GOLD);
        for (k, l) in lines.iter().enumerate() {
            let end = if k + 1 == lines.len() && (get_time() * 2.0) as i64 % 2 == 0 { "_" } else { "" };
            draw_text_ex(
                &format!("{l}{end}"),
                r.x + 20.0,
                r.y + 56.0 + 20.0 * k as f32,
                TextParams { font: font.as_ref(), font_size: 17, color: WHITE, ..Default::default() },
            );
        }
        ui::text("Click the picture to mark the spot (right click: undo)", r.x + 16.0, r.y + high - 32.0, 15.0, LIGHTGRAY);
        ui::text(
            "Enter: save    Shift+Enter: new line    Tab: move this box    Esc: cancel",
            r.x + 16.0,
            r.y + high - 12.0,
            15.0,
            LIGHTGRAY,
        );
        next_frame().await;
    }
}

pub fn wrap(text: &str, width: f32, font: Option<&Font>, size: u16) -> Vec<String> {
    let mut lines = Vec::new();
    for part in text.split('\n') {
        let mut line = String::new();
        for word in part.split_inclusive(' ') {
            if !line.is_empty() && measure_text(&format!("{line}{word}"), font, size, 1.0).width > width {
                lines.push(std::mem::take(&mut line));
            }
            line += word;
        }
        lines.push(line);
    }
    lines
}
