// a program with a window, not one with a console
#![cfg_attr(windows, windows_subsystem = "windows")]

mod atmosphere;
mod finder;
#[cfg(any(target_vendor = "apple", test))]
mod gestures;
mod headless;
#[cfg(any(target_os = "ios", test))]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod ipad;
mod map_preview;
mod menu;
mod optics;
mod options;
mod sound;
#[cfg(any(target_os = "macos", test))]
mod trackpad;
mod trainsound;
mod ui;
mod updates;

use macroquad::prelude::*;
use pace::{get_frame_time, get_time, next_frame};
use smr_game::actors::{Act, Body};
use smr_game::assets::Assets;
use smr_game::cues::Coming;
use smr_game::economy::Car;
use smr_game::events::Link;
use smr_game::frustum::Solid;
use smr_game::fx::{Effects, Stage};
use smr_game::gait::{self, Gait};
use smr_game::game::{Game, View};
use smr_game::keys;
use smr_game::landscape::Layout;
use smr_game::meshes::{Drawn, GpuModel, Laid, Pose};
use smr_game::network::{STATION_HALF, Serves, Target, wrap};
use smr_game::puffs::Painter;
use smr_game::render_model::InRoom;
use smr_game::render_model::ModelCache;
use smr_game::render_model::{InstGroup, InstShading};
use smr_game::scene3d::{Terrain3d, pick_ground};
use smr_game::steel;
use smr_game::train::{STEPS_PER_SECOND, Train};
use smr_game::wagons::{self, Engineer, Wagon};
use smr_game::world::{self, World};
use std::f32::consts::PI;
use std::rc::Rc;

/// Distance of the depot building from the station track centre line.
const DEPOT_OFFSET: f32 = 0.0;
mod citylist;
mod debug;
mod decal;
mod droplist;
mod enginesui;
mod fame;
mod field;
mod focus;
mod frame_meter;
mod gamelist;
mod hold;
mod labels;
mod loading;
mod log;
mod mapsui;
mod monkey;
mod naming;
mod nowui;
mod pace;
mod paper;
mod perf;
mod pointer;
mod popmenu;
mod quit;
mod reel;
mod reports;
mod routeui;
mod rulesui;
mod saves;
mod screen;
mod script;
mod slide;
mod tips;
mod toolui;
mod tradeui;
use reports::{Ask, Reports, Tab};
use routeui::{RouteHit, route_hit};
use smr_game::health;
use tradeui::TopButton;

/// `<Scale>` of RRT_Trains.xml, applied to engine models.
use smr_game::world::ENGINE_SCALE;

/// `--size WxH`: window size (1920x1080 for comparisons with the original)
fn asked_size() -> Option<(u32, u32)> {
    let args: Vec<String> = std::env::args().collect();
    let (w, h) = args.iter().position(|a| a == "--size").and_then(|i| args.get(i + 1))?.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

#[cfg(target_vendor = "apple")]
mod metal_smoke;

fn conf() -> macroquad::conf::Conf {
    #[cfg(target_vendor = "apple")]
    if std::env::args().any(|arg| arg == "--metal-smoke") {
        let mut cfg = macroquad::conf::Conf::default();
        cfg.miniquad_conf.platform.apple_gfx_api = macroquad::miniquad::conf::AppleGfxApi::Metal;
        cfg.miniquad_conf.high_dpi = true;
        cfg.miniquad_conf.window_title = "Railroads • Metal".into();
        cfg.miniquad_conf.window_width = 1040;
        cfg.miniquad_conf.window_height = 720;
        return cfg;
    }
    #[cfg(windows)]
    screen::use_console();
    headless::start();
    monkey::start();
    window_config()
}

fn window_config() -> macroquad::conf::Conf {
    let cli = headless::cli();
    let opts = options::Options::load();
    #[cfg(target_vendor = "apple")]
    let driver = smr_game::driver::Driver::start(opts.driver);
    let (window_width, window_height) = if cli.headless {
        asked_size().unwrap_or(opts.window)
    } else {
        asked_size().unwrap_or_else(|| screen::fitting(opts.window, screen::size()))
    };
    macroquad::conf::Conf {
        miniquad_conf: Conf {
            window_title: "railroads-re experimental".into(),
            window_width: window_width as i32,
            window_height: window_height as i32,
            #[cfg(target_os = "ios")]
            high_dpi: opts.retina.unwrap_or_else(smr_game::native_metal),
            #[cfg(not(target_os = "ios"))]
            high_dpi: !cli.headless,
            hidden: cli.headless,
            sample_count: if smr_game::native_metal() { 1 } else { opts.samples.max(1) },
            window_resizable: !cli.headless,
            icon: (!cli.headless).then_some(macroquad::miniquad::conf::Icon {
                small: *include_bytes!("../icon/16.rgba"),
                medium: *include_bytes!("../icon/32.rgba"),
                big: *include_bytes!("../icon/64.rgba"),
            }),
            platform: macroquad::miniquad::conf::Platform {
                #[cfg(target_vendor = "apple")]
                apple_gfx_api: if smr_game::native_metal() {
                    macroquad::miniquad::conf::AppleGfxApi::Metal
                } else {
                    macroquad::miniquad::conf::AppleGfxApi::OpenGl
                },
                #[cfg(target_vendor = "apple")]
                apple_angle: driver == smr_game::driver::Driver::Angle,
                swap_interval: if cli.headless { Some(0) } else { pace::SWAP_INTERVAL },
                ..Default::default()
            },
            ..Default::default()
        },
        // the most one shape may have. Every part of the screen drawn on its own gets buffers of
        // this size on the card for good, and with a report open there are two hundred
        draw_call_vertex_capacity: 8_000,
        draw_call_index_capacity: 16_000,
        ..Default::default()
    }
}

/// Main camera: distance at the start and after its limits
/// (a notch of the wheel moves it twice the 128 it counts for), the fixed height it looks at, and
/// its least height over the ground.
const START_DIST: f32 = 6250.0;
const DIST: [f32; 2] = [4250.0, 8250.0];
const BY_WHEEL: f32 = 256.0;
const LOOK_Z: f32 = 750.0;
const OVER_GROUND: f32 = 300.0;
/// The camera locked to a train: distance at the start and its limits.
const RIDE_START: f32 = 5000.0;
const RIDE_DIST: [f32; 2] = [1500.0, 6000.0];

/// Tilt at distance `d`: 35 degrees far out, flatter close in. Beyond the original's
/// limit it goes on to look down on the map.
fn camera_pitch(d: f32) -> f32 {
    let u = (d / DIST[1]).min(1.0);
    let k = u.sqrt() + 0.75 * u * ((1.0 - u) * u.powf(0.25)).sin();
    35f32.to_radians() * k.clamp(0.0, 1.0) + 27f32.to_radians() * (beyond(d) / 3.0).min(1.0)
}

/// How far distance `d` is beyond the original's limit, counted in that.
fn beyond(d: f32) -> f32 {
    (d / DIST[1] - 1.0).max(0.0)
}

/// How far out the map's camera goes by the option for it (this branch only).
fn farthest(zoom_out: u8, map_half: f32) -> f32 {
    match zoom_out {
        0 => DIST[1],
        1 => 2.0 * DIST[1],
        _ => 4.2 * map_half,
    }
}

/// Orbit camera around a ground point, like the original's strategy view.
#[derive(Clone, Copy)]
struct Cam {
    target: Vec3,
    dist: f32,
    yaw: f32,
    pitch: f32,
    manual_pitch: bool,
    /// Where it glides to: point, distance, heading.
    goal: (Vec2, f32, f32),
    /// Free pitch and distance, for flight and scripted views.
    free: bool,
    /// Lowest height allowed for the eye.
    floor: f32,
}

impl Cam {
    /// Jump there at once.
    fn settle(&mut self) {
        self.goal = (self.target.truncate(), self.dist, self.yaw);
    }

    /// As it goes into a saved game.
    fn view(&self) -> View {
        let (to, dist, yaw) = self.goal;
        View { place: [self.target.truncate().to_array(), to.to_array()], dist: [self.dist, dist], yaw: [self.yaw, yaw] }
    }

    /// As a saved game left it, at once.
    fn see(&mut self, view: Option<&View>) {
        self.manual_pitch = false;
        self.free = false;
        self.pitch = camera_pitch(self.dist);
        let Some(v) = view else { return };
        self.target = Vec2::from(v.place[0]).extend(LOOK_Z);
        (self.dist, self.yaw, self.pitch) = (v.dist[0], v.yaw[0], camera_pitch(v.dist[0]));
        self.goal = (v.place[1].into(), v.dist[1], v.yaw[1]);
    }

    /// x y z distance yaw pitch, as bug reports keep it.
    fn line(&self) -> String {
        format!("{} {} {} {} {} {}", self.target.x, self.target.y, self.target.z, self.dist, self.yaw, self.pitch)
    }

    /// Start Free Camera at the eye of the map or train camera.
    fn for_flight(mut self) -> Self {
        let eye = self.eye();
        let eye = eye.truncate().extend(eye.z.max(self.floor));
        (self.dist, self.floor, self.free) = (500.0, f32::MIN, true);
        self.target += eye - self.eye();
        self
    }

    /// Move along the view and across it, ten times faster with Shift or Ctrl.
    fn fly(&mut self, push: Vec2, turn: Vec2, fast: bool, dt: f32, half: f32) {
        let eye = self.eye();
        self.yaw -= turn.x * 0.15f32.to_radians();
        self.pitch = (self.pitch + turn.y * 0.15f32.to_radians()).clamp(-1.57, 1.57);
        self.target += eye - self.eye();
        let ahead = (self.target - eye).normalize();
        let right = self.forward2().extend(0.0).cross(Vec3::Z);
        self.target += (right * push.x + ahead * push.y) * if fast { 2_000.0 } else { 200.0 } * dt;
        // Limit the eye, not the point it looks at, so it can still turn at the edge.
        let at = self.eye().truncate();
        self.target += (at.clamp(Vec2::splat(-half), Vec2::splat(half)) - at).extend(0.0);
    }

    /// Glide towards the goal.
    fn glide(&mut self, world: &smr_game::world::World, dt: f32) {
        if self.free {
            self.goal.0 = self.target.truncate();
            let ground = world.height_at([self.target.x, self.target.y]);
            self.target.z += (ground - self.target.z) * (dt * 6.0).min(1.0);
            return;
        }
        let (p, d, yaw) = self.goal;
        let k = (dt * 4.0).min(1.0);
        self.target = (self.target.truncate() + (p - self.target.truncate()) * k).extend(LOOK_Z);
        let k = (dt * 2.0).min(1.0);
        self.dist += (d - self.dist) * k;
        self.yaw += (yaw - self.yaw) * k;
        if !self.manual_pitch {
            self.pitch = camera_pitch(self.dist);
        }
        self.clear_ground(world);
    }

    fn clear_ground(&mut self, world: &smr_game::world::World) {
        let eye = self.eye();
        self.floor = world.height_at([eye.x, eye.y]) + OVER_GROUND;
    }

    /// Locked to a train at `p`: there at once, only the distance glides. The map's own camera comes
    /// along but keeps its heading.
    fn ride(&mut self, p: Vec3, main: &mut Cam, world: &smr_game::world::World, dt: f32) {
        self.target = p;
        self.dist += (self.goal.1 - self.dist) * (dt.min(0.5) * 2.0).min(1.0);
        if !self.manual_pitch {
            self.pitch = camera_pitch(self.dist);
        }
        self.clear_ground(world);
        (main.target, main.dist, main.free) = (p, self.dist.max(DIST[0]), false);
        (main.goal.0, main.goal.1) = (p.truncate(), main.dist);
    }

    fn tilt(&mut self, by: f32) {
        self.manual_pitch = true;
        self.pitch = (self.pitch + by).clamp(12f32.to_radians(), 85f32.to_radians());
    }

    fn north(&mut self) {
        self.yaw = PI / 2.0;
        self.goal.2 = self.yaw;
    }

    fn face_north_in_place(&mut self) {
        let eye = self.eye();
        self.north();
        self.target += eye - self.eye();
    }

    /// Turned by hand, which does not glide.
    fn turn(&mut self, by: f32) {
        self.yaw -= by;
        self.goal.2 = self.yaw;
    }

    fn eye(&self) -> Vec3 {
        let f = self.forward2();
        self.target + vec3(-f.x * self.pitch.cos(), -f.y * self.pitch.cos(), self.pitch.sin()) * self.dist
    }

    /// The view's outline on the minimap: a fixed shape that grows up to half as
    /// large again with the distance.
    fn mark(&self) -> [[f32; 2]; 4] {
        let f = self.forward2();
        let r = vec2(f.y, -f.x);
        let k = 4000.0 * (1.0 + 0.5 * (self.dist - DIST[0]) / (DIST[1] - DIST[0]));
        let (c, ahead) = (self.target.truncate(), f * self.pitch.cos());
        let (near, far) = (c - ahead * k * 0.5, c + ahead * k);
        let fixed = [near - r * k * 0.33, near + r * k * 0.33, far + r * k * 0.9, far - r * k * 0.9];
        // from farther out than the original goes what is really seen
        let slope = (screen_height() / screen_width()).atan();
        let [wide, high] = [slope.cos(), slope.sin()].map(|k| k * 22.5f32.to_radians().tan());
        let (sin, cos) = self.pitch.sin_cos();
        let seen = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y): (f32, f32)| {
            let to = f * (cos + sin * high * y) + r * wide * x;
            c - f * cos * self.dist + to * (self.dist * sin / (sin - cos * high * y).max(0.05))
        });
        let share = (beyond(self.dist) * 2.0).min(1.0);
        std::array::from_fn(|i| fixed[i].lerp(seen[i], share).to_array())
    }

    fn forward2(&self) -> Vec2 {
        vec2(self.yaw.cos(), self.yaw.sin())
    }

    fn camera(&self) -> Camera3D {
        // raised over high ground it keeps its direction
        let lift = Vec3::Z * (self.floor - self.eye().z).max(0.0);
        // 45 degrees are measured across the diagonal
        let half = (22.5f32.to_radians().tan() * (screen_height() / screen_width()).atan().sin()).atan();
        Camera3D {
            position: self.eye() + lift,
            target: self.target + lift,
            up: Vec3::Z,
            fovy: half * 2.0,
            z_near: (self.dist * 0.02).max(5.0),
            z_far: (self.dist * 2.0).max(150_000.0),
            ..Default::default()
        }
    }
}

/// Scripted mouse button of `--hand`: 0 none, 1 up, 2 left down, 3 pressed in this frame, 4 and 5
/// the right one.
static HAND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Notches its wheel turns in this frame.
static TURN: std::sync::atomic::AtomicI8 = std::sync::atomic::AtomicI8::new(0);

/// What `--hand` does (frame, what, place) and `--keys`, the frame it is at and the
/// hand's place now.
#[derive(Default)]
struct Script {
    hand: Vec<(u32, u8, f32, f32)>,
    keys: Vec<(u32, Vec<KeyCode>)>,
    frame: u32,
    at: Option<(f32, f32)>,
}

static SCRIPT: std::sync::Mutex<Script> = std::sync::Mutex::new(Script { hand: Vec::new(), keys: Vec::new(), frame: 0, at: None });

/// `--hand FRAME:d|r|u:X:Y,...`: from that frame on the left or right button is down, or both up, at
/// X Y; `w` or `b` turns the wheel a notch forward or back there (checks). `--keys "FRAME:K ..."`: keys struck in that frame, `^`, `+` and `%` before one hold
/// Ctrl, Shift and Alt. The frames are the menu's, and from the first again in the game.
fn plan_hand(args: &[String]) {
    let of = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let one = |e: &str| {
        let v: Vec<&str> = e.split(':').collect();
        Some((v.first()?.parse().ok()?, *v.get(1)?.as_bytes().first()?, v.get(2)?.parse().ok()?, v.get(3)?.parse().ok()?))
    };
    let strike = |e: &str| {
        let (f, k) = e.split_once(':')?;
        let name = k.trim_start_matches(['^', '+', '%']);
        let with = [('^', KeyCode::LeftControl), ('+', KeyCode::LeftShift), ('%', KeyCode::LeftAlt)];
        let with = with.into_iter().filter(|w| k[..k.len() - name.len()].contains(w.0)).map(|w| w.1);
        Some((f.parse().ok()?, with.chain([key_named(name)?]).collect()))
    };
    let hand = of("--hand").map(|s| s.split(',').filter_map(one).collect()).unwrap_or_default();
    let keys = of("--keys").map(|s| s.split(' ').filter_map(strike).collect()).unwrap_or_default();
    if let Ok(mut h) = SCRIPT.lock() {
        *h = Script { hand, keys, ..Script::default() };
    }
    move_hand();
}

/// The next frame of the script; it goes on while a window waits for an answer.
fn move_hand() {
    let Ok(mut h) = SCRIPT.lock() else { return };
    h.frame += 1;
    if let Ok(mut now) = KEYS.lock() {
        *now = h.keys.iter().filter(|t| t.0 == h.frame).flat_map(|t| t.1.clone()).collect();
    }
    let Some(k) = h.hand.iter().rposition(|e| e.0 <= h.frame) else { return };
    let now = h.hand[k];
    let fresh = now.0 == h.frame && !(k > 0 && h.hand[k - 1].1 == now.1);
    h.at = Some((now.2, now.3));
    let button = match now.1 {
        b'd' => 2 + u8::from(fresh),
        b'r' => 4 + u8::from(fresh),
        _ => 1,
    };
    HAND.store(button, std::sync::atomic::Ordering::Relaxed);
    let turn = i8::from(now.1 == b'w') - i8::from(now.1 == b'b');
    TURN.store(if now.0 == h.frame { turn } else { 0 }, std::sync::atomic::Ordering::Relaxed);
}

/// What the wheel tells in this frame.
fn wheel_turned() -> f32 {
    mouse_wheel().1 + f32::from(TURN.load(std::sync::atomic::Ordering::Relaxed) + script::wheel()) * pace::NOTCH
}

fn mouse_position() -> (f32, f32) {
    #[cfg(target_os = "ios")]
    if !*script::ON {
        return ipad::pointer();
    }
    if let Some((at, _)) = focus::hand() {
        return at.into();
    }
    SCRIPT.lock().ok().and_then(|h| h.at).unwrap_or_else(macroquad::input::mouse_position)
}

fn is_mouse_button_down(b: MouseButton) -> bool {
    #[cfg(target_os = "ios")]
    if !*script::ON {
        return b == MouseButton::Left && ipad::click();
    }
    if let Some((_, down)) = focus::hand() {
        return down && b == MouseButton::Left;
    }
    match HAND.load(std::sync::atomic::Ordering::Relaxed) {
        0 => macroquad::input::is_mouse_button_down(b),
        k => b == MouseButton::Left && matches!(k, 2 | 3) || b == MouseButton::Right && k >= 4,
    }
}

fn is_mouse_button_pressed(b: MouseButton) -> bool {
    !caught() && mouse_struck(b)
}

/// Has the mouse caught something, or is a small menu open? Then no click or key goes elsewhere.
fn caught() -> bool {
    popmenu::is_open() || hold::on() || field::escaped()
}

/// The same for that menu itself.
fn mouse_struck(b: MouseButton) -> bool {
    #[cfg(target_os = "ios")]
    if !*script::ON {
        return b == MouseButton::Left && ipad::click();
    }
    if let Some((_, down)) = focus::hand() {
        return down && b == MouseButton::Left;
    }
    match HAND.load(std::sync::atomic::Ordering::Relaxed) {
        0 => macroquad::input::is_mouse_button_pressed(b),
        k => b == MouseButton::Left && k == 3 || b == MouseButton::Right && k == 5,
    }
}

/// Scripted keys of `--keys`, in this frame only, with the Ctrl, Shift and Alt held for them.
static KEYS: std::sync::Mutex<Vec<KeyCode>> = std::sync::Mutex::new(Vec::new());

/// Does `--keys` strike it in this frame?
fn scripted(k: KeyCode) -> bool {
    KEYS.lock().is_ok_and(|v| v.contains(&k))
}

/// Is one of the two keys held?
fn one_held(two: [KeyCode; 2]) -> bool {
    two.into_iter().any(|k| macroquad::input::is_key_down(k) || scripted(k))
}

/// Ctrl, or Command on a Mac.
fn ctrl_held() -> bool {
    one_held(if keys::MAC { [KeyCode::LeftSuper, KeyCode::RightSuper] } else { [KeyCode::LeftControl, KeyCode::RightControl] })
}

fn shift_held() -> bool {
    one_held([KeyCode::LeftShift, KeyCode::RightShift])
}

fn alt_held() -> bool {
    one_held([KeyCode::LeftAlt, KeyCode::RightAlt])
}

/// What is held for a command's key.
fn held() -> [bool; 3] {
    [ctrl_held() || one_held([KeyCode::LeftControl, KeyCode::RightControl]), shift_held(), alt_held()]
}

/// The state of a key itself, whatever command it has. The two Enter keys are one.
fn key_itself(k: KeyCode, state: fn(KeyCode) -> bool) -> bool {
    let one = |k| state(k) || scripted(k);
    k != KeyCode::Unknown && !focus::eaten(k) && (one(k) || k == KeyCode::Enter && one(KeyCode::KpEnter))
}

/// The state of a command's key, by the one the code knows it by and Ctrl; of the key itself when
/// there is no such command.
fn key_state(k: KeyCode, ctrl: bool, state: fn(KeyCode) -> bool) -> bool {
    match keys::bound(k, ctrl) {
        Some(c) => c.held == held() && key_itself(c.key, state),
        None => key_itself(k, state),
    }
}

/// The keys struck in this frame.
fn keys_struck() -> Vec<KeyCode> {
    get_keys_pressed().into_iter().chain(KEYS.lock().map(|v| v.clone()).unwrap_or_default()).collect()
}

/// All keys go to the line of a small window over the running game.
static TYPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn typing() -> bool {
    TYPING.load(std::sync::atomic::Ordering::Relaxed)
}

fn is_key_pressed(k: KeyCode) -> bool {
    #[cfg(target_os = "ios")]
    if ipad::key(k) {
        return true;
    }
    !typing() && !caught() && key_state(k, false, macroquad::input::is_key_pressed)
}

/// Is the key of the command let go (Windows tells of Print Screen only then)?
fn is_key_released(k: KeyCode) -> bool {
    !typing() && !caught() && key_state(k, false, macroquad::input::is_key_released)
}

fn is_key_down(k: KeyCode) -> bool {
    #[cfg(target_os = "ios")]
    if ipad::key(k) {
        return true;
    }
    !typing() && key_state(k, false, macroquad::input::is_key_down)
}

/// Is the key of a command struck that the code knows by `k` with Ctrl?
fn is_ctrl_key_pressed(k: KeyCode) -> bool {
    !typing() && !caught() && key_state(k, true, macroquad::input::is_key_pressed)
}

/// Is key `k` itself struck with what is held, and is that no command?
fn is_own_key_pressed(k: KeyCode) -> bool {
    !typing() && !caught() && key_itself(k, macroquad::input::is_key_pressed) && !keys::in_use(keys::Chord { key: k, held: held() })
}

/// Key named in `--keys`: a letter, 1…4, `.`, `,`, `_` for Space, `~` for Tab, `!` for PrintScreen, F1…F12, Esc,
/// Enter, Back, Del, Ins, Up, Down, Left, Right, PgUp, PgDn, Home or End.
fn key_named(s: &str) -> Option<KeyCode> {
    use KeyCode::*;
    const FN: [KeyCode; 12] = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    const AZ: [KeyCode; 26] = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    const NUMBERS: [KeyCode; 4] = [Key1, Key2, Key3, Key4];
    match s.as_bytes() {
        b"." => Some(Period),
        b"," => Some(Comma),
        b"_" => Some(Space),
        b"~" => Some(Tab),
        b"!" => Some(PrintScreen),
        b"Esc" => Some(Escape),
        b"Enter" => Some(Enter),
        b"KpEnter" => Some(KpEnter),
        b"Back" => Some(Backspace),
        b"Del" => Some(Delete),
        b"Up" => Some(Up),
        b"Down" => Some(Down),
        b"Left" => Some(Left),
        b"Right" => Some(Right),
        b"Ins" => Some(Insert),
        b"PgUp" => Some(PageUp),
        b"PgDn" => Some(PageDown),
        b"Home" => Some(Home),
        b"End" => Some(End),
        [c @ b'1'..=b'4'] => Some(NUMBERS[(c - b'1') as usize]),
        [c] if c.is_ascii_uppercase() => Some(AZ[(c - b'A') as usize]),
        [b'F', ..] => FN.get(s[1..].parse::<usize>().ok()?.checked_sub(1)?).copied(),
        _ => None,
    }
}

/// The mouse button while laying track.
#[derive(Default, Clone, Copy)]
struct Lay {
    /// Where the button went down on the start, while it is still down.
    press: Option<(f32, f32)>,
    /// It was pulled away from the start.
    drag: bool,
    /// When it went down.
    since: f64,
    /// The end it went down on, and when.
    hold: Option<(smr_game::network::Target, f64)>,
    /// Centre of the turning disk.
    disk: Option<[f32; 3]>,
}

impl Lay {
    /// Follow the button from the start: true when it comes up after a pull of 50 pixels or five
    /// seconds.
    fn pulled(&mut self, m: (f32, f32)) -> bool {
        let Some(p) = self.press else { return false };
        self.drag |= (m.0 - p.0).hypot(m.1 - p.1) > 50.0 || get_time() - self.since > 5.0;
        if is_mouse_button_down(MouseButton::Left) {
            return false;
        }
        self.press = None;
        self.drag
    }
}

fn project(m: &Mat4, p: Vec3) -> Option<Vec2> {
    let c = *m * p.extend(1.0);
    if c.w <= 1.0 {
        return None;
    }
    let n = c.truncate() / c.w;
    if n.x.abs() > 1.2 || n.y.abs() > 1.2 {
        return None;
    }
    Some(vec2((n.x + 1.0) * 0.5 * screen_width(), (1.0 - n.y) * 0.5 * screen_height()))
}

/// The ray of a place in a window of `size`.
fn mouse_ray(m: &Mat4, mouse: Vec2, size: Vec2) -> (Vec3, Vec3) {
    let inv = m.inverse();
    let ndc = vec2(mouse.x / size.x * 2.0 - 1.0, 1.0 - mouse.y / size.y * 2.0);
    let a = inv * vec4(ndc.x, ndc.y, -1.0, 1.0);
    let b = inv * vec4(ndc.x, ndc.y, 1.0, 1.0);
    let (a, b) = (a.truncate() / a.w, b.truncate() / b.w);
    (a, (b - a).normalize())
}

/// The ground the mouse points at along `ray`: none in a minimised window, which is one dot large
/// while the mouse stays where it was, far beside it.
fn pointed_ground(world: &World, ray: (Vec3, Vec3), size: Vec2) -> Option<Vec3> {
    (size.min_element() > 1.0).then(|| pick_ground(world, ray.0, ray.1)).flatten()
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Look,
    Station,
    Track(Option<usize>),
    /// Laying track from a free point (not attached to any track yet).
    TrackFree([f32; 2]),
    /// Laying track from the middle of a piece, at this arc length; cut when it is built.
    TrackCut(usize, f32),
    /// 'Drop Signal': click on your track.
    Signal,
    /// Double track: click beside your track, then click where it should end.
    Parallel(Option<smr_game::parallel::Start>),
}

impl Tool {
    fn track_stage(self) -> keys::TrackStage {
        match self {
            Tool::Track(None) => keys::TrackStage::ChoosingStart,
            Tool::Track(Some(_)) | Tool::TrackFree(_) | Tool::TrackCut(..) => keys::TrackStage::Laying,
            _ => keys::TrackStage::Off,
        }
    }
}

fn color_u8(c: Color) -> [u8; 4] {
    c.into()
}

/// Flat strip along a 3D polyline, `offset` sideways from the centre line.
/// The lines under the price of planned track (the original's: Fills/Cuts, Structures, grade).
fn quote_lines(quotes: &[smr_game::network::Quote], metric: bool) -> Vec<String> {
    let sum = |f: fn(&smr_game::network::Quote) -> i64| quotes.iter().map(f).sum::<i64>();
    // the steepest of the pieces, each by the grade at its middle
    let mut steep = 0.0f32;
    for p in quotes.iter().flat_map(|q| &q.plan) {
        let pitch = smr_game::structures::pitch(&p.curve, p.curve.derivative(0.5)[2]).to_degrees();
        if pitch.abs() > steep.abs() {
            steep = pitch;
        }
    }
    // the slowest of the curves, as the original shows it
    let slowest = quotes.iter().flat_map(|q| &q.plan).map(|p| smr_game::network::max_speed(&p.curve)).fold(200.0, f32::min);
    vec![
        format!("Fills/Cuts: {}", money(sum(|q| q.earthworks))),
        format!("Structures: {}", money(sum(|q| q.bridges + q.tunnels))),
        format!("Max Speed: {}", smr_game::players::speed(slowest, metric)),
        grade_word(steep, true),
    ]
}

fn strip(pts: &[Vec3], half: f32, offset: f32, lift: f32, color: Color, out: &mut Vec<Mesh>) {
    let mut vertices = Vec::with_capacity(pts.len() * 2);
    let mut indices = Vec::new();
    for (i, p) in pts.iter().enumerate() {
        let d = if i + 1 < pts.len() { pts[i + 1] - *p } else { *p - pts[i - 1] };
        let side = vec3(-d.y, d.x, 0.0).normalize_or_zero();
        for s in [-1.0, 1.0] {
            vertices.push(Vertex {
                position: *p + side * (offset + s * half) + Vec3::Z * lift,
                uv: Vec2::ZERO,
                color: color_u8(color),
                normal: Vec4::ZERO,
            });
        }
        if i + 1 < pts.len() {
            let k = (i * 2) as u16;
            indices.extend_from_slice(&[k, k + 1, k + 2, k + 1, k + 3, k + 2]);
        }
        if vertices.len() > 5_000 {
            break;
        }
    }
    out.push(Mesh { vertices, indices, texture: None });
}

/// Box oriented along `heading`, standing on `base`.
fn oriented_box(base: Vec3, heading: f32, len: f32, width: f32, height: f32, color: Color) -> Mesh {
    let f = vec3(heading.cos(), heading.sin(), 0.0) * (len * 0.5);
    let s = vec3(-heading.sin(), heading.cos(), 0.0) * (width * 0.5);
    let up = Vec3::Z * height;
    let corners = [base - f - s, base + f - s, base + f + s, base - f + s];
    let shade = |k: f32| Color::new(color.r * k, color.g * k, color.b * k, color.a);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut quad = |q: [Vec3; 4], c: Color| {
        let b = vertices.len() as u16;
        for p in q {
            vertices.push(Vertex { position: p, uv: Vec2::ZERO, color: color_u8(c), normal: Vec4::ZERO });
        }
        indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    };
    quad(corners.map(|c| c + up), shade(1.0));
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        quad([a, b, b + up, a + up], shade(0.55 + 0.12 * i as f32));
    }
    Mesh { vertices, indices, texture: None }
}

/// "February, 1843" (the original's date label), or "February 3, 1843" where months are long (1.1).
fn long_date(c: &smr_game::economy::Calendar) -> String {
    const M: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let day = c.day().map(|d| format!(" {d}")).unwrap_or_default();
    format!("{}{day}, {}", M[(c.month.clamp(1, 12) - 1) as usize], c.year)
}

use smr_game::players::{money, set_currency};

fn v3(p: [f32; 3]) -> Vec3 {
    vec3(p[0], p[1], p[2])
}

/// The track tool's picture for where track can start or end: what it is, its place
/// and where the picture's top points.
fn track_mark(game: &Game, at: Option<smr_game::network::Target>) -> Option<(decal::Kind, [f32; 3], f32)> {
    match at? {
        smr_game::network::Target::Node(n) => {
            let node = &game.net.nodes[n];
            Some((decal::Kind::End, node.pos, node.out))
        }
        smr_game::network::Target::Piece(p, s) => {
            let c = &game.net.pieces[p].curve;
            Some((decal::Kind::Middle, c.point_at(s), c.heading(c.t_at(s)) + PI))
        }
        _ => None,
    }
}

/// Rails of a piece of track, and its bridges and tunnels: these cast shadows, rails only show them.
#[derive(Default)]
struct PieceModels {
    rails: Option<GpuModel>,
    bridges: Option<GpuModel>,
    /// With the rails in them.
    tunnels: Option<GpuModel>,
}

/// What the models of a piece of track depend on.
fn piece_key(curve: &smr_game::network::Curve, spans: &[smr_game::structures::Span], platform: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    curve.coeff.iter().flatten().chain(&curve.profile).for_each(|v| v.to_bits().hash(&mut h));
    spans.iter().for_each(|s| (s.kind == smr_game::structures::Kind::Bridge, s.ty, s.start.to_bits(), &s.pieces, s.side).hash(&mut h));
    platform.hash(&mut h);
    h.finish()
}

/// One number for the curves of a plan.
fn plan_key(plan: &[(smr_game::network::Curve, Vec<smr_game::structures::Span>)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    for (c, _) in plan {
        c.coeff.iter().flatten().chain(&c.profile).for_each(|v| v.to_bits().hash(&mut h));
    }
    h.finish()
}

/// Track ribbon: ballast, sleepers and two rails.
fn track_meshes(pts: &[Vec3], out: &mut Vec<Mesh>) {
    strip(pts, 34.0, 0.0, 2.0, Color::from_rgba(112, 100, 86, 255), out);
    // sleepers every ~18 units
    let mut sleepers = Vec::new();
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let d = w[1] - w[0];
        let len = d.length();
        while acc < len {
            let p = w[0] + d * (acc / len);
            let h = d.y.atan2(d.x);
            sleepers.push(oriented_box(p + Vec3::Z * 2.0, h, 7.0, 44.0, 2.5, Color::from_rgba(80, 58, 40, 255)));
            acc += 18.0;
        }
        acc -= len;
    }
    out.extend(sleepers);
    for off in [-11.0, 11.0] {
        strip(pts, 1.8, off, 5.5, Color::from_rgba(185, 185, 190, 255), out);
    }
}

fn train_meshes(t: &Train, net: &smr_game::network::Network, out: &mut Vec<Mesh>) {
    let car_color = |c: &Car| {
        if c.amount <= 0.0 {
            Color::from_rgba(120, 110, 100, 255)
        } else if c.good == 0 {
            Color::from_rgba(58, 73, 168, 255)
        } else {
            Color::from_rgba(200, 170, 60, 255)
        }
    };
    let mut parts = vec![(64.0, 26.0, 30.0, Color::from_rgba(40, 40, 46, 255))];
    parts.extend(t.cars.iter().map(|c| (80.0, 28.0, 34.0, car_color(c))));
    let mut front = t.shown + 40.0;
    for (len, width, height, color) in parts {
        let (a, _) = t.pose(net, front);
        let (b, _) = t.pose(net, front - len);
        let (a, b) = (v3(a), v3(b));
        let mid = (a + b) * 0.5;
        let h = (a.y - b.y).atan2(a.x - b.x);
        out.push(oriented_box(mid + Vec3::Z * 8.0, h, len, width, height, color));
        // wheels/undercarriage
        out.push(oriented_box(mid + Vec3::Z * 3.0, h, len * 0.8, width * 0.7, 5.0, Color::from_rgba(25, 25, 25, 255)));
        front -= len + 8.0;
    }
    // smokestack on the engine
    let (a, _) = t.pose(net, t.shown + 30.0);
    out.push(oriented_box(v3(a) + Vec3::Z * 38.0, 0.0, 8.0, 8.0, 16.0, Color::from_rgba(30, 30, 30, 255)));
}

#[macroquad::main(conf)]
async fn main() {
    #[cfg(target_vendor = "apple")]
    if std::env::args().any(|arg| arg == "--metal-smoke") {
        return metal_smoke::run().await;
    }
    #[cfg(target_os = "ios")]
    ipad::start();
    debug::catch_crashes(health::reports_dir());
    screen::take_no_drops();
    let cli: Vec<String> = std::env::args().collect();
    #[cfg(target_os = "ios")]
    let mut cli = cli;
    // Resume only an explicit quick save. The full menu is still available in play.
    #[cfg(target_os = "ios")]
    if !cli.iter().any(|a| a.starts_with("--")) {
        let path = quick_save_path();
        if path.is_file() && Game::saved_map(&world::install_dir(), &path).is_ok() {
            cli.extend(["--load".to_owned(), path.to_string_lossy().into_owned()]);
        } else {
            // Put both the starting depot and the next town within reach on the first screen.
            cli.extend(
                [
                    "--scenario",
                    "US_East",
                    "--ai",
                    "0",
                    "--city",
                    "Dover",
                    "--look",
                    "-650,-5200",
                    "--dist",
                    "17100",
                    "--pitch",
                    "76",
                    "--yaw",
                    "90",
                ]
                .map(str::to_owned),
            );
        }
    }
    let again = cli.iter().any(|a| a == "--choose-game-dir");
    let place = smr_game::locate::game_dir();
    let found = place.is_ok();
    let state = match place {
        Ok(dir) => again.then(|| format!("The game is read from:\n{}", dir.display())),
        Err(lost) => Some(lost.to_string()),
    };
    if let Some(state) = state {
        // nobody is there to answer when the command line asks for a picture or a list
        if headless::on()
            || ["--scenarios", "--dump-tex", "--screenshot", "--main-menu-shot", "--menu-shot", "--loading-shot"]
                .iter()
                .any(|f| cli.iter().any(|a| a == f))
        {
            eprintln!("{state}");
            headless::exit(2);
        }
        if !finder::ask(state, found).await {
            return;
        }
    }
    let install = world::install_dir();
    eprintln!("game data: {}, version {}", install.display(), smr_game::locate::version(&install));
    smr_game::lang::start(&install);
    // `--dump-tex <name> <png>`: decode a game texture to PNG (inspection)
    if let Some(i) = cli.iter().position(|a| a == "--dump-tex") {
        let name = &cli[i + 1];
        let img = if name.to_lowercase().ends_with(".tga") && install.join(name).is_file() {
            ui::decode_tga(&std::fs::read(install.join(name)).expect("file")).expect("tga")
        } else {
            let assets = smr_game::assets::Assets::open(&install).expect("assets");
            {
                let raw = assets.read(name).expect("texture");
                if name.ends_with(".tga") { ui::decode_tga(&raw).expect("tga") } else { smr_game::dds::decode(&raw).expect("dds") }
            }
        };
        // export_png writes rows bottom-up (it is made for screen reads): flip first
        let row = img.width * 4;
        let bytes: Vec<u8> = img.pixels.chunks(row).rev().flatten().copied().collect();
        Image { bytes, width: img.width as u16, height: img.height as u16 }.export_png(&cli[i + 2]);
        headless::finish();
        headless::cleanup();
        return;
    }
    if cli.iter().any(|a| a == "--scenarios") {
        for (f, n) in world::scenarios(&install) {
            println!("{f:<16} {n}");
        }
        for m in smr_game::maps::all() {
            println!("{:<60}  {}", m.id, m.title);
        }
        headless::finish();
        headless::cleanup();
        return;
    }
    if !headless::on()
        && let Some(size) = asked_size().filter(|&s| s != screen::window_size())
    {
        screen::stretch(size);
        next_frame().await;
    }
    session(install, cli, true, None).await;
}

// The simulation has no GPU handles. Move it between renderers without
// serializing it or running any of the new-game or save restoration logic.
struct Resume {
    game: Game,
    view: Playback,
}

struct Playback {
    cam: Cam,
    ride: Cam,
    paused: bool,
    time_scale: f32,
    sim_clock: f32,
    wind: f32,
    sel_train: Option<usize>,
    lock_train: bool,
    news_old: usize,
}

#[cfg(target_vendor = "apple")]
fn rebuild(install: std::path::PathBuf, driver: smr_game::driver::Driver, resume: Option<Box<Resume>>) {
    quad_snd::voice::silence();
    ui::reset_context();
    smr_game::scene3d::reset_context();
    smr_game::driver::Driver::activate(driver);
    macroquad::Window::from_config(window_config(), async move {
        #[cfg(target_os = "ios")]
        ipad::start();
        session(install, vec![String::new()], false, resume).await;
    });
}

async fn session(install: std::path::PathBuf, mut cli: Vec<String>, mut first: bool, mut resume: Option<Box<Resume>>) {
    ui::init_kit(&install);
    pointer::load(&install);
    // the archives are asked which maps they hold before their list is wanted
    if !headless::on() && !cli.iter().any(|a| a == "--scenario") {
        std::thread::spawn(smr_game::maps::all);
    }
    let mut load = None;
    loop {
        load = match play(&install, &cli, first, load, resume.take()).await {
            #[cfg(target_vendor = "apple")]
            After::Rebuild(driver, next) => {
                rebuild(install, driver, next);
                // The host drops this stage after presenting its last frame.
                // Finishing its future would instead quit the whole app.
                return std::future::pending().await;
            }
            After::Quit if !monkey::on() => break,
            After::Quit | After::Menu if headless::on() => break,
            After::Quit | After::Menu => None,
            After::Load(save) => Some(save),
        };
        // the command line was for the first game
        cli.truncate(1);
        first = false;
        quad_snd::voice::silence();
    }
    if headless::on() {
        if headless::finished() {
            headless::cleanup();
        } else {
            eprintln!("headless run stopped before reaching its end");
            headless::exit(1);
        }
    }
}

/// What comes after a game.
enum After {
    #[cfg(target_vendor = "apple")]
    Rebuild(smr_game::driver::Driver, Option<Box<Resume>>),
    Quit,
    Menu,
    /// A saved game on another player's map, which needs other files.
    Load(std::path::PathBuf),
}

/// From here on the game has the mods the player chose in the main menu.
async fn use_mods(install: &std::path::Path, tex: &mut ui::UiTex) {
    mapsui::installers(install).await;
    if smr_game::files::leave_out(&options::Options::load().mods_off()) {
        *tex = ui::UiTex::new(install);
    }
}

/// A map that cannot be read: a window says why, and the main menu comes back.
async fn cannot_open(e: anyhow::Error, scripted: bool, loading: &loading::Loading, tex: &mut ui::UiTex) -> After {
    eprintln!("map: {e:#}");
    if scripted || headless::on() {
        return After::Quit;
    }
    loading.draw(tex, "Loading");
    ask("File Error", &format!("Failed to open the map. {e:#}"), &["OK"], false).await;
    After::Menu
}

/// The main menu and the game chosen there, or at once the saved one `load`. A command line may
/// ask for a game itself. `first`: the program has just been started.
async fn play(
    install: &std::path::Path,
    args: &[String],
    first: bool,
    load: Option<std::path::PathBuf>,
    resume: Option<Box<Resume>>,
) -> After {
    // the new game screen unless the command line already says what to run
    let scripted = resume.is_some()
        || headless::cli().starts_game(args)
        || ["--scenario", "--screenshot", "--load", "--replay", "--demo", "--run", "--loading-shot"]
            .iter()
            .any(|f| args.iter().any(|a| a == f));
    quit::game(false);
    plan_hand(args);
    script::PLAYING.store(false, std::sync::atomic::Ordering::Relaxed);
    mapsui::installers(install).await;
    smr_game::files::leave_out(&options::Options::load().mods_off());
    // our own rules (F10) are not those of the next game
    smr_game::network::set_shaping(false);
    let mut uitex = ui::UiTex::new(install);
    // the main menu first (Tutorial, Single Player, Load Game, Options, Exit)
    let shot_menu = args.iter().any(|a| a == "--main-menu-shot");
    let menu_shot = args.iter().any(|a| a == "--menu-shot");
    let mut menu_load = load;
    // before it the films the game opens with; its music plays on while the map loads
    let song = if headless::on() || scripted || shot_menu || menu_shot || menu_load.is_some() {
        None
    } else {
        let opts = options::Options::load();
        if first && !opts.skip_opening {
            reel::opening(install, &opts).await;
        }
        Some(sound::MenuSong::new(install, opts.gains()[sound::MUSIC]))
    };
    let mut film = None;
    let seed = if headless::on() {
        0
    } else {
        monkey::draw()
            .unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as usize))
    };
    let map_seed = args.iter().position(|a| a == "--map-seed").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok());
    // Choose the map seed before previewing so generated towns survive launch.
    let fresh = map_seed.unwrap_or(seed as u32);
    let setup = loop {
        let choice = if menu_load.is_some() {
            None
        } else if menu_shot {
            Some(menu::Choice::SinglePlayer)
        } else if scripted && !shot_menu {
            None
        } else {
            Some(menu::main_menu(install, &mut uitex, song.as_ref(), &mut film).await)
        };
        break match choice {
            None => None,
            #[cfg(target_vendor = "apple")]
            Some(menu::Choice::Rebuild(driver)) => return After::Rebuild(driver, None),
            Some(menu::Choice::Exit) => return After::Quit,
            Some(menu::Choice::Tutorial) => Some(menu::Setup {
                folder: "Tutorial".into(),
                layout: Layout { seed: fresh, ..Layout::default() },
                difficulty: 1,
                routing: 1,
                rivals: 0,
                start: None,
                end_year: None,
                unlimited: false,
                rules: Default::default(),
            }),
            Some(menu::Choice::LoadGame) => {
                let path = saves::choose(false, &mut uitex, film.as_mut()).await;
                let good = match &path {
                    Some(p) => can_load(p).await,
                    None => false,
                };
                let Some(path) = path.filter(|_| good) else {
                    // the key or click that closed the window does nothing else
                    next_frame().await;
                    continue;
                };
                menu_load = Some(path);
                None
            }
            Some(menu::Choice::SinglePlayer) => {
                film = None;
                use_mods(install, &mut uitex).await;
                match menu::new_game(install, &mut uitex, fresh).await {
                    Some(s) => Some(s),
                    None => continue,
                }
            }
        };
    };
    drop(film);
    use_mods(install, &mut uitex).await;
    // `--replay <bug report folder>`: its save, camera and switches, paused
    let replay = args.iter().position(|a| a == "--replay").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);
    let menu_loaded = menu_load.is_some();
    let load_arg = args
        .iter()
        .position(|a| a == "--load")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from)
        .or_else(|| replay.as_ref().map(|r| r.join("save.json")))
        .or(menu_load);
    let saved = load_arg.as_ref().and_then(|p| Game::saved_map(install, p).map_err(|e| eprintln!("load: {e:#}")).ok());
    if load_arg.is_some() && saved.is_none() && headless::on() {
        return After::Quit;
    }
    let folder = if let Some(old) = &resume {
        old.game.world.files.folder.clone()
    } else {
        match (&setup, &saved) {
            (_, Some(s)) => s.0.clone(),
            (Some(s), _) => s.folder.clone(),
            _ => args.iter().position(|a| a == "--scenario").and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| "US_East".into()),
        }
    };
    // a player's map brings files of its own
    let Some(place) = mapsui::place(install, &folder).await else { return if scripted { After::Quit } else { After::Menu } };
    let install = place.as_path();
    if smr_game::files::map(install).is_some() {
        uitex = ui::UiTex::new(install);
    }
    ui::goods_of(install);
    // `--loading-shot <png>`: save the loading screen (`--loading-screen N`: the N-th) and quit (check)
    let loading_shot = args.iter().position(|a| a == "--loading-shot").and_then(|i| args.get(i + 1)).cloned();
    let loading = loading::Loading::new(
        install,
        args.iter().position(|a| a == "--loading-screen").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(seed),
        menu_loaded,
    );
    for k in 0..3 {
        loading.draw(&mut uitex, "Loading");
        if k == 2
            && let Some(p) = &loading_shot
        {
            screen_picture().export_png(p);
            headless::finish();
            return After::Quit;
        }
        next_frame().await;
    }
    // `--land`, `--cities`: the Randomize boxes; `--map-seed N`: the same map again;
    // `--map-size 0|1|2`: original, large, huge
    let has = |f: &str| args.iter().any(|a| a == f);
    let (mut game, news_old, new_game, wanted, home, playback) = if let Some(old) = resume {
        let Resume { game, view } = *old;
        set_currency(&game.world.currency);
        smr_game::lang::cities(game.world.cities.iter().map(|c| &c.name));
        (game, view.news_old, false, None, None, Some(view))
    } else {
        let layout = saved.map(|(_, layout)| layout).or_else(|| setup.as_ref().map(|s| s.layout)).unwrap_or_else(|| {
            let size = args.iter().position(|a| a == "--map-size").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(0);
            Layout {
                seed: map_seed.unwrap_or(Layout::default().seed),
                land: has("--land"),
                cities: has("--cities"),
                size,
                ..Layout::default()
            }
            .with_original_sites(&folder, has("--original-city-placement"))
        });
        loading.step(&mut uitex, 0).await;
        let w = match World::load_layout(install, &folder, layout) {
            Ok(w) => w,
            Err(e) => return cannot_open(e, scripted, &loading, &mut uitex).await,
        };
        loading.step(&mut uitex, 1).await;
        // a saved game goes on the map as it was before any track
        let untouched = load_arg.is_some().then(|| w.clone());
        set_currency(&w.currency);
        smr_game::lang::cities(w.cities.iter().map(|c| &c.name));
        let mut game = Game::new(w);
        // `--rules FILE`: rules of its own, as the window with them keeps them
        let file = args.iter().position(|a| a == "--rules").and_then(|i| args.get(i + 1));
        let rules = file.and_then(|f| smr_game::rules::Rules::read(f.as_ref()).map_err(|e| eprintln!("rules: {e:#}")).ok());
        game.set_rules(setup.as_ref().map(|s| s.rules.clone()).or(rules).unwrap_or_default());
        // `--ai N`: computer rivals in a new game (0..=10, default 3)
        // `--difficulty N`: 0 Train Table, 1 Investor (default), 2 Financier, 3 Mogul, 4 Tycoon, 5 Insane
        let level = args.iter().position(|a| a == "--difficulty").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(1);
        let level = setup.as_ref().map_or(level, |s| s.difficulty);
        game.set_difficulty(level);
        game.routing = setup.as_ref().map_or(1, |s| s.routing);
        let rivals = args.iter().position(|a| a == "--ai").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(3);
        let rivals = setup.as_ref().map_or(rivals, |s| s.rivals);
        if let Some((m, y)) = setup.as_ref().and_then(|s| s.start) {
            game.set_start(m, y);
        }
        if let Some(y) = setup.as_ref().and_then(|s| s.end_year) {
            game.goals.end_year = y;
        }
        game.drop_late_eras();
        // Train Table mode has no rivals
        game.add_ai(if game.level().train_table { 0 } else { rivals });
        game.drop_rival_goals();
        // `--rich`: the test mode with unlimited money
        if setup.as_ref().is_some_and(|s| s.unlimited) || args.iter().any(|a| a == "--rich") {
            game.set_unlimited();
        }
        // `--own N`: the player starts with N industries in cities (pictures of the Industries report)
        if let Some(n) = args.iter().position(|a| a == "--own").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<usize>().ok()) {
            let all =
                (0..game.world.cities.len()).flat_map(|c| (0..game.world.industry_types.len()).map(move |t| (c, t))).collect::<Vec<_>>();
            let _ = all.into_iter().filter(|&(c, t)| game.build_industry(c, t).is_ok()).take(n).count();
        }
        // scripted pictures keep the same draw every time
        if !headless::on() && !args.iter().any(|a| a == "--screenshot") {
            game.rng ^= seed as u32;
        }
        // `--city NAME`: start there instead of a drawn city
        let wanted = args
            .iter()
            .position(|a| a == "--city")
            .and_then(|i| args.get(i + 1))
            .and_then(|n| game.world.cities.iter().position(|c| c.name == *n));
        // the cities stand before the first depots come and make room for them then
        if untouched.is_none() {
            game.open_towns(install);
        }
        let home = if args.iter().any(|a| a == "--demo") { wanted } else { game.start_cities(wanted) };
        if !args.iter().any(|a| a == "--demo" || a == "--run") {
            game.wait_for_player();
        }
        // `--news`: fire a random event at once (newspaper check)
        if args.iter().any(|a| a == "--news") {
            game.fire_event();
        }
        // `--load <file>`: start from a saved game
        let mut news_old = 0;
        let new_game = load_arg.is_none();
        if let (Some(p), Some(world)) = (load_arg, untouched) {
            match Game::load_game(world, &p) {
                Ok(g) => {
                    game = g;
                    news_old = game.news.len();
                }
                Err(e) => {
                    eprintln!("load failed: {e:#}");
                    if headless::on() {
                        return After::Quit;
                    }
                    if menu_loaded {
                        ask("File Error", &file_error(&p, &format!("{e:#}.")), &["OK"], false).await;
                        return After::Menu;
                    }
                }
            }
            game.open_towns(install);
        }
        game.tend_towns();
        (game, news_old, new_game, wanted, home, None)
    };
    // options: current; the main menu may have changed them
    let mut opts = options::Options::load();
    smr_game::scene3d::set_texture_quality(opts.textures);
    smr_game::scene3d::set_anisotropy(opts.anisotropy);
    loading.step(&mut uitex, 2).await;
    let t0 = std::time::Instant::now();
    let mut terrain = match Terrain3d::new(&game.world, install, opts.shaders) {
        Ok(t) => t,
        Err(e) => return cannot_open(e, scripted, &loading, &mut uitex).await,
    };
    game.terrain_dirty = None;
    eprintln!("terrain mesh: {:?}", t0.elapsed());
    loading.step(&mut uitex, 3).await;
    let mut models = Models::new(install, &game.world);
    if let Some(m) = models.as_mut().filter(|_| new_game) {
        m.works.begin(&m.assets, &game);
    }
    loading.step(&mut uitex, 4).await;
    let mut scenery = Scenery::load(install);
    let mut clutter = models.as_mut().and_then(|m| scenery.as_mut()?.advance(m, &game.world, opts.trees, game.world.grid));
    let mut clutter_built = 0u32;
    // the Tree Density and Shadow Quality they were made for
    let (mut trees, mut shades) = (opts.trees, opts.shadows);
    let mut fields = smr_game::fields::Fields::new(install, &game.world, &game.net).map_err(|e| eprintln!("grain: {e:#}")).ok();
    // the time the wind has blown and the clouds have drifted (`--sky`: at the start)
    let mut wind = args.iter().position(|a| a == "--sky").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(0.0f32);
    // the clouds' own time, and the moment they are shown at
    let mut optics = optics::Lens::default();
    #[cfg(target_os = "macos")]
    optics.prepare_contacts(&opts);
    let mut atmosphere = atmosphere::Sky::default();
    let (mut sky, mut clouds_at) = (wind, wind);
    // the plan the ground is drawn for: its key, what it changed, since when
    let mut plan_ground: (u64, Option<smr_game::earthworks::Rect>, f64) = (plan_key(&[]), None, 0.0);
    let mut clouds = match smr_game::clouds::Clouds::new(install, &game.world) {
        Ok(c) => c,
        Err(e) => return cannot_open(e, scripted, &loading, &mut uitex).await,
    };
    let clear_sky = Texture2D::from_rgba8(1, 1, &[0; 4]);
    let mut shadows = smr_game::passes::Shadows::new(install, &clouds, shades).expect("shadows");
    let [mut mirror, mut bed] = [(); 2].map(|_| smr_game::mirror::Sight::default());
    // clutter is rebuilt a moment after track cleared trees (it is the slow part)
    let mut clutter_stale: Option<f64> = None;

    // `--screenshot <file.png>`: render a few frames, save the last one, exit.
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1).cloned());
    // `--shots FRAME:NAME,...`: pictures of other frames of the same run, beside that one
    let more_shots: Vec<(u32, std::path::PathBuf)> = args
        .iter()
        .position(|a| a == "--shots")
        .and_then(|i| args.get(i + 1))
        .into_iter()
        .flat_map(|s| s.split(','))
        .filter_map(|e| {
            let (f, name) = e.split_once(':')?;
            Some((f.parse().ok()?, std::path::Path::new(shot.as_ref()?).with_file_name(format!("{name}.png"))))
        })
        .collect();
    let shot_frame: u32 = args.iter().position(|a| a == "--frames").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(5);
    let mut cam = Cam {
        target: vec3(0.0, 0.0, 0.0),
        dist: 30_000.0,
        yaw: PI / 2.0,
        manual_pitch: false,
        pitch: 55f32.to_radians(),
        goal: (Vec2::ZERO, START_DIST, PI / 2.0),
        free: false,
        floor: f32::MIN,
    };
    // the original opens over the player's start city; a saved game as it was left, one of ours
    // without the view over your first station
    let saved = !new_game && wanted.is_none();
    if let Some(s) = game.net.stations.iter().position(|s| s.owner == 0).filter(|_| saved) {
        let p = game.net.station_centre(s);
        cam.target = vec3(p[0], p[1], LOOK_Z);
    } else if let Some(c) = home.filter(|_| !saved).map(|c| &game.world.cities[c]) {
        cam.target = vec3(c.pos[0], c.pos[1], LOOK_Z);
    } else if let Some(p) = game.city("Philadelphia") {
        cam.target = vec3(p[0], p[1], LOOK_Z);
    }
    cam.dist = START_DIST;
    cam.pitch = camera_pitch(cam.dist);
    cam.settle();
    if let Some(v) = game.view.filter(|_| saved) {
        cam.see(Some(&v));
    }
    // the camera locked to a train keeps its own distance and heading for the whole game
    let mut ride = Cam { dist: RIDE_START, yaw: PI / 2.0, ..cam };
    ride.settle();
    // `--year Y`: start later (engines on sale follow the year)
    if let Some(y) = args.iter().position(|a| a == "--year").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()) {
        game.set_start(1, y);
    }
    // `--demo`: scripted Wilmington-Dover line (`--freight [GOOD]`: annex-to-city freight line).
    if args.iter().any(|a| a == "--demo") {
        let freight = args.iter().any(|a| a == "--freight");
        let bridge = args.iter().any(|a| a == "--bridge");
        let built = if freight {
            let good = args.iter().position(|a| a == "--freight").and_then(|i| args.get(i + 1)).filter(|g| !g.starts_with("--"));
            game.demo_freight(good.map(String::as_str)).map(|_| ())
        } else if args.iter().any(|a| a == "--tunnel") {
            game.demo_tunnel().map(|_| ())
        } else if bridge {
            game.demo_bridge().map(|_| ())
        } else {
            // `--line A B`: the scripted line between two other cities
            match args.iter().position(|a| a == "--line") {
                Some(i) if i + 2 < args.len() => game.demo(&args[i + 1], &args[i + 2]),
                _ => game.demo("Wilmington", "Dover"),
            }
        };
        if let Err(e) = built {
            eprintln!("demo failed: {e:#}");
            if game.net.stations.is_empty() {
                std::process::exit(1);
            }
        }
        // `--cross`: a free track crossing the line's longest piece (overpass)
        if args.iter().any(|a| a == "--cross") {
            let p = (0..game.net.pieces.len())
                .filter(|&p| !game.net.is_station_piece(p))
                .max_by(|&a, &b| game.net.pieces[a].curve.length.total_cmp(&game.net.pieces[b].curve.length));
            if let Some(p) = p {
                let c = game.net.pieces[p].curve.clone();
                let t = c.t_at(c.length * 0.5);
                let (m, h) = (c.point(t), c.heading(t) + 0.5);
                let side = |k: f32| [m[0] - h.sin() * k, m[1] + h.cos() * k];
                if let Err(e) = game.build_track_free(side(1800.0), Target::Point(side(-1800.0))) {
                    eprintln!("crossing failed: {e:#}");
                }
            }
        }
        let a = if freight && !game.net.stations.is_empty() {
            let s = game.station_xyz(0);
            [s[0], s[1] + 1500.0]
        } else {
            let first = args.iter().position(|a| a == "--line").and_then(|i| args.get(i + 1));
            game.city(first.map_or("Wilmington", String::as_str)).unwrap_or_default()
        };
        cam.target = vec3(a[0], a[1] - 1500.0, 0.0);
        cam.dist = 2600.0;
        cam.free = true;
        if let Some(d) = args.iter().position(|a| a == "--dist").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()) {
            cam.dist = d;
            let cross = args.iter().any(|a| a == "--cross");
            let s = match game.net.pieces.iter().rev().find(|p| !cross || p.overlap) {
                Some(p) if bridge || cross || args.iter().any(|a| a == "--tunnel") => p.curve.point(0.5),
                _ => game.station_xyz(0),
            };
            cam.target = vec3(s[0], s[1], s[2]);
        }
        let num = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<f32>().ok());
        if let Some(name) = args.iter().position(|a| a == "--city").and_then(|i| args.get(i + 1))
            && let Some(p) = game.city(name)
        {
            cam.target = vec3(p[0], p[1], game.world.height_at([p[0], p[1]]));
        }
        if let Some(name) = args.iter().position(|a| a == "--industry").and_then(|i| args.get(i + 1))
            && let Some(p) = industry_named(&game.world, name)
        {
            cam.target = vec3(p[0], p[1], game.world.height_at(p));
        }
        // `--platform`: a second track at the second station
        if args.iter().any(|a| a == "--platform") {
            if let Err(e) = game.demo_platform() {
                eprintln!("platform failed: {e:#}");
            }
            cam.target = Vec3::from(game.station_xyz(1));
        }
        // `--fork`: a branch off the line's longest piece; `--signal N`: look at signal N
        if args.iter().any(|a| a == "--fork")
            && let Some(p) =
                (0..game.net.pieces.len()).max_by(|&a, &b| game.net.pieces[a].curve.length.total_cmp(&game.net.pieces[b].curve.length))
        {
            let c = game.net.pieces[p].curve.clone();
            let (m, h) = (c.point_at(c.length * 0.5), c.heading(c.t_at(c.length * 0.5)) + 0.4);
            if let Err(e) = game.build_track_cut(p, c.length * 0.5, Target::Point([m[0] + h.cos() * 1500.0, m[1] + h.sin() * 1500.0])) {
                eprintln!("fork failed: {e:#}");
            }
        }
        if let Some(k) = num("--signal")
            && let Some(n) = game.net.nodes.iter().filter(|n| n.signal).nth(k as usize)
        {
            cam.target = v3(n.pos);
        }
        cam.pitch = num("--pitch").unwrap_or(38.0).to_radians();
        cam.yaw = num("--yaw").map_or(PI / 2.0 + 0.5, f32::to_radians);
        let steps: usize =
            args.iter().position(|a| a == "--steps").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(30);
        let mut cars = if game.net.stations.len() >= 2 { game.default_consist(0, 1) } else { Vec::new() };
        // `--cars N`: N cars of the first good, with the cargo for them in stock
        if let (Some(n), Some(&g)) =
            (args.iter().position(|a| a == "--cars").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<usize>().ok()), cars.first())
        {
            cars = vec![g; n.min(8)];
            for p in game.station_producers(0) {
                game.producers[p].recipes.iter_mut().filter(|r| r.output == Some(g)).for_each(|r| r.stock_out = 8.0);
            }
        }
        if !cars.is_empty() && game.buy_train(0, 1, &cars).is_ok() {
            // `--second`: a second train the other way on the same line
            if args.iter().any(|a| a == "--second") {
                let _ = game.buy_train(1, 0, &cars);
            }
            for _ in 0..steps {
                game.step();
            }
        }
    }

    // the view flags without `--demo`
    // `--level N`: every industry of that size (0..2)
    if let Some(n) = args.iter().position(|a| a == "--level").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<u32>().ok()) {
        game.world.industries.iter_mut().for_each(|i| i.level = n);
    }
    // `--look X,Y`: over that point of the map as a player sees it
    let look = args
        .iter()
        .position(|a| a == "--look")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.split_once(','))
        .and_then(|(x, y)| Some([x.parse().ok()?, y.parse().ok()?]));
    if !args.iter().any(|a| a == "--demo") {
        let num = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<f32>().ok());
        let there =
            args.iter().position(|a| a == "--industry").and_then(|i| args.get(i + 1)).and_then(|name| industry_named(&game.world, name));
        if let Some(p) = there {
            cam.target = vec3(p[0], p[1], smr_game::structures::surface(&game.world, p).0);
            cam.free = true;
            cam.dist = num("--dist").unwrap_or(cam.dist);
            cam.pitch = num("--pitch").map_or(cam.pitch, f32::to_radians);
            cam.yaw = num("--yaw").map_or(cam.yaw, f32::to_radians);
        }
        if let Some(p) = look {
            cam.target = vec3(p[0], p[1], LOOK_Z);
            cam.dist = num("--dist").unwrap_or(cam.dist);
            cam.pitch = num("--pitch").map_or(camera_pitch(cam.dist), f32::to_radians);
            cam.yaw = num("--yaw").map_or(cam.yaw, f32::to_radians);
            cam.settle();
            cam.free |= args.iter().any(|a| a == "--pitch" || a == "--yaw");
        }
    }

    // `--run N`: play N world ticks before the first frame (AI rivals build meanwhile)
    if let Some(n) = args.iter().position(|a| a == "--run").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<u64>().ok()) {
        for _ in 0..n {
            game.step();
        }
        for (p, pl) in game.players.iter().enumerate() {
            let count = |it: &mut dyn Iterator<Item = usize>| it.filter(|&o| o == p).count();
            println!(
                "{}: cash {} stations {} track {} trains {}",
                pl.name,
                pl.cash,
                count(&mut game.net.stations.iter().map(|s| s.owner)),
                count(&mut game.net.pieces.iter().map(|s| s.owner)),
                count(&mut game.trains.iter().map(|t| t.owner))
            );
        }
        if let Some(m) = models.as_mut() {
            m.reload();
        }
    }

    // `--save <file>`: write the game after the scripted setup
    if let Some(p) = args.iter().position(|a| a == "--save").and_then(|i| args.get(i + 1))
        && let Err(e) = game.save_game(std::path::Path::new(p))
    {
        eprintln!("save failed: {e:#}");
    }
    let replayed = replay.as_deref().and_then(debug::replay_view);
    if let Some(([x, y, z, dist, yaw, pitch], shaping)) = replayed {
        (cam.target, cam.dist, cam.yaw, cam.pitch) = (vec3(x, y, z), dist, yaw, pitch);
        cam.settle();
        smr_game::network::set_shaping(shaping);
    }
    let follow = args.iter().any(|a| a == "--follow");
    // `--pan X,Y`: every frame the view moves that far, to measure frames while scrolling
    let pan_by = args
        .iter()
        .position(|a| a == "--pan")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.split_once(','))
        .and_then(|(x, y)| Some(vec2(x.parse().ok()?, y.parse().ok()?)));
    // the selected train (`--train N`) and Lock Camera To Train
    let mut sel_train: Option<usize> = args.iter().position(|a| a == "--train").and_then(|i| args.get(i + 1)?.parse().ok());
    let mut lock_train = false;
    // the Customize Train screen: train and the look being edited
    let mut presses: Vec<String> = args
        .iter()
        .position(|a| a == "--press")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_default();
    let mut customize: Option<Customize> = if args.iter().any(|a| a == "--customize") {
        sel_train.filter(|&i| i < game.trains.len()).map(|i| Customize::new(i, game.trains[i].look()))
    } else {
        None
    };
    let mut drag: Option<Vec2> = None;
    // Free Camera has its own view; the map camera can still follow a train.
    let mut flying: Option<Cam> = None;
    let mut tool = Tool::Look;
    // where the left and the right button went down on the map, until they come up
    let mut held_from = [None::<Vec2>; 2];
    #[cfg(target_os = "macos")]
    let mut map_drag = trackpad::Drag::default();
    // height chosen for the free end of the track being laid, and when a held key repeats
    let mut raised: Option<f32> = None;
    let mut raise_again = 0.0f64;
    let mut lay = Lay::default();
    // own colours on all track, buildings and trees see-through: from the opening of
    // a track tool until track is laid or given up; and how far the tool was a frame ago
    let (mut ghost_mode, mut laid) = (false, 0);
    // `--tool station|signal|lay|double|track`: start with that tool in hand, track from the middle of the view,
    // its end `--lift N` above the ground
    match args.iter().position(|a| a == "--tool").and_then(|i| args.get(i + 1)).map(String::as_str) {
        Some("station") => tool = Tool::Station,
        Some("signal") => tool = Tool::Signal,
        Some("lay") => tool = Tool::Track(None),
        Some("double") => tool = Tool::Parallel(None),
        Some("track") => {
            tool = Tool::TrackFree([cam.target.x, cam.target.y]);
            raised = args
                .iter()
                .position(|a| a == "--lift")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<f32>().ok())
                .map(|l| smr_game::structures::surface(&game.world, [cam.target.x, cam.target.y]).0 + l);
        }
        _ => {}
    }
    let mut station_heading = 0.0f32;
    let mut message = String::new();
    let mut frame = 0u32;
    let mut time_scale = 1.0f32;
    // Optional benchmark loop. Return along the same route instead of
    // measuring a stationary camera once the pan reaches the map edge.
    let reverse = args.windows(2).find(|a| a[0] == "--pan-reverse").and_then(|a| a[1].parse::<u32>().ok()).filter(|&n| n > 0);
    let mut paused = replayed.is_some();
    // the era introduction: once, as a new game begins (`--era-intro` in scripted runs)
    let intro = new_game && !game.level().train_table && !opts.skip_era && (!scripted || args.iter().any(|a| a == "--era-intro"));
    let mut era_open = game.world.eras.iter().position(|e| e.end.1 > game.calendar.year).filter(|&k| {
        let era = &game.world.eras[k];
        intro && !era.name.is_empty() && !era.description.is_empty()
    });
    let mut sim_clock = 0.0f32;
    // `--profile`: the time of each stage of a frame, printed after the picture
    if std::env::args().any(|a| a == "--profile") {
        perf::start();
    }
    let mut buy: Option<BuyDialog> = None;
    // the ground from above, drawn as the routing screen opens
    let mut route_map: Option<RenderTarget> = None;
    // a question over the routing screen
    let mut route_ask: Option<RouteAsk> = None;
    // the report screen (F1 to F7); `--goods 3` opens a page on its third entry
    let mut reports = Reports::default();
    for (flag, t) in [
        ("--finance", Tab::Finance),
        ("--market", Tab::Competition),
        ("--goals", Tab::Victory),
        ("--trains", Tab::Trains),
        ("--goods", Tab::Goods),
        ("--industries", Tab::Industries),
        ("--patents", Tab::Patents),
    ] {
        if let Some(i) = args.iter().position(|a| a == flag) {
            reports.show(Some(t));
            reports.pick(args.get(i + 1).and_then(|v| v.parse().ok()));
        }
    }
    // the plates opened to their shares (`--stocks`: all of them)
    let mut shares_open = [args.iter().any(|a| a == "--stocks"); smr_game::players::MAX_PLAYERS];
    // last frame's clickable places of the plates, the exchange and the auction
    let mut top_buttons = tradeui::Buttons::new();
    let mut log = log::Log::default();
    let mut city_list: Option<citylist::CityList> = None;
    let mut naming: Option<naming::Naming> = None;
    // of these two in one corner, the one opened last is on top
    let mut cities_top = false;
    let hud = ui::Hud::new(install);
    // the list above the minimap; `--list trains`, `--list goods`
    let mut list = gamelist::GameList::default();
    list.show(
        args.iter()
            .position(|a| a == "--list")
            .and_then(|i| args.get(i + 1))
            .map(|k| if k == "trains" { gamelist::Kind::Trains } else { gamelist::Kind::Goods }),
    );
    let mut debug = debug::Debug::default();
    debug.meter.expanded = args.iter().any(|a| a == "--fps");
    if args.iter().any(|a| a == "--debug") {
        debug.level = 2;
    }
    // the minimap's picture, what it shows and when it was drawn
    let mut small_map: Option<(u64, f64, smr_game::passes::Mosaic)> = None;
    let mut shade_of_plan = (0.0f64, 0u32, 0usize);
    let mut selected: Option<usize> = args.iter().position(|a| a == "--station").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok());
    let mut news_seen = news_old;
    // the city or industry being looked at (a producer)
    let mut place: Option<usize> = args.iter().position(|a| a == "--place").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok());
    // the page of the place's panel (`--page upgrade|build` for a screenshot) and whose it is
    let mut slide_page = match args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).map(String::as_str) {
        Some("upgrade") => slide::Page::Upgrade,
        Some("build") => slide::Page::Build,
        _ => slide::Page::Main,
    };
    let mut slide_of: Option<slide::Subject> = None;
    // the list of keys over the game (`--keys-help` for a screenshot)
    let mut keys_help = args.iter().any(|a| a == "--keys-help");
    // the track being looked at: its piece and where that starts (pieces renumber on removal)
    let mut picked: Option<(usize, [f32; 3])> = args
        .iter()
        .position(|a| a == "--piece")
        .and_then(|i| args.get(i + 1)?.parse().ok())
        .filter(|&p: &usize| p < game.net.pieces.len())
        .map(|p| (p, game.net.pieces[p].curve.point_at(0.0)));
    loading.step(&mut uitex, 5).await;
    // sounds (not for scripted screenshots)
    let mut ambience = sound::Ambience::new(install);
    let mut train_sounds = trainsound::TrainSounds::new(install);
    let mut sfx = (!headless::on() && args.iter().all(|a| a != "--screenshot")).then(|| {
        let plain = sound::SCRIPTS.iter().map(|s| s.to_string());
        sound::Sfx::load(install, plain.chain(ambience.scripts()).chain(train_sounds.scripts()).collect())
    });
    let mut music = if sfx.is_some() { Some(sound::Music::new(install)) } else { None };
    let mut heard = (game.players[0].ledger.len(), false, 0i64, game.players[0].delivered.iter().sum::<u32>());
    let mut auction_left = -1;
    let mut auction_seen = None;
    // messages in the column at the top left: which, until what tick; and where they stand
    let mut alert_rows: Vec<(Rect, usize)> = Vec::new();
    // the left button went down on the minimap and is still held
    let mut on_minimap = false;
    // the city or industry under the mouse, and since when
    let mut pointed: Option<(usize, f64)> = None;
    // messages with a newspaper or a new engine that wait to be shown, and those opening now
    let newspaper = paper::Paper;
    let mut waiting: Vec<usize> = Vec::new();
    let mut pages: Vec<smr_game::events::Page> = Vec::new();
    let mut announced: Vec<usize> = Vec::new();
    let mut message_seen = (String::new(), 0.0);
    let mut auction_small = false;
    // taken away by a screen over the map, with so many ticks left
    let mut auction_away = None;
    // the last bid seen, and until when its bidder's face shows
    let mut auction_face = (0i64, 0.0f64);
    // `--auction N`: industry N is up for auction (`--auction-small`: as its icon)
    if args.iter().any(|a| a == "--buyout") {
        game.pending_takeover = Some(1);
    }
    if let Some(n) = args.iter().position(|a| a == "--auction").and_then(|i| args.get(i + 1)?.parse().ok()) {
        game.auction = Some(smr_game::game::Auction {
            industry: n,
            bid: 400_000,
            leader: 0,
            ticks: 57,
            since: game.ticks,
            patent: args.iter().any(|a| a == "--patent").then_some(n),
            led: true,
        });
    }
    let mut snapshot = false;
    let mut was_over = game.goals.over;
    // the in-game menu (ToggleGameMenu): open, and a Load Game pick for this frame
    let mut game_menu = args.iter().any(|a| a == "--game-menu");
    // the options Cancel goes back to while their screen is open
    let mut options_open: Option<options::Options> = args.iter().any(|a| a == "--options").then(|| opts.open());
    if options_open.is_some() {
        game_menu = true;
    }
    // `--feature N`: the new-engine screen of engine N in the picture taken
    let feature: Option<usize> = args.iter().position(|a| a == "--feature").and_then(|i| args.get(i + 1)?.parse().ok());
    let (mut last_autosave, mut saving) = (get_time(), None);
    let mut pointer_moved = false;
    let mouse_pin: Option<Vec2> =
        args.iter().position(|a| a == "--mouse").and_then(|i| Some(vec2(args.get(i + 1)?.parse().ok()?, args.get(i + 2)?.parse().ok()?)));
    if args.iter().any(|a| a == "--retire") {
        game.retire();
    }
    // floating income: (position, amount, start time), and what each train had earned
    // the texts over the map: where, what, green or red, since when
    let mut floats: Vec<(Vec3, String, bool, f64)> = Vec::new();
    // not those of the time before the first frame; a picture shows the last few
    let old = game.raised.len().saturating_sub(if shot.is_some() { 6 } else { 0 });
    game.raised.drain(..old);
    let mut failed = false;
    // screenshot helpers: `--station N` opens a station panel, `--buy` the buy dialog
    // `--upgrade N`: upgrade every city station N times (Station, Terminal)
    if let Some(k) = args.iter().position(|a| a == "--upgrade").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<usize>().ok()) {
        game.players[0].cash += 1_000_000;
        for s in 0..game.net.stations.len() {
            for _ in 0..k {
                let _ = game.upgrade_station(s);
            }
        }
    }
    if let Some(s) = args.iter().position(|a| a == "--station").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<usize>().ok()) {
        selected = (s < game.net.stations.len()).then_some(s);
    }
    // `--buy [A B]`: the route screen, for a train between two stations
    if let Some(i) = args.iter().position(|a| a == "--buy") {
        let n = |k: usize| args.get(i + k).and_then(|s| s.parse::<usize>().ok()).unwrap_or(k - 1);
        if n(1).max(n(2)) < game.net.stations.len() {
            buy = Some(BuyDialog::new(&game, n(1), n(2)));
        }
    }

    // the trains as they stood in the list a frame ago, and how many stations and pieces of track there were
    let mut train_ids: Vec<usize> = game.trains.iter().map(|t| t.id).collect();
    let mut built = (game.net.stations.len(), game.net.pieces.len());
    let (mut save_next, mut ask_engine) = (None, false);
    let mut load_next: Option<std::path::PathBuf> = None;
    // what opens by itself while the game runs
    let faces = game.world.portraits.iter().filter(|x| game.players.iter().any(|p| p.name == x.0)).map(|x| x.2.clone());
    uitex.expect(["win_clock.tga", "Newspaper_blank.dds"].map(String::from).into_iter().chain(faces).collect());
    #[cfg(target_os = "ios")]
    {
        smr_game::direct::prepare_shadows();
        if opts.zoom_out > 1
            && let Err(e) = terrain.from_far(&game.world)
        {
            eprintln!("the ground from far out: {e:#}");
        }
    }
    // what the first frame would wait for
    if let Some(m) = models.as_mut() {
        loading.step(&mut uitex, 6).await;
        m.sync_track(&game);
        loading.step(&mut uitex, 7).await;
        m.sync_buildings(&mut game, &[], None);
        #[cfg(target_os = "ios")]
        m.prepare_trains(&game, &loading, &mut uitex).await;
    }
    #[cfg(target_os = "ios")]
    while uitex.prepare_batch() {
        loading.step(&mut uitex, 8).await;
    }
    loading.step(&mut uitex, 8).await;
    plan_hand(args);
    script::PLAYING.store(true, std::sync::atomic::Ordering::Relaxed);
    drop(song);
    if let Some(view) = playback {
        cam = view.cam;
        ride = view.ride;
        paused = view.paused;
        time_scale = view.time_scale;
        sim_clock = view.sim_clock;
        wind = view.wind;
        sel_train = view.sel_train;
        lock_train = view.lock_train;
    }
    quit::game(true);
    loop {
        frame += 1;
        uitex.take();
        let dt = get_frame_time().min(0.1);
        // --mouse X Y pins the pointer (scripted screenshots of hover states)
        let mouse = mouse_pin.unwrap_or_else(|| Vec2::from(mouse_position()));
        // the painting window stands over the running game, or over the report it was opened from;
        // a screen opened later hides it
        if let Some(c) = customize.as_mut() {
            c.report &= reports.open.is_some();
            c.tool &= tool != Tool::Look;
        }
        let painting = buy.is_none() && customize.as_ref().is_some_and(|c| c.report == reports.open.is_some());
        // the report screen covers the map, unless the routing screen covers it
        let covered = reports.open.is_some() && buy.is_none();
        // what is open as the frame begins: the click or key that closes it does nothing else, and
        // the map and the shortcuts have none before
        let menu = game_menu || keys_help || options_open.is_some();
        let end_open = game.goals.over;
        let free_keys = !menu && era_open.is_none() && game.pending_takeover.is_none() && !end_open;
        let no_buy = buy.is_none();
        let riding = lock_train && sel_train.is_some_and(|i| i < game.trains.len());
        let map_seen = no_buy && reports.open.is_none();
        let on_map = free_keys && map_seen;
        // "Jump to city." stands over the running game and has its own clicks and Esc
        let choosing = city_list.is_some();
        // the little window of a stopped game is over the map and can be moved
        let on_paused = paused && on_map && {
            let r = toolui::paused_at().0;
            hold::drag(toolui::PAUSED, r, mouse);
            r.contains(mouse)
        };
        // "Name Train" does the same, and all keys are its own
        let on_name = on_map && !on_paused && naming.as_ref().is_some_and(|n| n.covers(mouse));
        let on_cities = on_map && !on_paused && city_list.as_ref().is_some_and(|c| c.covers(mouse));
        let cities_first = cities_top && !caught();
        let (on_name, on_cities) = (on_name && !(cities_first && on_cities), on_cities && (cities_first || !on_name));
        // the painting window lies over these
        let on_paint = free_keys && painting && !on_paused && customize_rects().0.contains(mouse);
        let (on_name, on_cities) = (on_name && !on_paint, on_cities && !on_paint);
        let on_meter = on_map && !painting && !choosing && naming.is_none() && debug.level == 0 && debug.meter.bounds().contains(mouse);
        if !cfg!(target_os = "ios") && on_meter && is_mouse_button_pressed(MouseButton::Left) {
            debug.meter.toggle();
        }
        let on_log = on_meter || on_paint || on_name || on_cities || on_paused || on_map && log.covers(mouse);
        TYPING.store(false, std::sync::atomic::Ordering::Relaxed);
        if on_map && let Some(n) = naming.as_mut() {
            let answer = n.answer(mouse, !on_cities && !on_paint);
            TYPING.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(naming::Answer::Name(new)) = &answer
                && let Some(t) = game.trains.iter_mut().find(|t| t.id == n.train)
            {
                t.title = Some(new.clone());
            }
            if answer.is_some() {
                naming = None;
            }
        }
        let city_keys = on_map && city_list.as_ref().is_some_and(|c| c.is_down());
        let answer = city_list
            .as_mut()
            .filter(|_| on_map)
            .and_then(|c| c.answer(if on_name || on_paint { Vec2::NEG_ONE } else { mouse }, &log.list));
        let log_keys = on_map && log.choose(if on_paint || on_name || on_cities { Vec2::NEG_ONE } else { mouse });
        // the keys that a list that is let down takes, nothing else does
        if city_keys || log_keys {
            TYPING.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(answer) = answer {
            city_list = None;
            if let citylist::Answer::Jump(i) = answer {
                (flying, drag) = (None, None);
                let p = game.world.cities[i].pos;
                cam.goal.0 = vec2(p[0], p[1]);
                cam.target = cam.goal.0.extend(cam.target.z);
                cam.free = false;
            }
        }
        // Ctrl + F changes only the view. A press begun in one view cannot finish in the other.
        if on_map && is_ctrl_key_pressed(KeyCode::F) {
            flying = flying.is_none().then(|| if riding { ride } else { cam }.for_flight());
            (tool, drag, held_from, on_minimap) = (Tool::Look, None, [None; 2], false);
        }
        let on_ground = on_map && flying.is_none();
        let orbit = map_seen && flying.is_none();
        // (the painting window has it wherever the mouse is)
        let out = farthest(opts.zoom_out, game.world.map_half());
        #[cfg(target_os = "macos")]
        let trackpad = macroquad::miniquad::native::macos::take_trackpad();
        #[cfg(target_os = "macos")]
        let wheel_zoom = !trackpad.scroll;
        #[cfg(not(target_os = "macos"))]
        let wheel_zoom = true;
        if wheel_zoom && on_ground && !on_meter && !painting && focus::wheel_free() {
            let (cam, near) = if riding { (&mut ride, RIDE_DIST[0]) } else { (&mut cam, DIST[0]) };
            cam.goal.1 = (cam.goal.1 - BY_WHEEL * (1.0 + 5.0 * beyond(cam.goal.1)) * pace::wheel()).max(near);
        }
        // (the option may have been changed, or a saved game be from farther out)
        if !cam.free {
            cam.goal.1 = cam.goal.1.min(out);
        }
        let ride_out = RIDE_DIST[1] * out / DIST[1];
        ride.goal.1 = ride.goal.1.min(ride_out);
        // dragging with the wheel held turns the view half a degree a pixel (the right button too: ours)
        let on_alert = alert_rows.iter().any(|r| r.0.contains(mouse));
        if orbit
            && (!(on_log || on_alert) || drag.is_some())
            && (is_mouse_button_down(MouseButton::Right) || is_mouse_button_down(MouseButton::Middle))
        {
            if let Some(prev) = drag {
                if riding { &mut ride } else { &mut cam }.turn((mouse.x - prev.x) * 0.5f32.to_radians());
            }
            drag = Some(mouse);
        } else if flying.is_none() {
            drag = None;
        }
        // on a Mac, Command does what Ctrl does (`keys.rs`)
        let cmd = keys::MAC && (is_key_down(KeyCode::LeftSuper) || is_key_down(KeyCode::RightSuper));
        let shift = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
        let ctrl = cmd || is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
        // Only the active map or free camera receives camera input.
        let camera_keys = on_map && !painting && !choosing && !log.list.focus && !typing() && !caught();
        let mods = held();
        let track = tool.track_stage();
        let train_selected = sel_train.is_some();
        let reports_open = !game.level().train_table && !game.players[0].out;
        let camera_down = |id| {
            if !camera_keys {
                return false;
            }
            let Some(c) = keys::bound(id, true) else { return false };
            key_itself(c.key, macroquad::input::is_key_down)
                && !focus::takes(c.key)
                && keys::camera_modifiers(id, c, mods, |chord| {
                    keys::camera_alias(chord, cmd, on_map, free_keys && no_buy && reports_open)
                        || keys::occupied(chord, train_selected, track)
                })
        };
        let (movement, yaw, tilt, zoom) = camera_input(camera_down);
        let arrows = camera_down(KeyCode::F24) as i32 - camera_down(KeyCode::F23) as i32;
        if on_ground {
            let (active, near, far) = if riding { (&mut ride, RIDE_DIST[0], ride_out) } else { (&mut cam, DIST[0], out) };
            let [closer, farther] = keys::ZOOM.map(is_key_down);
            let by = (zoom + (closer as i32 - farther as i32) as f32).clamp(-1.0, 1.0);
            active.goal.1 = (active.goal.1 - by * 3_000.0 * (1.0 + 5.0 * beyond(active.goal.1)) * dt).clamp(near, far);
            if camera_keys && is_key_pressed(KeyCode::N) {
                active.north();
            }
            if yaw != 0.0 || arrows != 0 {
                active.turn((yaw + arrows as f32) * 100f32.to_radians() * dt);
            }
            if tilt != 0.0 {
                active.tilt(tilt * 45f32.to_radians() * dt);
            }
        }
        // scrolling is up to five times faster from far out, and ten times with Shift or Ctrl
        // held
        let far = (1.0 + 4.0 * ((cam.dist - DIST[0]) / (DIST[1] - DIST[0])).clamp(0.0, 1.0)) * (1.0 + beyond(cam.dist));
        let fast = far * if shift || ctrl { 10.0 } else { 1.0 } * dt;
        let pan = options::Options::key_speed(opts.key_scroll) * fast;
        let edge = options::Options::mouse_speed(opts.mouse_scroll) * fast;
        let f = cam.forward2();
        let r = vec2(f.y, -f.x);
        let mut mv = r * movement.x + f * movement.y;
        for (key, right, ahead) in SCROLL_KEYS {
            // a drop-down box that was clicked has the keys, that of the cities from the start
            if camera_down(key) {
                mv += r * right + f * ahead;
            }
        }
        let mut push = if orbit { mv * pan } else { Vec2::ZERO };
        if let Some(step) = pan_by {
            push += if reverse.is_some_and(|n| (frame - 1) / n % 2 == 1) { -step } else { step };
        }
        // the pointer at the window's edge or past it scrolls too, once it has moved
        pointer_moved |= mouse_delta_position() != Vec2::ZERO;
        if !cfg!(target_os = "ios") && pointer_moved && mouse_pin.is_none() && shot.is_none() && orbit {
            let [right, down] = screen::edges();
            push += (r * right - f * down) * edge;
        }
        if push != Vec2::ZERO {
            let p = (cam.goal.0 + push).clamp(Vec2::splat(-game.world.map_half()), Vec2::splat(game.world.map_half()));
            cam.goal.0 = p;
            if cam.free {
                cam.target = p.extend(cam.target.z);
            }
        }
        if sel_train.is_some_and(|i| i >= game.trains.len()) {
            (sel_train, lock_train) = (None, false);
        }
        cam.glide(&game.world, dt);
        #[cfg(target_os = "ios")]
        if camera_keys && !riding && flying.is_none() {
            ipad::camera(&mut cam, out, game.world.map_half());
        }

        #[cfg(target_os = "macos")]
        {
            let active = camera_keys && on_ground && !riding;
            let k = macroquad::miniquad::window::native_dpi_scale() / macroquad::miniquad::window::dpi_scale();
            let pivot = mouse / k;
            let pan = map_drag.step(pivot, active && tool == Tool::Look, is_mouse_button_down(MouseButton::Left));
            if pan != Vec2::ZERO {
                held_from[0] = None;
            }
            if active {
                let mut motion = gestures::Motion { pan, pivot: Some(pivot), ..Default::default() };
                if !on_log && !on_alert && focus::wheel_free() && !hud.covers(mouse) && !list.rect(&game).contains(mouse) {
                    motion.orbit(vec2(trackpad.x, trackpad.y));
                    motion.pinch(trackpad.magnification.exp(), pivot);
                }
                motion.apply(&mut cam, out, game.world.map_half());
            }
        }

        // the action bar stands for the number keys and M, G, N; with the menu open only its own button works
        let action = if !on_meter && is_mouse_button_pressed(MouseButton::Left) && (on_map || game_menu && options_open.is_none()) {
            hud.action_at(mouse)
        } else {
            None
        };
        let action = action.filter(|&a| on_map && !on_log || a == ui::act::SAVE);
        let act = |i: usize| action == Some(i);
        // the original's shortcuts (KeyMap_ENU.xml), besides the number keys
        let key = |k| on_map && (!ctrl || keys::bound(k, false).is_some()) && is_key_pressed(k);
        let with_ctrl = |k| on_map && is_ctrl_key_pressed(k);
        // an F key, or on a Mac its Command twin; also over the report screen, which they turn (Alt+F4 closes the window)
        let f_key = |f, twin| free_keys && no_buy && (is_key_pressed(f) || cmd && !shift && is_own_key_pressed(twin));
        // the keys of the reports, not in Train Table nor when you are out
        let report_key = |f, twin| reports_open && f_key(f, twin);
        let cmd_shift = |k| cmd && shift && is_own_key_pressed(k);
        // Ctrl+S, Ctrl+L: saved games by name; F9, F12: the quick save
        let (mut save_to, load_from) = (save_next.take(), load_next.take());
        let mut ask_load = with_ctrl(KeyCode::L);
        let mut ask_save = with_ctrl(KeyCode::S);
        // the rules of the game (ours)
        let mut ask_rules = on_map && ctrl && is_own_key_pressed(KeyCode::R);
        //
        if options_open.is_none() && is_key_released(KeyCode::PrintScreen) {
            snapshot = true;
        }
        if with_ctrl(KeyCode::O) || (cmd && on_map && is_own_key_pressed(KeyCode::Comma)) {
            options_open = Some(opts.open());
        }
        let mut options_closed = false;
        // Retire, Quit to Main Menu or Quit to Desktop, asked about at the frame's end
        let mut leave: Option<usize> = None;
        // `--window save|load|quit|rename|rules`: that window at once (check, with `--window-shot`)
        if frame == 5
            && let Some(w) = args.iter().position(|a| a == "--window").and_then(|i| args.get(i + 1))
        {
            (ask_save, ask_load) = (w == "save", w == "load");
            leave = (w == "quit").then_some(6);
            ask_rules = w == "rules";
            naming = game.trains.first().filter(|_| w == "rename").map(|t| naming::Naming::new(t.id, game.train_name(0)));
        }
        // `--options-tab N`, `--options-list N`: the section shown in a picture, a list of it let down
        let number = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)?.parse().ok());
        if let Some(n) = number("--options-tab").filter(|_| frame == 1) {
            options::show_tab(&opts, n, number("--options-list"));
        }
        // Close keyboard help with its current shortcut, Escape or a click.
        if keys_help
            && (is_mouse_button_pressed(MouseButton::Left) || is_key_pressed(KeyCode::Escape) || is_ctrl_key_pressed(KeyCode::Slash))
        {
            (keys_help, options_closed) = (false, true);
        } else if is_ctrl_key_pressed(KeyCode::Slash) && (on_map || game_menu) && options_open.is_none() {
            (keys_help, game_menu) = (true, false);
        }
        if let Some(snap) = &options_open {
            if let options::Outcome::Close(keep) = options::update(&mut opts, mouse) {
                if keep {
                    opts.save();
                    #[cfg(target_vendor = "apple")]
                    if let Some(driver) = opts.replacement(snap) {
                        let view = Playback { cam, ride, paused, time_scale, sim_clock, wind, sel_train, lock_train, news_old: news_seen };
                        return After::Rebuild(driver, Some(Box::new(Resume { game, view })));
                    }
                } else {
                    opts.restore(snap.clone());
                }
                options_open = None;
                options_closed = true;
            }
        } else if game_menu && is_mouse_button_pressed(MouseButton::Left) {
            match (0..GAME_MENU.len()).find(|&i| game_menu_rect(i).contains(mouse)) {
                Some(0) => game_menu = false,
                Some(1) => (options_open, game_menu) = (Some(opts.open()), false),
                Some(2) => (ask_rules, game_menu) = (true, false),
                Some(3) => (ask_save, game_menu) = (true, false),
                Some(4) => (ask_load, game_menu) = (true, false),
                Some(5) if game.level().train_table => {}
                Some(k) => leave = Some(k),
                None => {}
            }
        }
        if key(KeyCode::Key1) || (key(KeyCode::B) && sel_train.is_none()) || act(1) {
            (tool, flying, drag) = (Tool::Station, None, None);
            message.clear();
        }
        if key(KeyCode::Key2) || key(KeyCode::T) || act(ui::act::TRACK) {
            (tool, flying, drag) = (Tool::Track(None), None, None);
            message.clear();
        }
        if key(KeyCode::D) || act(ui::act::PARALLEL) {
            (tool, flying, drag) = (Tool::Parallel(None), None, None);
            message.clear();
        }
        if on_map && (is_key_pressed(KeyCode::F9) || cmd_shift(KeyCode::S)) {
            save_to = Some(quick_save_path());
        }
        game.view = Some(cam.view());
        if let Some(path) = save_to {
            match game.save_game(&path) {
                Ok(()) => {
                    #[cfg(target_os = "ios")]
                    if path == quick_save_path() {
                        ipad::saved();
                    }
                    game.note(SAVED);
                }
                Err(e) => {
                    drag = None;
                    not_saved(&path, &e).await;
                }
            }
        }
        // asks first, and only when there is a quick save
        let ask_quick =
            (on_map || game.goals.over && !menu) && (is_key_pressed(KeyCode::F12) || cmd_shift(KeyCode::L)) && quick_save_path().exists();
        let mut load = None;
        if let Some(path) = load_from {
            drag = None;
            // a save of another map brings its own land
            // (and the same map the land as it was before any track)
            let (folder, layout) = Game::saved_map(install, &path).unwrap_or((game.world.files.folder.clone(), game.world.layout));
            match mapsui::place(install, &folder).await {
                // (a mod switched on or off since then changes the files as well)
                Some(p) if p == install && !smr_game::files::leave_out(&opts.mods_off()) => load = Some((path, folder, layout)),
                Some(_) => return After::Load(path),
                // a window told why; the game goes on
                None => {}
            }
        }
        if let Some((path, folder, layout)) = load {
            let loading = loading::Loading::new(install, frame as usize, true);
            loading.step(&mut uitex, 0).await;
            let world = World::load_layout(install, &folder, layout);
            loading.step(&mut uitex, 1).await;
            let read = world.and_then(|w| Game::load_game(w, &path));
            loading.step(&mut uitex, 8).await;
            message = match read {
                Ok(g) => {
                    let same_map = g.world.files.folder == game.world.files.folder;
                    game = g;
                    set_currency(&game.world.currency);
                    smr_game::lang::cities(game.world.cities.iter().map(|c| &c.name));
                    game.open_towns(install);
                    game.terrain_dirty = None;
                    was_over = game.goals.over;
                    match Terrain3d::new(&game.world, install, opts.shaders) {
                        Ok(t) => terrain = t,
                        Err(e) => eprintln!("terrain: {e:#}"),
                    }
                    news_seen = game.news.len();
                    small_map = None;
                    scenery = Scenery::load(install);
                    clutter = None;
                    clutter_stale = Some(0.0);
                    (sel_train, lock_train) = (None, false);
                    (flying, held_from, on_minimap) = (None, [None; 2], false);
                    cam.see(game.view.as_ref());
                    if game.view.is_none()
                        && let Some(s) = game.net.stations.iter().position(|s| s.owner == 0)
                    {
                        let p = game.net.station_centre(s);
                        cam.goal.0 = vec2(p[0], p[1]);
                        cam.target = cam.goal.0.extend(cam.target.z);
                    }
                    ride = Cam { dist: RIDE_START, yaw: PI / 2.0, ..cam };
                    ride.settle();
                    // models go by their number in the lists of the map
                    match models.as_mut().filter(|_| same_map) {
                        Some(m) => m.reload(),
                        None => models = Models::new(install, &game.world),
                    }
                    #[cfg(target_os = "ios")]
                    if let Some(m) = &mut models {
                        m.sync_track(&game);
                        m.sync_buildings(&mut game, &[], None);
                        m.prepare_trains(&game, &loading, &mut uitex).await;
                    }
                    fields = smr_game::fields::Fields::new(install, &game.world, &game.net).map_err(|e| eprintln!("grain: {e:#}")).ok();
                    plan_ground = (self::plan_key(&[]), None, 0.0);
                    // the windows, questions, texts and sounds of the old game go with it
                    (buy, route_ask, customize, era_open, city_list, naming) = (None, None, None, None, None, None);
                    (selected, place, picked, tool) = (None, None, None, Tool::Look);
                    (reports, list, log) = (Reports::default(), gamelist::GameList::default(), log::Log::default());
                    shares_open = [false; smr_game::players::MAX_PLAYERS];
                    top_buttons.clear();
                    alert_rows.clear();
                    pages.clear();
                    floats.clear();
                    (waiting, announced) = (Vec::new(), Vec::new());
                    failed = false;
                    heard = (game.players[0].ledger.len(), false, 0, game.players[0].delivered.iter().sum::<u32>());
                    (auction_left, auction_seen) = (-1, None);
                    if let Some(m) = music.as_mut() {
                        m.forget();
                    }
                    sim_clock = 0.0;
                    String::new()
                }
                Err(e) => format!("Load failed: {e:#}"),
            };
        }
        if key(KeyCode::Key4) || act(2) {
            (tool, flying, drag) = (Tool::Signal, None, None);
            message.clear();
        }
        if key(KeyCode::Key3) || key(KeyCode::R) || act(3) {
            // With just one possible pair, offer the ordinary editable route and consist.
            #[cfg(target_os = "ios")]
            let dialog = ipad::suggest_route(&game).unwrap_or_else(|| BuyDialog::empty(&game));
            #[cfg(not(target_os = "ios"))]
            let dialog = BuyDialog::empty(&game);
            buy = Some(dialog);
            tool = Tool::Look;
            message.clear();
        }
        let mut ui_click = on_log;
        // a button was pressed in this frame: it clicks once, below
        let mut button = action.is_some();
        if covered
            || action.is_some()
            || (is_mouse_button_pressed(MouseButton::Left) && hud.covers(mouse) && ui::minimap_pick(mouse, game.world.map_half()).is_none())
        {
            ui_click = true;
        }
        let on_list = !covered
            && !on_log
            && list.rect(&game).contains(mouse)
            && ui::minimap_pick(mouse, game.world.map_half()).is_none()
            && !hud.covers(mouse);
        if on_list && is_mouse_button_pressed(MouseButton::Left) {
            ui_click = true;
            let taken = if on_map { list.click(&game, mouse, sel_train) } else { None };
            button |= taken.is_some();
            if let Some(Some(gamelist::Picked(i, again))) = taken {
                // a second click brings the view over the train
                if again {
                    (flying, drag) = (None, None);
                    let p = game.trains[i].pose(&game.net, game.trains[i].shown).0;
                    cam.goal.0 = vec2(p[0], p[1]);
                }
                (sel_train, selected) = (Some(i), None);
                lock_train &= again;
            }
        }
        // F11: debug overlay; F10: our track shaping on/off (off by default = original);
        // not over the options, where a key may be pressed to be a command's
        let ours = options_open.is_none() && !options_closed && no_buy;
        #[cfg(target_os = "ios")]
        if ipad::meter_tapped() {
            debug.meter.toggle();
        }
        if ours && shift && (is_key_pressed(KeyCode::F11) || (cmd && is_own_key_pressed(KeyCode::D))) {
            debug.meter.toggle();
        } else if ours && (is_key_pressed(KeyCode::F11) || (cmd && !shift && is_own_key_pressed(KeyCode::D))) {
            debug.level = (debug.level + 1) % 3;
        }
        if ours && is_ctrl_key_pressed(KeyCode::B) {
            debug.ask = true;
        }
        // test helpers, only with the debug panel open
        if ours && debug.level > 0 && is_ctrl_key_pressed(KeyCode::M) {
            game.players[0].cash += 1_000_000;
        }
        if ours && debug.level > 0 && is_ctrl_key_pressed(KeyCode::T) {
            for _ in 0..240 {
                game.step();
            }
            message = "Skipped one minute".into();
        }
        if ours && (is_key_pressed(KeyCode::F10) || cmd_shift(KeyCode::K)) {
            smr_game::network::set_shaping(!smr_game::network::shaping());
            message = format!("Track follows the land: {}", if smr_game::network::shaping() { "on" } else { "off" });
        }
        // F8: sound and music on/off
        if ours && (is_key_pressed(KeyCode::F8) || cmd_shift(KeyCode::A)) {
            opts.mute = !opts.mute;
            opts.save();
        }
        screen::fill(opts.full_screen && !monkey::on(), opts.window, opts.ui_scale);
        // what the options say of the graphics shows at once (the original wants a new game for
        // the shaders and shadows)
        smr_game::scene3d::set_texture_quality(opts.textures);
        smr_game::scene3d::set_anisotropy(opts.anisotropy);
        if opts.shaders != terrain.quality() {
            match Terrain3d::new(&game.world, install, opts.shaders) {
                Ok(t) => terrain = t,
                Err(e) => {
                    eprintln!("terrain: {e:#}");
                    opts.shaders = terrain.quality();
                }
            }
        }
        if opts.shadows != shades {
            shades = opts.shadows;
            shadows = smr_game::passes::Shadows::new(install, &clouds, shades).expect("shadows");
        }
        if opts.trees != trees {
            (trees, clutter_stale) = (opts.trees, Some(0.0));
            if let Some(scene) = &mut scenery {
                scene.scan = None;
            }
        }
        let gains = opts.gains();
        if let Some(s) = sfx.as_mut() {
            s.gains = gains;
        }
        // the score goes to the Hall of Fame as the retirement screen opens
        if game.goals.over && !was_over && !scripted {
            let (score, career) = game.retirement();
            fame::add(fame::Entry { name: opts.player_name.clone(), career, score });
        }
        was_over = game.goals.over;
        if let Some(sfx) = sfx.as_ref() {
            // new ledger lines: building; a double track is paid for piece by piece, but sounds once
            //
            let ledger = &game.players[0].ledger;
            let new = || ledger.iter().skip(heard.0).map(|l| l.0.as_str());
            if new().any(|l| l == "Track") {
                sfx.play("AS2D_LAYTRACK");
            }
            if new().any(|l| l.starts_with("Station")) {
                let annex = game.net.stations.iter().rev().find(|s| s.owner == 0).is_some_and(|s| matches!(s.serves, Serves::Industry(_)));
                sfx.play(if annex { "AS2D_LAYANNEX" } else { "AS2D_LAYDEPOT" });
            }
            heard.0 = ledger.len();
            // no other income has a sound, and this none behind a report
            let paid = game.players[0].delivered.iter().sum::<u32>();
            if paid > std::mem::replace(&mut heard.3, paid) && reports.open.is_none() {
                sfx.play("AS2D_CASH");
            }
            if std::mem::take(&mut failed) {
                sfx.play("AS2D_ERROR");
            }
            let bid = game.auction.as_ref().map_or(0, |a| a.bid);
            match (game.auction.is_some(), heard.1) {
                (true, false) => sfx.play("AS2D_AUCTION_GAVEL_START"),
                (false, true) => sfx.play("AS2D_AUCTION_GAVEL_END"),
                (true, true) if bid != heard.2 => sfx.play("AS2D_AUCTION_BID"),
                _ => {}
            }
            // the clock: every 2 s, and a second one each second of the last 5
            let left = game.auction.as_ref().map_or(-1, |a| a.ticks);
            if left != auction_left && left > 0 {
                if left % 8 == 0 {
                    sfx.play("AS2D_AUCTION_TICK");
                }
                if left <= 20 && left % 4 == 0 {
                    sfx.play("AS2D_AUCTION_TIME_RUNNING_OUT");
                }
            }
            auction_left = left;
            heard.1 = game.auction.is_some();
            heard.2 = bid;
        }
        let pressed = [(KeyCode::G, KeyCode::Unknown, ui::act::CYCLE), (KeyCode::ScrollLock, KeyCode::Key0, ui::act::CENTER)];
        let report_keys = [
            (KeyCode::F5, KeyCode::Key5, ui::act::GOODS),
            (KeyCode::F6, KeyCode::Key6, ui::act::INDUSTRIES),
            (KeyCode::F7, KeyCode::Key7, ui::act::PATENTS),
        ];
        let pressed = pressed
            .into_iter()
            .find(|p| on_map && f_key(p.0, p.1))
            .or(report_keys.into_iter().find(|p| report_key(p.0, p.1)))
            .map(|p| p.2)
            .or(with_ctrl(KeyCode::G).then_some(ui::act::CITY));
        // `.` and `,`: your next train or station in turn, the camera jumps there
        if key(KeyCode::Period) {
            let own: Vec<usize> = game.trains_in_order().into_iter().filter(|&i| game.trains[i].owner == 0).collect();
            let next = own.iter().position(|&i| sel_train == Some(i)).map_or(0, |k| (k + 1) % own.len());
            if let Some(&i) = own.get(next) {
                (flying, drag) = (None, None);
                // another train than the locked one frees the camera
                lock_train &= sel_train == Some(i);
                (sel_train, selected) = (Some(i), None);
                let p = game.trains[i].pose(&game.net, game.trains[i].shown).0;
                cam.goal.0 = vec2(p[0], p[1]);
                cam.target = cam.goal.0.extend(cam.target.z);
            }
        }
        if key(KeyCode::Comma) {
            let own: Vec<usize> = (0..game.net.stations.len()).filter(|&s| game.net.stations[s].owner == 0).collect();
            if let Some(s) = own.iter().copied().find(|&s| selected.is_some_and(|x| s > x)).or(own.first().copied()) {
                (flying, drag) = (None, None);
                (sel_train, lock_train, selected) = (None, false, Some(s));
                let p = game.station_xyz(s);
                cam.goal.0 = vec2(p[0], p[1]);
                cam.target = cam.goal.0.extend(cam.target.z);
            }
        }
        // Option/Alt + A locks the camera to the selected train, C repaints it
        if let Some(i) = sel_train.filter(|&i| i < game.trains.len() && game.trains[i].owner == 0) {
            if key(KeyCode::A) {
                lock_train = !lock_train;
                if lock_train {
                    (flying, drag) = (None, None);
                }
            }
            if key(KeyCode::C) && customize.is_none() {
                customize = Some(Customize { tool: tool != Tool::Look, ..Customize::new(i, game.trains[i].look()) });
            }
        }
        match action.or(pressed) {
            Some(ui::act::PAUSE) => paused = !paused,
            Some(ui::act::PLAY) => paused = false,
            // CycleGameSpeed: Play → FFPlay → HalfPlay
            Some(ui::act::CYCLE) => {
                time_scale = if time_scale == 1.0 {
                    2.0
                } else if time_scale > 1.0 {
                    0.5
                } else {
                    1.0
                }
            }
            // ResetCameraPosition: over the player's first station,
            // heading 0, distance 5000; it glides there. Nothing without a station. Locked to a
            // train, only that view turns
            Some(ui::act::CENTER) => {
                if let Some(s) = game.net.stations.iter().position(|s| s.owner == 0) {
                    (flying, drag) = (None, None);
                    let p = game.net.station_centre(s);
                    cam.goal.0 = vec2(p[0], p[1]);
                    let cam = if riding { &mut ride } else { &mut cam };
                    cam.goal.1 = 5000.0;
                    cam.north();
                    cam.manual_pitch = false;
                    cam.free = false;
                }
            }
            Some(ui::act::CITY) => {
                cities_top |= city_list.is_none();
                city_list.get_or_insert_with(|| citylist::CityList::new(game.world.cities.iter().map(|c| c.name.as_str())));
                log.list.focus = false;
            }
            Some(a @ (ui::act::GOODS | ui::act::INDUSTRIES | ui::act::PATENTS)) => {
                reports.toggle(match a {
                    ui::act::GOODS => Tab::Goods,
                    ui::act::INDUSTRIES => Tab::Industries,
                    _ => Tab::Patents,
                });
            }
            Some(ui::act::SLOWER) => time_scale = (time_scale * 0.5).max(0.25),
            Some(ui::act::FASTER) => time_scale = (time_scale * 2.0).min(16.0),
            Some(ui::act::SAVE) => game_menu = !game_menu,
            _ => {}
        }
        // a press on the minimap lets go of a train the camera is locked to and puts the view there
        // at once, and so does dragging on; not from a track half planned, and with the track tool
        // only the press
        let press = is_mouse_button_pressed(MouseButton::Left);
        let there = ui::minimap_pick(mouse, game.world.map_half()).filter(|_| on_map && !on_log);
        on_minimap = if press { there.is_some() } else { on_minimap && is_mouse_button_down(MouseButton::Left) };
        if let Some(p) = there.filter(|_| on_minimap) {
            let still = match tool {
                Tool::Track(None) | Tool::Parallel(None) => !press,
                Tool::Look | Tool::Station | Tool::Signal => false,
                _ => true,
            };
            lock_train &= !press;
            if !still {
                (flying, drag) = (None, None);
                cam.goal.0 = vec2(p[0], p[1]);
                cam.target = cam.goal.0.extend(cam.target.z);
            }
            ui_click = true;
        }
        // buy dialog: clicks toggle goods, Enter or the Buy row buys
        // buyout window: Merge or Liquidate the company just bought outright
        if let Some(c) = game.pending_takeover {
            let (_, _, scrap, merge) = buyout_rects(&game, c);
            if is_mouse_button_pressed(MouseButton::Left) && (scrap.contains(mouse) || merge.contains(mouse)) {
                game.resolve_takeover(scrap.contains(mouse));
                ui_click = true;
            }
        }
        // Esc goes to what was opened last, not to the painting window when a tool was taken up since
        // or a dialogue is open
        let paint_esc = naming.is_none() && !choosing && (tool == Tool::Look || customize.as_ref().is_some_and(|c| c.tool));
        // these have an Esc of their own, and the buyout waits for its answer
        let mut own_esc = covered
            || choosing
            || painting && free_keys && paint_esc
            || route_ask.is_some()
            || era_open.is_some()
            || game.pending_takeover.is_some();
        let mut close = false;
        if let Some(c) = customize.as_mut().filter(|_| painting && free_keys) {
            let (r, hits) = customize_rects();
            // `--press SkinNext,LogoNext,Hue:X:Y,Apply`: work the controls by name (screenshot checks)
            if !presses.is_empty() && c.train < game.trains.len() {
                let skins = models.as_mut().and_then(|m| m.engine(&game.trains[c.train].engine, c.look)).map_or(1, |e| e.skins);
                for p in presses.drain(..) {
                    let mut f = p.split(':');
                    let name = f.next().unwrap_or_default();
                    if let Some(h) = hits.iter().find(|h| format!("{:?}", h.1) == name) {
                        close |= c.press(h.1, &mut game, [skins, uitex.logos()]);
                        if let (Some(x), Some(y)) =
                            (f.next().and_then(|v| v.parse::<f32>().ok()), f.next().and_then(|v| v.parse::<f32>().ok()))
                        {
                            c.drag_to(vec2(h.0.x + x * h.0.w, h.0.y + y * h.0.h));
                            c.drag = None;
                        }
                    }
                }
                eprintln!("customize: {:?} of {skins} skins", c.look);
            }
            let click = is_mouse_button_pressed(MouseButton::Left);
            if c.train >= game.trains.len() || paint_esc && is_key_pressed(KeyCode::Escape) {
                close = true;
            } else if click && r.contains(mouse) && !on_paused {
                ui_click = true;
                let skins = models.as_mut().and_then(|m| m.engine(&game.trains[c.train].engine, c.look)).map_or(1, |e| e.skins);
                if let Some(h) = hits.iter().find(|h| h.0.contains(mouse)) {
                    close = c.press(h.1, &mut game, [skins, uitex.logos()]);
                }
            }
            hold::drag("Customize Train", r, mouse);
            c.keys();
            if focus::has_wheel() {
                c.away = (c.away - 50.0 * pace::wheel()).clamp(200.0, 500.0);
            }
            if c.drag.is_some() {
                c.drag_to(mouse);
                if !is_mouse_button_down(MouseButton::Left) {
                    c.drag = None;
                }
            }
        }
        if close {
            customize = None;
        }
        // the report screen
        if covered && free_keys {
            if is_key_pressed(KeyCode::Escape) && !painting {
                reports.show(None);
            }
            let hit = if is_mouse_button_pressed(MouseButton::Left) && !on_paint { reports.click(mouse) } else { None };
            button |= hit.is_some();
            match hit.flatten() {
                Some(Ask::Buy(c)) => _ = game.buy_share(c),
                Some(Ask::Sell(c)) => _ = game.sell_share(c),
                Some(Ask::Route(i)) => buy = Some(BuyDialog::for_train(&game, i)),
                Some(Ask::Upgrade(i)) => buy = Some(BuyDialog { runs: true, ..BuyDialog::to_swap(&game, i) }),
                Some(Ask::Customize(i)) => customize = Some(Customize { report: true, ..Customize::new(i, game.trains[i].look()) }),
                Some(Ask::Scrap(i)) => {
                    message = refusal(game.sell_train(i));
                    (sel_train, lock_train) = (None, false);
                }
                Some(Ask::View(i)) => {
                    (flying, drag) = (None, None);
                    (sel_train, lock_train, selected) = (Some(i), true, None);
                    reports.show(None);
                }
                Some(Ask::Industry(p)) => {
                    (flying, drag) = (None, None);
                    lock_train = false;
                    let at = game.seen_at(p);
                    cam.goal.0 = vec2(at[0], at[1]);
                    reports.show(None);
                }
                None => {}
            }
        }
        // what a question over the routing screen was answered; No leaves the screen as it was
        let (asked, mut confirm, mut agreed) = (route_ask.is_some(), false, None);
        if asked {
            let (r, yes, no) = route_ask_rects();
            hold::drag("Transfer Train", r, mouse);
            let click = is_mouse_button_pressed(MouseButton::Left);
            ui_click = true;
            if (click && yes.contains(mouse)) || is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                (confirm, agreed) = (true, route_ask.take());
            } else if (click && no.contains(mouse)) || is_key_pressed(KeyCode::Escape) {
                route_ask = None;
            }
        }
        if let Some(d) = buy.as_mut().filter(|_| !asked && free_keys) {
            // (not the click in the report that opened it)
            let listed = d.picking.is_none() && !no_buy && routeui::choose_priority(d, mouse);
            if listed {
                TYPING.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let hit =
                if is_mouse_button_pressed(MouseButton::Left) && !no_buy { route_hit(&game, d, mouse).filter(|_| !listed) } else { None };
            // the routing screen covers the map
            ui_click = true;
            let (mut close, mut done) = (false, true);
            d.weigh(&game);
            let sale = d.hall(&game);
            let picking = d.picking.is_some();
            // Route bindings consume the press before panel deletion or Enter confirmation.
            let handled = !picking
                && !no_buy
                && hit.is_none()
                && d.route_key(
                    is_ctrl_key_pressed(KeyCode::Tab),
                    is_key_pressed(KeyCode::F),
                    is_key_pressed(KeyCode::Delete) || is_key_pressed(keys::REMOVE),
                    is_ctrl_key_pressed(KeyCode::Backspace),
                );
            // A route shortcut can share a chord with the game menu.
            own_esc |= handled;
            let enter = !handled && enter_pressed();
            if let Some(e) = d.picking {
                let k = sale.iter().position(|&x| x == e).unwrap_or(0);
                let (left, right) = (KeyCode::Left, KeyCode::Right);
                let over = if is_mouse_button_down(MouseButton::Left) { route_hit(&game, d, mouse) } else { None };
                let way = match over {
                    Some(RouteHit::Previous) => -1,
                    Some(RouteHit::Next) => 1,
                    _ => i32::from(is_key_down(right)) - i32::from(is_key_down(left)),
                };
                let pressed = matches!(hit, Some(RouteHit::Previous | RouteHit::Next)) || is_key_pressed(left) || is_key_pressed(right);
                // ours, as mods bring many: held down it goes on by itself, and the wheel turns the hall
                let now = get_time();
                let steps = if pressed || (way != 0 && now >= d.again) {
                    d.again = now + if pressed { 0.5 } else { 0.12 };
                    way
                } else {
                    -pace::wheel_steps(1)
                };
                if way == 0 {
                    d.again = f64::INFINITY;
                }
                let to = if steps == 0 { None } else { k.checked_add_signed(steps as isize) };
                let next = to.and_then(|k| sale.get(k));
                let keyed = is_key_pressed(left) || is_key_pressed(right);
                if let Some(&next) = next {
                    d.picking = Some(next);
                }
                if let Some(s) = sfx.as_mut().filter(|_| next.is_some() || keyed) {
                    s.play(if next.is_some() { "AS2D_ROUNDHOUSE_SELECT" } else { "AS2D_ERROR" });
                }
                // its key closes the hall even over an engine that can not pull the route's cars
                let taken = is_key_pressed(keys::SELECT);
                // The menu must not handle a picker shortcut after the hall closes.
                own_esc |= keyed || taken;
                if let Some(s) = sfx.as_mut().filter(|_| taken) {
                    s.play("AS2D_BUTTONCLICK");
                }
                let chosen = hit == Some(RouteHit::Select) || taken && routeui::can_pull(&game, d, e);
                if chosen {
                    d.engine = e;
                }
                if chosen || taken || hit == Some(RouteHit::Back) {
                    d.picking = None;
                    // "Upgrade" asks for no more: the engine is paid for at once, the same one too
                    //
                    if let Some(i) = d.train.filter(|_| d.swap) {
                        if chosen {
                            message = refusal(game.upgrade_train(i, e));
                        }
                        close = true;
                    }
                } else if hit == Some(RouteHit::Find) {
                    ask_engine = true;
                }
            } else if let Some(RouteHit::Station(s)) = hit
                && s < game.net.stations.len()
            {
                done = routeui::can_add(&game, d)(s);
                if done {
                    let open = (d.popup && !d.beside).then_some(d.edit);
                    d.add_stop(s, opts.copy_consists);
                    routeui::arrange(&game, d, open);
                    (d.popup, d.beside) = (true, false);
                }
            } else if hit == Some(RouteHit::Change) {
                d.picking = Some(d.engine);
            }
            match hit {
                Some(RouteHit::Stop(k)) if !(d.popup && d.edit == k) => (d.edit, d.popup, d.beside) = (k, true, false),
                // a click in the list opens the panel beside it
                Some(RouteHit::Row(k)) => {
                    if d.popup && d.edit != k {
                        routeui::step_aside(&game, d, d.edit);
                    }
                    (d.edit, d.popup, d.beside) = (k, true, true);
                }
                Some(RouteHit::Close) => d.shut(&game),
                Some(RouteHit::Car(i)) => d.drop_car(i, opts.copy_consists),
                Some(RouteHit::Good(g)) => done = d.add_car(g, opts.copy_consists),
                Some(RouteHit::Wait) if !d.plan.is_empty() => d.plan[d.edit].wait_full = !d.plan[d.edit].wait_full,
                Some(RouteHit::Clear) if !d.plan.is_empty() => {
                    while !d.plan[d.edit].cars.is_empty() {
                        d.drop_car(0, opts.copy_consists);
                    }
                }
                Some(RouteHit::Delete) => d.drop_stop(),
                Some(RouteHit::Cancel) => close = true,
                _ => {}
            }
            // (the hall has a sound of its own)
            let sound = match hit {
                Some(RouteHit::Station(_) | RouteHit::Good(_)) if !done => "AS2D_ERROR",
                Some(RouteHit::Good(_) | RouteHit::Car(_) | RouteHit::Clear) => "AS2D_CLANG",
                None | Some(RouteHit::Nothing | RouteHit::Previous | RouteHit::Next | RouteHit::Priority) => "",
                Some(_) => "AS2D_BUTTONCLICK",
            };
            if let Some(s) = sfx.as_mut().filter(|_| !sound.is_empty()) {
                s.play(sound);
            }
            // with fewer stops the window says it: "A route must have at least 2 stops."
            confirm = (!picking && enter || hit == Some(RouteHit::Ok)) && d.picking.is_none() && d.stops.len() > 1;
            if close {
                buy = None;
            }
        }
        // OK on the routing screen (with the first question the original of 1.1)
        if let Some(d) = buy.clone().filter(|_| confirm) {
            let unsold = if agreed.is_none() && !game.level().train_table { game.undelivered(&d.stops, &d.plan) } else { Vec::new() };
            let cost = d.train.map_or(0, |i| game.transfer_cost(i, &d.stops));
            if !unsold.is_empty() {
                let names: Vec<&str> = unsold.iter().map(|&g| game.world.goods[g].name.as_str()).collect();
                route_ask = Some(RouteAsk::Unsold(names.join(", ")));
            } else if cost > 0 && !matches!(agreed, Some(RouteAsk::Transfer(_))) {
                route_ask = Some(RouteAsk::Transfer(cost));
            } else {
                let set = if let Some(i) = d.train {
                    let same = game.world.engines[d.engine].name == game.trains[i].engine.name;
                    let up = if same { Ok(0) } else { game.upgrade_train(i, d.engine) };
                    up.and_then(|_| game.set_route_for(i, &d.stops, &d.plan, Some(cost))).map(|_| i)
                } else {
                    game.buy_train_plan(d.engine, &d.stops, &d.plan)
                };
                if let Ok(i) = set {
                    game.trains[i].priority = d.priority;
                }
                message = refusal(set);
                buy = None;
            }
        }
        if on_map && (is_key_pressed(KeyCode::P) || is_key_pressed(KeyCode::Pause)) {
            paused = !paused;
        }
        // + and - set the game speed, but the height of the track end while laying track
        // (the original's "Track" keys); with Ctrl they always set the speed
        let track = tool.track_stage();
        if on_map && track.allows_speed(ctrl) {
            let speed_key = |k| {
                is_ctrl_key_pressed(k)
                    || !typing()
                        && !caught()
                        && key_itself(k, macroquad::input::is_key_pressed)
                        && keys::speed_alias(keys::Chord { key: k, held: mods }, train_selected, track)
            };
            if speed_key(KeyCode::Equal) || speed_key(KeyCode::KpAdd) {
                time_scale = (time_scale * 2.0).min(16.0);
            }
            if speed_key(KeyCode::Minus) || speed_key(KeyCode::KpSubtract) {
                time_scale = (time_scale * 0.5).max(0.25);
            }
        }
        // routing a train stops the clock too, painting it does not
        let window =
            buy.as_ref().is_some_and(|d| !d.runs) || era_open.is_some() || game.pending_takeover.is_some() || options_open.is_some();
        // another window in front stops the game and its sounds; not a game run fast,
        // which is ours
        let away = shot.is_none() && time_scale <= 1.0 && pace::away();
        let held = paused || away || game_menu || keys_help || window || game.goals.over;
        // smoke, factories and people keep the pace of the game
        let lived = if held { 0.0 } else { dt * time_scale };
        if !held {
            game.metric = opts.metric;
            sim_clock += lived * STEPS_PER_SECOND;
            wind += dt;
            while sim_clock >= 1.0 {
                game.step();
                sim_clock -= 1.0;
            }
            monkey::run(&mut game);
        }
        // the clouds go on while the game is paused; behind a window that stops it they stand, and
        // then are where they would have come to
        if !away {
            sky += dt;
            if !(game_menu || keys_help || window || game.goals.over) {
                clouds_at = sky;
            }
        }
        // a train sold, by a rival too, moves those after it up the list
        if !game.trains.iter().map(|t| t.id).eq(train_ids.iter().copied()) {
            let now: Vec<usize> = game.trains.iter().map(|t| t.id).collect();
            let moved = |i: usize| train_ids.get(i).and_then(|id| now.iter().position(|n| n == id));
            (sel_train, reports.train) = (sel_train.and_then(moved), reports.train.and_then(moved));
            lock_train &= sel_train.is_some();
            customize = customize.and_then(|c| Some(Customize { train: moved(c.train)?, ..c }));
            buy = buy.and_then(|d| Some(BuyDialog { train: if d.train.is_some() { Some(d.train.and_then(moved)?) } else { None }, ..d }));
            train_ids = now;
        }
        // stations and track taken up renumber the others
        picked = picked.filter(|&(p, at)| game.net.pieces.get(p).is_some_and(|q| q.curve.point_at(0.0) == at));
        let now = (game.net.stations.len(), game.net.pieces.len());
        if now.0 < built.0 {
            selected = None;
        }
        if now.1 < built.1 && matches!(tool, Tool::TrackCut(..) | Tool::Parallel(Some(_))) {
            tool = Tool::Look;
        }
        built = now;
        // Auto Save every minute, not while the game stands; written as it goes on
        if opts.auto_save
            && shot.is_none()
            && !headless::on()
            && !held
            && saving.is_none()
            && get_time() - last_autosave > options::AUTOSAVE_SECONDS
        {
            last_autosave = get_time();
            let path = autosave_path();
            saving = Some((path.clone(), game.save_aside(path)));
        }
        if let Some((path, Ok(done))) = saving.as_ref().map(|s| (s.0.clone(), s.1.try_recv())) {
            match done {
                Ok(()) => game.note(SAVED),
                Err(e) => {
                    drag = None;
                    not_saved(&path, &e).await;
                }
            }
            saving = None;
        }
        // trains are drawn on their way between two steps
        for t in &mut game.trains {
            t.show(sim_clock);
        }
        // a camera locked to a train rides with it
        let locked = if lock_train { sel_train.and_then(|i| game.trains.get(i)) } else { None };
        let riding = locked.is_some();
        if let Some(t) = locked {
            let p = models.as_ref().and_then(|m| m.train_point(t, &game)).unwrap_or_else(|| Vec3::from(t.pose(&game.net, t.shown).0));
            ride.ride(p, &mut cam, &game.world, get_frame_time());
        } else if follow && let Some(t) = game.trains.first() {
            let (p, _) = t.pose(&game.net, t.shown);
            cam.target.x = p[0];
            cam.target.y = p[1];
            cam.goal.0 = cam.target.truncate();
        }
        // Esc: close the menu; with nothing to cancel, open it
        let menu_key = is_key_pressed(keys::MENU);
        if (menu_key || is_key_pressed(KeyCode::Escape)) && options_open.is_none() && !options_closed && !keys_help && !own_esc {
            if game_menu {
                game_menu = false;
            } else if buy.as_ref().is_some_and(|d| d.picking.is_some()) {
                buy = buy.take().filter(|d| !d.swap).map(|d| BuyDialog { picking: None, ..d });
                if let Some(s) = sfx.as_mut() {
                    s.play("AS2D_BUTTONCLICK");
                }
            } else if let Some(d) = buy.as_mut().filter(|d| d.popup) {
                d.shut(&game);
            } else if buy.is_none()
                && (flying.is_some() && menu_key || tool == Tool::Look && selected.is_none() && place.is_none() && picked.is_none())
            {
                game_menu = menu_key;
            } else {
                picked = None;
                tool = Tool::Look;
                message.clear();
                buy = None;
                selected = None;
                place = None;
            }
        }
        if on_map {
            let back = is_ctrl_key_pressed(KeyCode::E);
            if back || is_key_pressed(KeyCode::E) {
                station_heading = wrap(station_heading + if back { PI / 12.0 } else { -PI / 12.0 });
            }
        }

        if let Some(m) = models.as_mut() {
            if buy.as_ref().is_none_or(|d| d.picking.is_none()) {
                m.turned = None;
            }
            m.tidy();
        }

        if let Some(line) = script::ASKED.lock().unwrap().take() {
            self::answer(&line, &mut game, &mut cam);
        }
        let can_fly = on_map
            && !(game_menu || keys_help || window || game.goals.over)
            && game.pending_takeover.is_none()
            && buy.is_none()
            && reports.open.is_none()
            && (shot.is_some() || !pace::left());
        if let Some(flight) = &mut flying {
            if can_fly && !caught() {
                let turn = if is_mouse_button_down(MouseButton::Left) {
                    drag.as_mut().map_or(Vec2::ZERO, |from| mouse - std::mem::replace(from, mouse))
                } else {
                    drag = None;
                    Vec2::ZERO
                };
                let push = SCROLL_KEYS.iter().take(4).filter(|k| camera_down(k.0)).fold(Vec2::ZERO, |v, k| v + vec2(k.1, k.2));
                let turn = turn + vec2((yaw + arrows as f32) * 100.0, tilt * 45.0) * (dt / 0.15);
                flight.fly(push + movement + Vec2::Y * zoom, turn, shift || ctrl, dt, game.world.map_half());
                if camera_keys && is_key_pressed(KeyCode::N) {
                    flight.face_north_in_place();
                }
            } else {
                drag = None;
            }
        }
        let view = flying.unwrap_or(if riding { ride } else { cam });
        smr_game::far::look(view.dist);
        let mut camera = view.camera();
        let matrix = camera.matrix();
        monkey::see(&game, &matrix);
        if let (Some(sfx), Some(music)) = (sfx.as_mut(), music.as_mut()) {
            let mut ears = sound::Ears::new(camera.position, camera.target, gains, away);
            // screens with music of their own: the roundhouse and the end
            let screen = if buy.as_ref().is_some_and(|d| d.picking.is_some()) {
                Some("AS2D_ROUNDHOUSE")
            } else {
                game.goals.over.then(|| game.retirement_music())
            };
            sfx.screen_music(screen, away);
            // these, the reports and the routes leave no sound of the places behind them
            let world = reports.open.is_none() && buy.is_none() && !game.goals.over;
            music.tick(&game, &ears, world, get_frame_time());
            ambience.tick(sfx, &game, &ears, world, get_frame_time());
            ears.held = held;
            // bells, whistles, machines at work: what the animations started
            for (script, at) in models.iter_mut().flat_map(|m| m.fx.heard.drain(..)) {
                train_sounds.call(sfx, &script, at, &ears);
            }
            train_sounds.tick(sfx, &game, matrix, &ears, get_frame_time());
        }
        if !held && let Some(m) = models.as_mut() {
            m.settle(&mut game, lived);
            m.animate(&game, matrix, lived, sel_train.map(|i| (i, [key(keys::BELL), key(KeyCode::H)])));
        }
        let size = vec2(screen_width(), screen_height());
        let (ro, rd) = mouse_ray(&matrix, mouse, size);
        let hit = pointed_ground(&game.world, (ro, rd), size);
        let cursor = hit.map(|h| [h.x, h.y]);
        // your track seen under the mouse: on a bridge or a bank the ground there lies elsewhere
        let seen = game.net.under_ray(ro.to_array(), rd.to_array(), 0);
        if era_open.is_some() {
            let (r, ok) = era_intro_rects();
            hold::drag(ERA, r, mouse);
            if (is_mouse_button_pressed(MouseButton::Left) && ok.contains(mouse))
                || is_key_pressed(KeyCode::Enter)
                || is_key_pressed(KeyCode::Escape)
            {
                era_open = None;
            }
        }
        let clicked = is_mouse_button_pressed(MouseButton::Left) && !ui_click && on_ground;
        // Delete or Backspace: sell the selected train or remove the selected track; a station goes only with its last track. It clicks when something went,
        // or else, with anything selected, gives the error sound
        let laying = tool.track_stage() == keys::TrackStage::Laying;
        let delete = on_ground && (is_key_pressed(KeyCode::Delete) || (is_key_pressed(keys::REMOVE) && !laying));
        let mut sold = None;
        if delete && let Some(i) = sel_train.filter(|&i| i < game.trains.len()) {
            sold = Some(false);
            if game.trains[i].owner == 0 {
                let r = game.sell_train(i);
                sold = Some(r.is_ok());
                message = refusal(r);
                (sel_train, lock_train) = (None, false);
            } else {
                let (at, _) = game.trains[i].pose(&game.net, game.trains[i].dist);
                floats.push((v3(at), "Not yours to delete!".into(), false, get_time()));
            }
        } else if delete && let Some((p, _)) = picked.filter(|p| p.0 < game.net.pieces.len()) {
            sold = Some(sell_track(&mut game, p, &mut floats));
            picked = None;
        } else if delete && (selected.is_some() || place.is_some()) {
            sold = Some(false);
        }
        button |= sold == Some(true);
        failed |= sold == Some(false);
        // the slide-out panel of the selected train, place or track
        let subject = sel_train
            .filter(|&i| i < game.trains.len())
            .map(slide::Subject::Train)
            .or(selected.filter(|&s| s < game.net.stations.len()).map(slide::Subject::Station))
            .or(place.map(slide::Subject::Place))
            .or(picked.filter(|p| p.0 < game.net.pieces.len()).map(|p| slide::Subject::Track(p.0)));
        if subject != slide_of {
            if slide_of.is_some() {
                slide_page = slide::Page::Main;
            }
            slide_of = subject;
        }
        let panel_hit = match subject {
            Some(what) if is_mouse_button_pressed(MouseButton::Left) && on_map && !on_log => slide::hit(&game, what, slide_page, mouse),
            _ => None,
        };
        if let Some(Some(a)) = panel_hit {
            use slide::Act;
            button = true;
            let r = match (a, sel_train) {
                (Act::Priority, Some(i)) => {
                    game.trains[i].priority = slide::priority(game.trains[i].priority).2;
                    Ok(String::new())
                }
                (Act::Route | Act::Engine, Some(i)) => {
                    buy = Some(if a == Act::Route { BuyDialog::for_train(&game, i) } else { BuyDialog::to_swap(&game, i) });
                    Ok(String::new())
                }
                // nothing in Train Table
                (Act::Report, Some(_)) if game.level().train_table => {
                    button = false;
                    Ok(String::new())
                }
                (Act::Report, Some(i)) => {
                    reports.show_train(i);
                    Ok(String::new())
                }
                (Act::Customize, Some(i)) => {
                    // (one at a time)
                    if customize.is_none() {
                        customize = Some(Customize { tool: tool != Tool::Look, ..Customize::new(i, game.trains[i].look()) });
                    }
                    Ok(String::new())
                }
                (Act::Rename, Some(i)) => {
                    // one at a time: open already, its name goes to this train
                    match &mut naming {
                        Some(n) => n.train = game.trains[i].id,
                        None => {
                            naming = Some(naming::Naming::new(game.trains[i].id, game.train_name(i)));
                            cities_top = false;
                        }
                    }
                    Ok(String::new())
                }
                (Act::Lock, Some(_)) => {
                    lock_train = !lock_train;
                    if lock_train {
                        (flying, drag) = (None, None);
                    }
                    Ok(String::new())
                }
                (Act::Scrap, Some(i)) => {
                    let r = game.sell_train(i).map(|_| String::new());
                    (sel_train, lock_train) = (None, false);
                    r
                }
                (Act::Page(p), _) => {
                    slide_page = p;
                    Ok(String::new())
                }
                (Act::Upgrade(s), _) => {
                    // refused it only buzzes, after the click
                    failed |= game.upgrade_station(s).is_err();
                    Ok(String::new())
                }
                (Act::Auction(i), _) => {
                    if game.auction.as_ref().is_some_and(|a| a.patent.is_none() && a.industry == i) {
                        // the one that runs has its window opened
                        (auction_small, auction_away) = (false, None);
                    } else {
                        // without the cash nothing comes of it, not even a word
                        _ = game.start_auction(i);
                    }
                    Ok(String::new())
                }
                (Act::Industry(p), _) => {
                    reports.show_industry(p);
                    Ok(String::new())
                }
                (Act::Build(c, ty), _) => {
                    // refused without a word or a sound
                    _ = game.build_industry(c, ty);
                    Ok(String::new())
                }
                (Act::SellTrack(p), _) => {
                    button = sell_track(&mut game, p, &mut floats);
                    failed |= !button;
                    picked = None;
                    Ok(String::new())
                }
                _ => Ok(String::new()),
            };
            message = r.unwrap_or_else(|e| e.to_string());
        }
        // F1 to F4: the first pages of the report screen
        let pages_asked = [
            (KeyCode::F1, KeyCode::Key1, ui::act::FINANCE, Tab::Finance),
            (KeyCode::F2, KeyCode::Key2, ui::act::MARKET, Tab::Competition),
            (KeyCode::F3, KeyCode::Key3, ui::act::GOALS, Tab::Victory),
            (KeyCode::F4, KeyCode::Key4, ui::act::TRAINS, Tab::Trains),
        ];
        for (f, twin, a, t) in pages_asked {
            if report_key(f, twin) || act(a) {
                reports.toggle(t);
            }
        }
        // end of game: Continue Playing or Quit
        if end_open && !menu && is_mouse_button_pressed(MouseButton::Left) {
            let (cont, quit) = end_buttons();
            let m = vec2(mouse.x, mouse.y);
            if cont.contains(m) && !game.players[0].out {
                game.continue_playing();
            } else if quit.contains(m) {
                return After::Menu;
            }
        }
        // Q: the log of alerts
        if key(KeyCode::Q) || act(6) {
            log.toggle();
        }
        // running auction: K bids +10 000, L +50 000
        if game.auction.is_some() && free_keys && no_buy {
            for (key, step) in [(KeyCode::K, 10_000), (KeyCode::L, 50_000)] {
                if is_key_pressed(key) {
                    failed |= game.raise_bid(step).is_err();
                }
            }
        }
        // the pages and new engines among the messages open by themselves, unless their alerts are off
        waiting.extend((news_seen..game.news.len()).filter(|&k| match game.news_link(k) {
            Some(Link::Page(p) | Link::Mission(p)) => opts.alerts.get(p.kind as usize).is_none_or(|on| *on),
            Some(Link::Engine(_)) => opts.alerts[options::NEW_TRAIN],
            _ => false,
        }));
        news_seen = game.news.len();
        // they wait while a screen, a tool or the painting window is open, but no longer than their
        // message stands in the column
        game.tend_column();
        if reports.open.is_none() && buy.is_none() && customize.is_none() && tool == Tool::Look && !game.goals.over {
            for k in waiting.drain(..).filter(|&k| game.in_column(k)) {
                match game.news_link(k) {
                    Some(Link::Page(p) | Link::Mission(p)) => pages.push(p.clone()),
                    Some(Link::Engine(name)) => announced.extend(game.world.engines.iter().position(|e| e.name == *name)),
                    _ => {}
                }
            }
        }
        // a message in the log or in the column under the bar: a click opens what it is about, or
        // chooses it and takes the view there; the right button sends it out of the column
        let [struck, sent] = [MouseButton::Left, MouseButton::Right]
            .map(|b| is_mouse_button_pressed(b) && on_map && !on_paint && !on_name && !on_cities && !on_paused);
        let log_hit = if !(struck || sent) || on_log && log_keys {
            None
        } else if on_log {
            log.click(&game, mouse, struck)
        } else {
            alert_rows.iter().find(|r| r.0.contains(mouse)).map(|r| r.1).filter(|&k| k < game.news.len())
        };
        if let Some(k) = log_hit.filter(|_| !struck) {
            game.dismiss(k);
        } else if let Some(k) = log_hit {
            //
            let mut go = None;
            match game.news_link(k).cloned() {
                // (from the log the old ones open too, which the original forgets)
                Some(Link::Page(_) | Link::Engine(_)) if game.in_column(k) => waiting.push(k),
                Some(Link::Page(p)) => pages.push(p),
                Some(Link::Engine(name)) => announced.extend(game.world.engines.iter().position(|e| e.name == name)),
                Some(Link::Shares) => reports.show(Some(Tab::Competition)),
                Some(Link::Patent(k)) => {
                    reports.patent = Some(k);
                    reports.show(Some(Tab::Patents));
                }
                Some(Link::Won(p)) if game.producers[p].holder == Some(0) => reports.show_industry(p),
                Some(Link::Train(id)) => {
                    if let Some(i) = game.trains.iter().position(|t| t.id == id) {
                        lock_train &= sel_train == Some(i);
                        (sel_train, selected, place, picked) = (Some(i), None, None, None);
                        go = Some(game.trains[i].pose(&game.net, game.trains[i].shown).0);
                    }
                }
                Some(Link::Place(p) | Link::Won(p)) => {
                    (sel_train, lock_train, picked) = (None, false, None);
                    (selected, place) = panel_of(&game, p);
                    go = Some(game.seen_at(p));
                }
                Some(Link::Mission(_)) | None => {
                    go = game.news_place(k).map(|p| [p[0], p[1], 0.0]);
                    lock_train &= go.is_none();
                }
            }
            if let Some(p) = go {
                (flying, drag) = (None, None);
                cam.goal.0 = vec2(p[0], p[1]);
            }
        }
        // the railroad plates, the exchange and the auction window
        let top_hit = (is_mouse_button_pressed(MouseButton::Left) && free_keys && !on_log && buy.is_none())
            .then(|| top_buttons.iter().find(|b| b.0.contains(mouse)).map(|b| b.1))
            .flatten();
        // the auction's own buttons are silent; its icon is one of the alerts
        button |= log_hit.is_some()
            || matches!(top_hit, Some(TopButton::Plate(_) | TopButton::Buy(_) | TopButton::Sell(_) | TopButton::AuctionSmall(false)));
        match top_hit {
            Some(TopButton::North) => {
                if on_map {
                    if let Some(flight) = &mut flying {
                        flight.face_north_in_place();
                    } else {
                        if riding { &mut ride } else { &mut cam }.north();
                    }
                }
            }
            Some(TopButton::Plate(p)) => shares_open[p] = !shares_open[p],
            // a refused purchase says nothing
            Some(TopButton::Buy(c)) => _ = game.buy_share(c),
            Some(TopButton::Sell(c)) => _ = game.sell_share(c),
            // a refused bid only buzzes
            Some(TopButton::Raise(step)) => failed |= game.raise_bid(step).is_err(),
            Some(TopButton::AuctionSmall(small)) => (auction_small, auction_away) = (small, None),
            Some(TopButton::AuctionGoto) => {
                if let Some(a) = &game.auction {
                    let at = game.seen_at(game.world.cities.len() + a.industry);
                    (flying, drag) = (None, None);
                    lock_train = false;
                    cam.goal.0 = vec2(at[0], at[1]);
                }
            }
            Some(TopButton::Window) | None => {}
        }
        if let Some(s) = sfx.as_ref().filter(|_| button) {
            s.play("AS2D_BUTTONCLICK");
        }
        let clicked = clicked && top_hit.is_none() && panel_hit.is_none() && log_hit.is_none();
        // the original chooses things on the map, and puts down depots and signals, as the left
        // button comes up
        if clicked {
            held_from[0] = Some(mouse);
        }
        let on_window = !on_map
            || on_log
            || on_alert
            || hud.covers(mouse)
            || list.rect(&game).contains(mouse)
            || top_buttons.iter().any(|b| b.0.contains(mouse))
            || subject.is_some_and(|what| slide::hit(&game, what, slide_page, mouse).is_some());
        #[cfg(target_os = "macos")]
        if clicked && !on_window && !riding && tool == Tool::Look && is_mouse_button_down(MouseButton::Left) {
            let k = macroquad::miniquad::window::native_dpi_scale() / macroquad::miniquad::window::dpi_scale();
            map_drag.start(mouse / k);
        }
        // A left drag turns Free Camera only if it began on the ground, outside the UI.
        // The pointer is never grabbed, so windows can take the next press.
        if can_fly && flying.is_some() && !on_window && !ui_click && is_mouse_button_pressed(MouseButton::Left) {
            drag = Some(mouse);
        }
        if on_ground && is_mouse_button_pressed(MouseButton::Right) && !on_window {
            held_from[1] = Some(mouse);
        }
        let up = |from: &mut Option<Vec2>, b| from.take_if(|_| !is_mouse_button_down(b)).filter(|_| !on_window);
        let let_go = up(&mut held_from[0], MouseButton::Left).is_some();
        // pulled away it has turned the view
        let right_click = up(&mut held_from[1], MouseButton::Right).is_some_and(|p| p.distance(mouse) < 5.0);
        // look tool: click a train, a station, a place or rails to inspect it; a train comes
        // before the place it stands at
        let near_train = models.as_mut().filter(|_| on_ground && !hud.covers(mouse)).and_then(|m| m.train_under(&game, ro, rd));
        // each as its producer
        let places = models
            .as_ref()
            .filter(|_| orbit && !on_paint && near_train.is_none() && !hud.covers(mouse) && !list.rect(&game).contains(mouse));
        let works = places.and_then(|m| m.works.under_ray(&game.world, ro, rd)).map(|(i, far)| (game.world.cities.len() + i, far));
        let city = places.and_then(|m| m.city_under(ro, rd));
        // A lifted finger leaves no hover target. Otherwise the last tap
        // opens detail panels as unrelated towns pan underneath it.
        #[cfg(target_os = "ios")]
        let hover = ipad::hover();
        #[cfg(not(target_os = "ios"))]
        let hover = true;
        pointed = works.or(city).filter(|_| hover).map(|p| p.0).map(|p| pointed.filter(|q| q.0 == p).unwrap_or((p, get_time())));
        if right_click && tool != Tool::Look {
            // the right button puts a tool away
            tool = Tool::Look;
            message.clear();
        } else if let Some(i) = near_train.filter(|_| right_click) {
            // it opens the route of a train of yours, nothing of a rival's
            if game.trains[i].owner == 0 {
                buy = Some(BuyDialog::for_train(&game, i));
            }
        } else if right_click {
            (sel_train, lock_train, selected, place, picked) = (None, false, None, None, None);
        } else if let_go && buy.is_none() && tool == Tool::Look && near_train.is_some() {
            // the train the camera is locked to keeps it
            lock_train &= sel_train == near_train;
            (sel_train, selected, place, picked) = (near_train, None, None, None);
        } else if let_go && buy.is_none() && tool == Tool::Look {
            (sel_train, lock_train) = (None, false);
            // the nearest under the mouse, as in 1.1: rails, a station's building,
            // an industry or a house of a city
            let rails = seen.or_else(|| (1..game.players.len()).find_map(|o| game.net.under_ray(ro.to_array(), rd.to_array(), o)));
            let built = models.as_ref().and_then(|m| m.stands.under_ray(ro, rd));
            let far = [rails.map(|r| r.2), built.map(|b| b.1), works.map(|w| w.1), city.map(|c| c.1)].map(|d| d.unwrap_or(f32::INFINITY));
            let first = (0..far.len()).filter(|&k| far[k].is_finite()).min_by(|&a, &b| far[a].total_cmp(&far[b]));
            // a city behind a hill is not hit, the rest is
            let ground = hit.map_or(f32::INFINITY, |h| (h - ro).dot(rd) / rd.length_squared());
            let first = first.filter(|&k| k != 3 || far[3] <= ground);
            picked = rails.filter(|_| first == Some(0)).map(|(p, ..)| (p, game.net.pieces[p].curve.point_at(0.0)));
            selected = built.filter(|_| first == Some(1)).map(|b| b.0);
            place = None;
            let p = match first {
                Some(2) => works,
                Some(3) => city,
                _ => None,
            };
            if let Some((p, _)) = p {
                (selected, place) = panel_of(&game, p);
            }
        }
        if selected.is_some() || sel_train.is_some() || buy.is_some() || tool != Tool::Look {
            (place, picked) = (None, None);
        }
        picked = picked.filter(|_| place.is_none());

        if !matches!(tool, Tool::Track(Some(_)) | Tool::TrackFree(_) | Tool::TrackCut(..) | Tool::Parallel(Some(_))) {
            raised = None;
            lay = Lay::default();
        }
        // set (tool opened), the original (plan), cleared
        let laying = match tool {
            Tool::Track(None) | Tool::Parallel(None) => 1,
            Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..) | Tool::Parallel(_) => 2,
            _ => 0,
        };
        ghost_mode = match (laid, laying) {
            (_, 0) | (2, 1) => false,
            (0, 1) | (_, 2) => true,
            _ => ghost_mode,
        };
        laid = laying;
        // next / previous open end of your track: first the nearest to the cursor,
        // the camera goes there when it is out of sight
        if matches!(tool, Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..)) && lay.hold.is_none() && on_ground {
            let step = is_key_pressed(KeyCode::X) as i32 - is_key_pressed(KeyCode::Z) as i32;
            let ends = game.net.open_ends(0);
            if step != 0 && !ends.is_empty() {
                let now = match tool {
                    Tool::Track(Some(n)) => ends.iter().position(|&e| e == n),
                    _ => None,
                };
                let k = match now {
                    Some(k) => (k as i32 + step).rem_euclid(ends.len() as i32) as usize,
                    None => {
                        let c = cursor.unwrap_or([cam.target.x, cam.target.y]);
                        let d2 = |n: usize| (game.net.nodes[n].pos[0] - c[0]).powi(2) + (game.net.nodes[n].pos[1] - c[1]).powi(2);
                        (0..ends.len()).min_by(|&a, &b| d2(ends[a]).total_cmp(&d2(ends[b]))).unwrap()
                    }
                };
                tool = Tool::Track(Some(ends[k]));
                raised = None;
                let p = v3(game.net.nodes[ends[k]].pos);
                let seen = project(&matrix, p).is_some_and(|q| q.x > 0.0 && q.y > 0.0 && q.x < screen_width() && q.y < screen_height());
                if !seen {
                    cam.goal.0 = p.truncate();
                }
            }
        }
        let mut ghost_station: Option<(Vec3, f32, Option<Serves>)> = None;
        let mut ghost_signal: Option<([f32; 3], f32)> = None;
        // the track tool's picture on the ground
        let mut mark: Option<(decal::Kind, [f32; 3], f32)> = None;
        // why the plan cannot be laid, and where the mouse is
        let mut refused: Option<(String, [f32; 2])> = None;
        // whether the plan starts and ends on track that is there
        let mut joined = [false; 2];
        // tool logic: preview + click
        // the planned pieces, their price at the cursor
        let mut plan: Vec<(smr_game::network::Curve, Vec<smr_game::structures::Span>)> = Vec::new();
        let mut label: Option<(i64, Vec<String>)> = None;
        // a depot at the cursor: what it is and its price, or why not
        let mut depot: Option<Result<(&str, i64), String>> = None;
        #[cfg(target_os = "ios")]
        let (cursor, confirm) = {
            let (pin, confirm) = ipad::placement(tool, hit, clicked && !on_window, on_map);
            let aiming = matches!(
                tool,
                Tool::Station | Tool::Signal | Tool::Parallel(_) | Tool::Track(Some(_)) | Tool::TrackFree(_) | Tool::TrackCut(..)
            );
            (if aiming { pin } else { cursor }, confirm)
        };
        #[cfg(not(target_os = "ios"))]
        let confirm = false;
        let place_now = if cfg!(target_os = "ios") { confirm } else { let_go };
        match (tool, cursor) {
            (Tool::Look, _) | (_, None) => {}
            (Tool::Signal, Some(cursor)) => {
                // always on the nearest point of your track, shown there; before there is any it
                // follows the mouse and a click does nothing, without a sound
                let spot = game.signal_at_cursor(cursor);
                ghost_signal = Some(match spot {
                    Some((p, s)) => {
                        let c = &game.net.pieces[p].curve;
                        (c.point_at(s), c.heading(c.t_at(s)))
                    }
                    None => ([cursor[0], cursor[1], game.world.surface_at(cursor).0], 0.0),
                });
                if let Some((p, s)) = spot.filter(|_| place_now) {
                    _ = game.place_signal(p, s);
                }
            }
            (Tool::Station, Some(cursor)) => {
                // on your track once there is any (always the nearest point of it), free before
                let spot = game.station_spot(cursor);
                let ok = match &spot {
                    Some(s) => game.check_station_spot(s),
                    None => game.net.check_station(&game.world, cursor, station_heading, 0),
                };
                let (at, heading) = spot.map_or((cursor, station_heading), |s| (s.at, s.heading + if s.flip { PI } else { 0.0 }));
                let z = spot
                    .as_ref()
                    .map_or_else(|| game.world.height_at(at), |s| game.station_height(s, matches!(ok, Ok(Serves::Industry(_)))));
                ghost_station = Some((vec3(at[0], at[1], z), heading, ok.as_ref().ok().copied()));
                depot = Some(match &ok {
                    Ok(s) => match game.station_cost(0, game.world.new_station(*s, 0).build_cost) {
                        cost if cost > game.players[0].cash => Err(format!("You don't have {} to build this depot", money(cost))),
                        cost => Ok((if matches!(s, Serves::City(_)) { "Depot" } else { "Annex" }, cost)),
                    },
                    Err(e) => Err(e.to_string()),
                });
                if place_now {
                    let built = match &spot {
                        Some(s) => game.build_station_at(s),
                        None => game.build_station(cursor, station_heading),
                    };
                    failed |= built.is_err();
                }
            }
            (Tool::Parallel(None), Some(cursor)) => {
                let start = smr_game::parallel::pick(&game, cursor);
                // with our own rules (F10): beside a station the whole second platform shows at once and
                // one click buys it
                let platform = start.filter(|st| smr_game::network::shaping() && game.net.is_station_piece(st.piece)).and_then(|st| {
                    let c = &game.net.pieces[st.piece].curve;
                    [(0.0, c.point(1.0)), (c.length, c.point(0.0))].into_iter().find_map(|(s, far)| {
                        let pts = smr_game::parallel::points(&game, smr_game::parallel::Start { s, ..st }, [far[0], far[1]])?;
                        let q = game.parallel_quotes(&pts).ok()?;
                        Some((pts, q))
                    })
                });
                if let Some((pts, q)) = &platform {
                    let total = q.iter().map(|q| q.total).sum();
                    plan = q.iter().flat_map(|q| &q.plan).map(|p| (p.curve.clone(), p.spans.clone())).collect();
                    label = Some((total, quote_lines(q, opts.metric)));
                    let purchase = if cfg!(target_os = "ios") { confirm } else { clicked };
                    if purchase && start.is_some() {
                        match game.build_parallel(pts) {
                            Ok(_) => {
                                tool = Tool::Look;
                            }
                            Err(e) => {
                                message = e.to_string();
                                failed = true;
                            }
                        }
                    }
                }
                mark = Some(match start {
                    Some(st) => {
                        let c = &game.net.pieces[st.piece].curve;
                        (decal::Kind::Double, c.point_at(st.s), c.heading(c.t_at(st.s)))
                    }
                    None => (decal::Kind::None, [cursor[0], cursor[1], game.world.surface_at(cursor).0], PI / 2.0),
                });
                if clicked && platform.is_none() {
                    match start {
                        Some(st) => {
                            tool = Tool::Parallel(Some(st));
                            if !cfg!(target_os = "ios") {
                                lay = Lay { press: Some(mouse.into()), since: get_time(), ..Lay::default() };
                            }
                            message.clear();
                        }
                        None => failed = true,
                    }
                }
            }
            (Tool::Parallel(Some(st)), Some(cursor)) => {
                let purchase = if cfg!(target_os = "ios") {
                    confirm
                } else {
                    let pulled = lay.pulled(mouse.into());
                    clicked || pulled
                };
                match smr_game::parallel::points(&game, st, cursor) {
                    Some(pts) => {
                        match game.parallel_quotes(&pts) {
                            Ok(q) => {
                                plan = q.iter().flat_map(|q| &q.plan).map(|p| (p.curve.clone(), p.spans.clone())).collect();
                                label = Some((q.iter().map(|q| q.total).sum(), quote_lines(&q, opts.metric)));
                            }
                            Err(e) => {
                                (plan, refused) = (game.refused_plan(&e), Some((e.to_string(), cursor)));
                                label = game.too_dear(&e).map(|q| (q.iter().map(|q| q.total).sum(), quote_lines(q, opts.metric)));
                            }
                        }
                        // clicked, or pulled from the start and let go (state 9)
                        if purchase {
                            lay = Lay::default();
                            match game.build_parallel(&pts) {
                                Ok(_) => {
                                    tool = Tool::Look;
                                }
                                Err(_) => failed = true,
                            }
                        }
                    }
                    None => {
                        if purchase {
                            failed = true;
                            lay = Lay::default();
                        }
                    }
                }
            }
            (Tool::Track(None), Some(cursor)) => {
                let at = [cursor[0], cursor[1], game.world.surface_at(cursor).0];
                let under = seen.and_then(|(p, s, _)| game.net.start_at(p, s)).or_else(|| game.net.snap(&game.world, at, 0, None));
                mark = Some(track_mark(&game, under).unwrap_or((decal::Kind::None, at, PI / 2.0)));
                if clicked {
                    // a track end or node, or anywhere along a track piece (split for a junction); away
                    // from your track nothing starts (state 1 of), with our own rules (F10)
                    // it does when you have none
                    let start = match under {
                        Some(Target::Node(n)) => Some(Tool::Track(Some(n))),
                        Some(Target::Piece(p, s)) => Some(Tool::TrackCut(p, s)),
                        _ if !smr_game::network::shaping() || game.net.pieces.iter().any(|p| p.owner == 0) => None,
                        _ => Some(Tool::TrackFree(cursor)),
                    };
                    match start {
                        Some(t) => {
                            tool = t;
                            if !cfg!(target_os = "ios") {
                                lay = Lay { press: Some(mouse.into()), since: get_time(), ..Lay::default() };
                            }
                            message.clear();
                        }
                        None => failed = true,
                    }
                }
            }
            (Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..), Some(cursor)) => {
                // the button as the original reads it:
                // pulled 50 pixels from the start it lays track where it is let go; held half a
                // second on a free end it turns that end; a short click just builds
                let up = !is_mouse_button_down(MouseButton::Left);
                let mut fire = if cfg!(target_os = "ios") { confirm } else { lay.pulled(mouse.into()) };
                let pressed = lay.press.is_some() && !lay.drag;
                // raise or lower the far end, three times faster by the keys with
                // Shift; Enter or Backspace puts it back on the ground
                if on_map && !pressed && lay.hold.is_none() {
                    let steps = [
                        ([KeyCode::Equal, KeyCode::KpAdd], 1.0),
                        ([KeyCode::Minus, KeyCode::KpSubtract], -1.0),
                        (keys::RAISE_FAST, 3.0),
                        (keys::LOWER_FAST, -3.0),
                    ];
                    let mut held = steps.into_iter().filter(|s: &([KeyCode; 2], f32)| s.0.into_iter().any(is_key_down));
                    if let (Some((two, step)), None) = (held.next(), held.next()) {
                        let first = two.into_iter().any(is_key_pressed);
                        if first || get_time() >= raise_again {
                            raise_again = get_time() + if first { 0.4 } else { 0.035 };
                            raised = Some(smr_game::network::raise(&game.world, cursor, raised, step * smr_game::network::RAISE_STEP));
                        }
                    }
                    if keys::LEVEL.into_iter().any(is_key_pressed) {
                        raised = None;
                    }
                }
                let from = match tool {
                    Tool::Track(Some(n)) => Some(n),
                    _ => None,
                };
                let start = match tool {
                    Tool::TrackFree(p) => p,
                    Tool::TrackCut(p, s) => {
                        let p = game.net.pieces[p.min(game.net.pieces.len() - 1)].curve.point_at(s);
                        [p[0], p[1]]
                    }
                    _ => {
                        let p = game.net.nodes[from.unwrap()].pos;
                        [p[0], p[1]]
                    }
                };
                // end on a node, along a piece, or free
                let cut = if let Tool::TrackCut(p, s) = tool { Some((p, s)) } else { None };
                let end_z = smr_game::network::free_end_height(&game.world, cursor, raised);
                let target = match game.net.snap(&game.world, [cursor[0], cursor[1], end_z], 0, from) {
                    Some(t) => t,
                    None => Target::At(cursor, end_z),
                };
                let target = match lay.hold {
                    Some((t, since)) => {
                        fire |= up;
                        match t {
                            Target::At(p, z) if get_time() - since > 0.5 => {
                                lay.disk = Some([p[0], p[1], z]);
                                smr_game::network::disk_heading(p, cursor).map_or(t, |h| Target::Turned(p, z, h))
                            }
                            _ => t,
                        }
                    }
                    None => target,
                };
                mark = lay.disk.is_none().then(|| track_mark(&game, Some(target))).flatten();
                joined = [!matches!(tool, Tool::TrackFree(_)), matches!(target, Target::Node(_) | Target::Piece(..))];
                let quote = match from {
                    Some(n) => game.quote(n, target),
                    None if let Some((p, s)) = cut => game.quote_cut(p, s, target),
                    None => game.quote_free(start, target),
                };
                if !cfg!(target_os = "ios") && clicked && lay.press.is_none() && !lay.drag && lay.hold.is_none() && quote.is_ok() {
                    // onto the middle of a track at once, else when the button comes up
                    match target {
                        Target::Piece(..) => fire = true,
                        _ => lay.hold = Some((target, get_time())),
                    }
                }
                match quote {
                    _ if pressed => {}
                    Ok(q) => {
                        plan = q.plan.iter().map(|p| (p.curve.clone(), p.spans.clone())).collect();
                        label = Some((q.total, quote_lines(std::slice::from_ref(&q), opts.metric)));
                        if fire {
                            let dragged = lay.drag;
                            lay = Lay::default();
                            let built = match from {
                                Some(n) => game.build_track(n, target),
                                None if let Some((p, s)) = cut => game.build_track_cut(p, s, target),
                                None => game.build_track_free(start, target),
                            };
                            match built {
                                Ok(end) => {
                                    tool = match target {
                                        Target::Point(_) | Target::At(..) | Target::Turned(..) if !dragged => Tool::Track(Some(end)),
                                        // joined to a track, or pulled: the tool is done
                                        _ => Tool::Look,
                                    };
                                    raised = None;
                                }
                                Err(_) => failed = true,
                            }
                        }
                    }
                    Err(e) => {
                        (plan, refused) = (game.refused_plan(&e), Some((e.to_string(), cursor)));
                        // too dear as well: the price stands there, not why else
                        label = game.too_dear(&e).map(|q| (q.iter().map(|q| q.total).sum(), quote_lines(q, opts.metric)));
                        if clicked || fire {
                            failed = true;
                            if lay.drag && fire {
                                tool = Tool::Look;
                            }
                            lay = Lay::default();
                        }
                    }
                }
            }
        }

        perf::mark("game");
        // ---------- 3D ----------
        terrain.free_replaced();
        if opts.zoom_out > 1
            && let Err(e) = terrain.extend_far(&game.world, if cfg!(target_os = "ios") { 2 } else { usize::MAX })
        {
            eprintln!("the ground from far out: {e:#}");
        }
        // houses are only built while the clock runs
        if !held {
            game.tend_towns();
        }
        if let Some(r) = game.terrain_dirty.take() {
            let t0 = std::time::Instant::now();
            if let Err(e) = terrain.refresh(&game.world, r) {
                eprintln!("terrain refresh: {e:#}");
            }
            eprintln!("terrain refresh {:?}: {:?}", r, t0.elapsed());
            clutter_stale = Some(get_time());
            if let Some(scene) = &mut scenery {
                scene.scan = None;
            }
            if let Some(f) = &mut fields {
                f.tend(&game.world, &game.net);
            }
        }
        // the ground is cut and filled for the planned track as the cursor moves; a few times a second is enough to follow it
        let plan_key = plan_key(&plan);
        if plan_key != plan_ground.0 && (plan.is_empty() || get_time() - plan_ground.2 > 0.1 || shot.is_some()) {
            let before = plan_ground.1;
            plan_ground = game.with_plan_ground(&plan, |world, now| {
                if let Some(r) = smr_game::earthworks::union(before, now)
                    && let Err(e) = terrain.refresh(world, r)
                {
                    eprintln!("terrain refresh: {e:#}");
                }
                (plan_key, now, get_time())
            });
        }
        if let (Some(at), Some(scene), Some(m)) = (clutter_stale, &mut scenery, &mut models)
            && (at == 0. || get_time() - at > 1.0)
        {
            // Keep the old buffers visible until the replacement is whole.
            let rows = if cfg!(target_os = "ios") && clutter.is_some() { 32 } else { game.world.grid };
            let next = scene.advance(m, &game.world, trees, rows);
            if scene.scan.is_none() {
                clutter = next;
                clutter_built += 1;
                clutter_stale = None;
            }
        }
        if let Some(m) = models.as_mut() {
            m.sync_buildings(&mut game, &plan, ghost_station);
            m.yards.update(&mut m.cache, &m.assets, &game, &mut m.fx, matrix, lived);
            m.works.update(&mut m.cache, &m.assets, &game, &mut m.fx, matrix, lived);
            m.scenery.update(&mut m.cache, &m.assets, &game.world, &mut m.fx, matrix, lived);
            m.sync_track(&game);
            // Space held: no trees, buildings or other clutter in the way
            let bare = free_keys && is_key_down(KeyCode::Space);
            if std::mem::replace(&mut m.bare, bare) != bare {
                shadows.forget();
            }
        }
        let mut meshes = Vec::new();
        let sun = atmosphere.advance(&opts, if held { 0.0 } else { dt });
        if atmosphere.shadow_sun != atmosphere.previous {
            shadows.forget();
            atmosphere.previous = atmosphere.shadow_sun;
        }
        smr_game::light::set_direction(atmosphere.shadow_sun);
        // station buildings and signals
        let mut small: Vec<(String, Mat4)> = Vec::new();
        let mut stand: Vec<(usize, Mat4)> = Vec::new();
        // the track a buffer stop belongs to shares its colour
        let mut stops: Vec<(usize, Vec3, f32)> = Vec::new();
        for piece in &game.net.pieces {
            if models.is_none() {
                let pts: Vec<Vec3> = piece.curve.polyline(64).into_iter().map(|p| v3(p)).collect();
                track_meshes(&pts, &mut meshes);
            }
        }
        for si in 0..game.net.stations.len() {
            // platform and depot building beside the track
            let mid = v3(game.net.station_centre(si));
            let h = game.net.station_heading(si) + if game.net.stations[si].flip { PI } else { 0.0 };
            let side = vec3(-h.sin(), h.cos(), 0.0);
            if let Some(m) = models.as_mut() {
                let at = *m.depot_at.entry(si).or_insert_with(|| v3(game.net.station_building(si))) + side * DEPOT_OFFSET;
                stand.push((si, station_place(at, h, &game.net.stations[si].def)));
                continue;
            }
            meshes.push(oriented_box(mid + side * 48.0, h, STATION_HALF * 1.7, 34.0, 8.0, Color::from_rgba(150, 140, 125, 255)));
            meshes.push(oriented_box(mid + side * 95.0, h, 110.0, 55.0, 38.0, Color::from_rgba(150, 62, 48, 255)));
            meshes.push(oriented_box(mid + side * 95.0 + Vec3::Z * 38.0, h, 118.0, 62.0, 6.0, Color::from_rgba(70, 60, 55, 255)));
        }
        if let Some(m) = models.as_mut() {
            m.stands.update(&mut m.cache, &m.assets, &mut game, &stand, &mut m.fx, matrix, lived);
        }
        perf::mark("sync");
        if let Some(m) = models.as_mut() {
            // the station being placed, as it would stand; where it cannot, a see-through depot
            // (alpha 0.35)
            m.no_station = None;
            if let Some((at, h, serves)) = ghost_station {
                let faint = serves.is_none();
                let serves = serves.unwrap_or(Serves::City(0));
                let name = match serves {
                    Serves::City(c) => game.world.cities[c].name.clone(),
                    Serves::Industry(i) => format!("{} Annex", game.world.industry_types[game.world.industries[i].ty].name),
                };
                let def = game.world.new_station(serves, 0);
                let at = station_place(at, h, &def);
                let nif = m.station_nif(&smr_game::network::Station { def, ..smr_game::network::Station::new(&name, 0, serves) });
                if faint {
                    m.no_station = Some((format!("{nif}|1"), at));
                } else {
                    small.push((format!("{nif}|1"), at));
                }
            }
            // buffer stops where track ends (the block model runs along its +X)
            for (n, node) in game.net.nodes.iter().enumerate() {
                if game.net.is_open(n) && node.pieces.len() == 1 {
                    let at = v3(node.pos);
                    stops.push((node.pieces[0], at, node.out + PI / 2.0));
                }
            }
            if let Some((plain, fork)) = &m.gantries {
                let busy = game.busy_blocks();
                for n in (0..game.net.nodes.len()).filter(|&n| game.net.nodes[n].signal) {
                    let Some((h, lights)) = game.signal_lights(n, &busy) else { continue };
                    let nif = if lights.len() > 2 { fork } else { plain };
                    small.push((format!("{nif}#{lights}"), standing(v3(game.net.nodes[n].pos), h)));
                }
                small.extend(ghost_signal.map(|(p, h)| (format!("{plain}#gg"), standing(v3(p), h))));
            }
            // a plan's own stand where it goes on from track or ends on it
            if let (Some(a), Some(b)) = (plan.first(), plan.last()) {
                let mut stop = |p: [f32; 3], h: f32| stops.push((usize::MAX, v3(p), h + PI / 2.0));
                if joined[0] {
                    stop(a.0.point(0.0), a.0.heading(0.0) + PI);
                }
                if joined[1] {
                    stop(b.0.point(1.0), b.0.heading(1.0));
                }
            }
            m.stops = stops;
            use std::hash::{Hash, Hasher};
            let mut state = std::hash::DefaultHasher::new();
            // buildings that make way for the track being planned do so in the shadows twice a second
            if get_time() - shade_of_plan.0 > 0.5 {
                shade_of_plan = (get_time(), m.buildings.as_ref().map_or(0, |b| b.0), m.works.version + m.yards.version);
            }
            (clutter_built, m.town, shade_of_plan.1, shade_of_plan.2, m.stands.version, m.track_key, m.bare).hash(&mut state);
            // the lights of signals change without changing the shadows
            small.iter().for_each(|s| s.0.split('#').next().hash(&mut state));
            m.place_trains(&game, matrix);
            m.cache.set_eye(None);
            // neither the two shadow pictures nor the two of the water are drawn at once
            let shared = std::cell::RefCell::new(&mut *m);
            shadows.update(
                view.target,
                [view.dist, if view.free { view.dist } else { view.goal.1 }],
                (!opts.no_clouds).then_some(clouds_at),
                state.finish(),
                |view| {
                    terrain.draw_depth(view);
                    shared.borrow().draw_towns(view, None, clutter.as_ref());
                    shared.borrow_mut().draw_standing(view, &small);
                    shared.borrow().shade_of_track(view);
                    shared.borrow().draw_scenery(view);
                },
                (!game.trains.is_empty()).then_some(|view| shared.borrow().shade_of_trains(view)),
            );
            terrain.set_shadows(&shadows);
            shared.borrow_mut().cache.set_shadows(&shadows);
        }
        smr_game::light::set_direction(sun);
        perf::mark("shadows");
        let (water, level) = (terrain.quality() > 0 && terrain.water_in(matrix), game.world.water_level(0, 0));
        let mirrors = opts.reflections && water;
        if let Some(m) = models.as_mut().filter(|_| mirrors) {
            #[cfg(target_os = "macos")]
            terrain.trace_water(opts.ray_water, m.track_key, m.track.iter().filter_map(|(_, piece)| piece.bridges.as_ref()));
            mirror.resolution(opts.mirror_quality);
            let side = mirror.picture.width();
            mirror.over(matrix, level, |view| {
                terrain.reflect(matrix, view, side, || m.draw_mirrored(view, camera.position, &game, &terrain, clutter.as_ref()));
            });
        }
        terrain.set_mirror(mirrors.then_some(&mirror));
        if water {
            bed.under(matrix, level + 50.0, terrain.deep(), |view| {
                terrain.draw_bed(view, camera.position);
                if let Some(m) = &mut models {
                    m.draw_sunk(view, camera.position, &game);
                }
            });
            terrain.set_bed(&bed);
        }
        perf::mark("mirror");
        // A minimap mosaic spans several frames. Give every tile the same light.
        smr_game::light::set_direction(smr_game::light::SUN);
        // the original draws the map anew whenever it is marked as changed
        {
            use std::hash::{Hash, Hasher};
            let mut state = std::hash::DefaultHasher::new();
            models.as_ref().map(|m| (m.town, m.track_key)).hash(&mut state);
            let (state, now) = (state.finish(), get_time());
            if let Some((seen, at, map)) = &mut small_map {
                if map.whole() && *seen != state && now - *at > 1.0 {
                    (*seen, *at) = (state, now);
                    map.renew();
                }
                if !map.whole() {
                    map_picture(true, &game, &mut terrain, models.as_mut(), fields.as_ref(), &shadows, |draw| map.go(draw));
                }
            } else {
                small_map = Some((
                    state,
                    now,
                    map_picture(true, &game, &mut terrain, models.as_mut(), fields.as_ref(), &shadows, |draw| {
                        smr_game::passes::Mosaic::new(512, game.world.map_half(), draw)
                    }),
                ));
            }
        }
        if buy.is_none() {
            route_map = None;
        } else if route_map.is_none() {
            route_map = Some(map_picture(false, &game, &mut terrain, models.as_mut(), fields.as_ref(), &shadows, |draw| {
                smr_game::passes::ground_picture(2048, routeui::shown(&game), draw)
            }));
        }
        smr_game::light::set_direction(sun);
        // so the edge of the map shows, and through the edges of the gravel
        camera.render_target = optics.world_target(&opts);
        set_camera(&camera);
        clear_background(smr_game::scene3d::HAZE);
        perf::mark("maps");
        if let Some(m) = models.as_mut() {
            m.cache.set_eye(Some(camera.position));
            m.faded = ghost_mode;
            m.sync_ghost(&game, &plan);
            // the colours of track: its owner's, brighter where it is chosen, red
            // where it cannot be laid (for want of money too)
            let by_owner = ghost_mode || (free_keys && no_buy && is_key_down(KeyCode::Tab));
            let chosen = |p: usize| picked.is_some_and(|x| x.0 == p) || selected.is_some_and(|s| game.net.station_tracks(s).contains(&p));
            m.tint = (0..game.net.pieces.len())
                .map(|p| {
                    let own = if by_owner { owner_tint(game.net.pieces[p].owner) } else { Vec3::ZERO };
                    own + if chosen(p) { Vec3::splat(0.35) } else { Vec3::ZERO }
                })
                .collect();
            let poor = label.as_ref().is_some_and(|l| l.0 > game.players[0].cash);
            m.ghost_tint = if refused.is_some() || poor { vec3(0.25, 0.0, 0.0) } else { Vec3::ZERO };
            let first = game.world.cities.len();
            m.chosen = [selected, place.and_then(|p| p.checked_sub(first)), sel_train];
            if let Some((_, Some(city))) = &mut m.buildings {
                city.chosen = place.filter(|&p| p < first);
            }
            m.draw_rails(matrix);
            m.draw_trains(matrix);
            m.draw_tunnels(matrix);
            perf::mark("track");
            m.draw_towns(matrix, Some(camera.position), clutter.as_ref());
        }
        perf::mark("towns");
        terrain.set_clouds(if opts.no_clouds { &clear_sky } else { &clouds.picture }, smr_game::clouds::Clouds::drift(clouds_at));
        terrain.draw(matrix, camera.position);
        perf::mark("ground");
        if let Some(m) = models.as_mut() {
            m.draw_standing(matrix, &small);
            m.draw_bridges(matrix);
        }
        perf::mark("standing");
        for (i, t) in game.trains.iter().enumerate() {
            if models.as_ref().is_none_or(|m| m.plain_trains.contains(&i)) {
                train_meshes(t, &game.net, &mut meshes);
            }
        }
        for m in &meshes {
            draw_mesh(m);
        }
        if let Some(f) = &fields {
            f.draw(matrix, (camera.target - camera.position).normalize_or_zero(), wind, Some(&shadows));
        }
        perf::mark("grain");
        if let Some(m) = models.as_mut() {
            m.draw_scenery(matrix);
            m.draw_faint(matrix, camera.position);
            perf::mark("faint");
            if let Some(d) = lay.disk {
                let ahead = plan.last().map_or(0.0, |(c, _)| c.heading(1.0));
                decal::disk(&game.world, &mut uitex, d, ahead);
            } else if let Some((kind, at, ahead)) = mark {
                decal::cursor(&game.world, &mut uitex, kind, at, ahead);
            }
            if let Some((nif, at)) = m.no_station.take() {
                if let Some(model) = m.cache.get(&m.assets, &nif) {
                    m.cache.draw_faint([Drawn { at, solid: 0.35, ..(&*model).into() }]);
                }
            }
            if matches!(tool, Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..)) {
                decal::depots(&game.world, &mut uitex, &mut plan.iter().map(|p| &p.0), &m.city_half);
            }
            // see-through trees and buildings go over the ground and rails behind them
            if std::mem::take(&mut m.faded) && !m.bare {
                m.draw_faded(matrix, camera.position, clutter.as_ref());
            }
            m.fx.stand(&mut m.cache, &m.assets, &smr_game::frustum::Frustum::new(matrix));
            m.cache.draw_over(m.fx.models());
            if let Some(p) = &m.painter {
                p.draw(&m.fx, &camera);
            }
        }
        for r in game.raised.drain(..) {
            if r.owner == 0 || opts.all_floats {
                floats.push((v3(r.at), r.text, r.gain, get_time()));
            }
        }
        // none is left when the engine hall or a new engine's screen opens
        let cleared = buy.as_ref().is_some_and(|d| d.picking.is_some());
        floats.retain(|f| get_time() - f.3 < toolui::RISE && !cleared);
        if !opts.no_clouds {
            clouds.draw(camera.position, clouds_at, dt);
        }
        // ---------- 2D overlay ----------
        set_default_camera();
        smr_game::light::set_direction(smr_game::light::SUN);
        #[cfg(target_os = "macos")]
        let contacts = models.as_ref().filter(|m| !m.bare).and_then(|m| {
            terrain.contact_scene(
                optics.traces_contacts(),
                m.track_key,
                m.buildings.as_ref().map(|b| b.0),
                m.track.iter().filter_map(|(_, piece)| piece.bridges.as_ref()),
                || m.cache.city_geometry(&game),
            )
        });
        optics.draw(
            &opts,
            &camera,
            sun,
            if opts.no_clouds { &clear_sky } else { &clouds.picture },
            clouds_at,
            dt,
            #[cfg(target_os = "macos")]
            contacts,
        );
        atmosphere.draw(&opts, &game, &matrix);
        // what the painting window covers does not see the mouse
        let pointer = mouse;
        let mouse = if on_paint { vec2(-1.0, -1.0) } else { mouse };
        perf::mark("effects");
        // the place under the mouse, and the one chosen: a panel is open for it
        let focus = pointed.map(|p| p.0);
        let chosen = place.or(selected.and_then(|s| game.station_producers(s).first().copied()));
        let camera_at = Vec3::from(camera.position);
        let eye = labels::Eye { matrix: &matrix, at: camera_at, ahead: (camera.target - camera_at).normalize() };
        let mut panels = hud.panels().to_vec();
        panels.push(list.rect(&game));
        #[cfg(target_os = "ios")]
        panels.push(ipad::toolbar_bounds(tool));
        if debug.level == 0 {
            panels.push(debug.meter.bounds());
        }
        panels.extend(
            top_buttons.iter().filter_map(|&(rect, button)| matches!(button, TopButton::Window | TopButton::North).then_some(rect)),
        );
        labels::names(&game, &mut uitex, &eye, focus, chosen, &panels);
        // the places it trades with, after a moment of pointing
        let trade = chosen
            .or(pointed.filter(|p| get_time() - p.1 >= labels::PATIENCE || shot.is_some()).map(|p| p.0))
            .map(|p| game.trade_partners(p))
            .unwrap_or_default();
        if !trade.is_empty() {
            let (o, d) = mouse_ray(&matrix, size * 0.5, size);
            let middle = pick_ground(&game.world, o, d).unwrap_or(view.target);
            let mut panels = hud.panels().to_vec();
            panels.push(list.rect(&game));
            // the panel of what is chosen; the players' plates are not avoided
            if selected.is_some() || place.is_some() || sel_train.is_some() || picked.is_some() {
                panels.push(Rect::new(335.0, screen_height() - 187.0, 450.0, 183.0));
            }
            labels::pointers(&game, &mut uitex, &eye, &trade, &panels, middle);
        }
        for (p, text, gain, since) in &floats {
            if let Some(s) = project(&matrix, *p) {
                toolui::rising(text, s, *gain, get_time() - since);
            }
        }
        // the price of the planned track at its end, or why it cannot be; a depot's at the mouse
        let end = plan.last().map(|(c, _)| (v3(c.point(1.0)), c.heading(1.0)));
        let price = match (&label, &refused) {
            (Some((total, lines)), _) => {
                let short = *total > game.players[0].cash;
                end.map(|(p, h)| (toolui::Price::Track { total: *total, short, lines: lines.clone() }, p, h))
            }
            (None, Some((why, at))) => {
                let (p, h) = end.unwrap_or((vec3(at[0], at[1], game.world.height_at(*at)), 0.0));
                Some((toolui::Price::No(why.clone()), p, h))
            }
            _ => None,
        };
        if let Some((price, p, h)) = price
            && let Some(s) = project(&matrix, p)
        {
            toolui::track_price(&price, s, h);
        }
        if let Some(d) = &depot {
            toolui::depot_price(d, mouse);
        }

        // HUD
        let tool_name = match tool {
            Tool::Look => "look",
            Tool::Station => "station",
            Tool::Track(None) => "track",
            Tool::TrackFree(_) => "track from the ground",
            Tool::Track(Some(_)) | Tool::TrackCut(..) => "track on",
            Tool::Signal => "signal",
            Tool::Parallel(None) => "double track",
            Tool::Parallel(Some(_)) => "double track on",
        };
        let step = if lay.disk.is_some() {
            toolui::Step::Disk
        } else if lay.drag {
            toolui::Step::Drag
        } else {
            toolui::Step::Click
        };
        if !cfg!(target_os = "ios") {
            toolui::hint(tool, step);
        }
        let gone = format!("Your railroad was taken over. Game over ({} loads the quick save).", keys::by_system("Cmd+Shift+L", "F12"));
        // our own messages go after ten seconds
        if message != message_seen.0 {
            message_seen = (message.clone(), get_time());
        }
        let line = if game.players[0].out {
            gone
        } else if get_time() - message_seen.1 < 10.0 {
            message.clone()
        } else {
            String::new()
        };
        // the original's column of alerts in the top left, under the bar: oldest first
        game.tend_column();
        alert_rows.clear();
        let mut alert_y = 47.0;
        let own = (!line.is_empty()).then_some((line.as_str(), None));
        for (line, k) in own.into_iter().chain(game.column.iter().map(|a| (game.news[a.message].as_str(), Some(a.message)))) {
            let icon = k.map(|_| alert_icon(line));
            let row = toolui::alert(&game, &mut uitex, icon, line, alert_y, mouse);
            if let Some(k) = k {
                alert_rows.push((row, k));
            }
            alert_y += row.h;
        }
        top_buttons.clear();
        //
        let plates_left = if !game.level().train_table {
            tradeui::draw_plates(&game, &mut uitex, &shares_open, mouse, &mut top_buttons)
        } else {
            screen_width()
        };
        if reports.open.is_none() && buy.is_none() {
            tradeui::compass(plates_left, view.yaw, mouse, &mut top_buttons);
        }
        let painting = buy.is_none() && customize.as_ref().is_some_and(|c| c.report == reports.open.is_some());
        let covered = reports.open.is_some() && buy.is_none();
        if covered {
            tips::none();
            top_buttons.clear();
            reports.draw(&game, &mut uitex, &opts, mouse);
        }
        // a new auction opens its window, unless its alerts are off
        let sold = game.auction.as_ref().map(|a| (a.industry, a.patent));
        if sold != auction_seen {
            auction_face = (0, 0.0);
            (auction_seen, auction_small) = (sold, !opts.alerts[options::AUCTIONS] || args.iter().any(|a| a == "--auction-small"));
            auction_away = None;
        }
        // it goes when a screen opens over the map and comes back at the auction's first tick after
        // that, unless its alerts are off
        let screen = reports.open.is_some() || buy.is_some() || feature.is_some();
        let left = game.auction.as_ref().map_or(0, |a| a.ticks);
        if screen && (!auction_small || auction_away.is_some()) {
            (auction_small, auction_away) = (true, Some(left));
        } else if !screen && opts.alerts[options::AUCTIONS] && auction_away.is_some_and(|t| t != left) {
            (auction_small, auction_away) = (false, None);
        }
        if screen {
            // neither the window nor its icon
        } else if auction_small {
            tradeui::draw_auction_icon(&game, &mut uitex, mouse, alert_y, &mut top_buttons);
        } else {
            tradeui::draw_auction(&game, &mut uitex, mouse, &mut auction_face, &mut top_buttons);
        }
        // (a click may have changed what is selected)
        let slide_now = sel_train
            .filter(|&i| i < game.trains.len())
            .map(slide::Subject::Train)
            .or(selected.filter(|&s| s < game.net.stations.len()).map(slide::Subject::Station))
            .or(place.map(slide::Subject::Place))
            .or(picked.filter(|p| p.0 < game.net.pieces.len()).map(|p| slide::Subject::Track(p.0)));
        {
            let mut on = Vec::new();
            match tool {
                Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..) => on.push(ui::act::TRACK),
                Tool::Station => on.push(ui::act::STATION),
                Tool::Signal => on.push(ui::act::SIGNAL),
                Tool::Parallel(_) => on.push(ui::act::PARALLEL),
                Tool::Look => {}
            }
            for (flag, a) in [(buy.is_some(), ui::act::BUY), (log.open, ui::act::LOG), (paused, ui::act::PAUSE)] {
                if flag {
                    on.push(a);
                }
            }
            let speed = if time_scale < 1.0 {
                0
            } else if time_scale > 1.0 {
                2
            } else {
                1
            };
            let signal = uitex.get("action_addsignal.dds");
            let (cash_txt, date_txt) = if game.level().train_table {
                (String::new(), "Train Table".to_string())
            } else {
                (money(game.players[0].cash), long_date(&game.calendar))
            };
            if !covered {
                slide::back(&mut uitex, slide_now.is_some());
                list.draw(&game, &mut uitex, &opts, sel_train, mouse);
                hud.draw(mouse, &on, &cash_txt, &date_txt, speed, signal.as_ref());
            }
            if let Some(found) = debug.watch(&game, &message) {
                message = found;
            }
            let screen = debug::Screen { camera: view.line(), tool: tool_name, speed: time_scale, paused };
            debug.draw(&game, &matrix, mouse, &screen);
            if time_scale > 2.0 && !covered {
                // the original has no icon above fast
                ui::text_shadow(&format!("{time_scale:.0}x"), screen_width() - 118.0, 54.0, 18.0, YELLOW);
            }
            if !covered {
                let marked = list.marked(&game, mouse).map(|g| (g, uitex.get("NeedGoodsHere.tga")));
                ui::draw_minimap(
                    small_map.as_ref().map(|m| &m.2.picture.texture),
                    &game,
                    options_open.is_none().then(|| view.mark()),
                    &trade,
                    marked,
                    &mut uitex,
                );
            }
        }
        if log.open && buy.is_none() && !covered {
            log.draw(&game, &mut uitex, if on_name || on_cities { vec2(-1.0, -1.0) } else { mouse });
        }
        if let Some(d) = &buy {
            tips::none();
            let ground = route_map.as_ref().map(|t| &t.texture);
            let hand = if route_ask.is_some() { vec2(-1.0, -1.0) } else { mouse };
            routeui::draw(&game, d, hand, &mut uitex, &opts, ground, models.as_mut());
            if let Some(ask) = &route_ask {
                draw_route_ask(ask, mouse);
            }
        } else if let Some(what) = slide_now.filter(|_| !covered) {
            slide::draw(&game, what, slide_page, lock_train, &mut uitex, &opts, mouse);
        }
        if on_name || on_cities {
            tips::none();
        }
        for cities in [!cities_first, cities_first] {
            if buy.is_some() || covered {
                break;
            }
            let hand = |on: bool| if on { mouse } else { vec2(-1.0, -1.0) };
            if cities {
                if let Some(c) = city_list.as_mut() {
                    c.draw(&mut uitex, hand(!on_name));
                }
            } else if let Some(n) = &mut naming {
                n.draw(&mut uitex, hand(!on_cities));
            }
        }
        let mouse = pointer;
        // nothing under the windows below can be reached
        if on_paint
            || game.pending_takeover.is_some()
            || game.goals.over
            || era_open.is_some()
            || feature.is_some()
            || options_open.is_some()
            || game_menu
            || keys_help
        {
            tips::none();
        }
        if let Some(c) = customize.as_ref().filter(|c| painting && c.train < game.trains.len()) {
            draw_customize(&game, c, mouse, &mut uitex, models.as_mut());
        }
        if let Some(c) = game.pending_takeover {
            // IF_BUYOUT_SCRAP / IF_BUYOUT_MERGER (text from the original)
            draw_buyout(&game, c, mouse);
        }
        if game.goals.over {
            draw_end_screen(&game, &mut uitex, mouse);
        }
        if let Some(k) = era_open {
            draw_era_intro(&game.world.eras[k], mouse);
        }
        if (paused || away) && !game_menu && !game.goals.over && buy.is_none() {
            toolui::paused();
        }
        if let Some(e) = feature.filter(|&e| e < game.world.engines.len()) {
            draw_feature(&game, e, 2.0, models.as_mut(), &mut uitex, &opts);
        }
        if options_open.is_some() {
            options::draw(&opts, &mut uitex, mouse);
        } else if game_menu {
            draw_game_menu(game.level().train_table, mouse);
        } else if keys_help {
            draw_keys();
        }
        for r in alert_rows.iter().map(|r| r.0).chain(top_buttons.iter().map(|b| b.0)) {
            monkey::spot(r);
        }
        if leave.is_some() && monkey::stays() {
            leave = None;
        }
        TYPING.store(false, std::sync::atomic::Ordering::Relaxed);
        // windows over the stopped game, with this frame behind them
        let others =
            !pages.is_empty() || !announced.is_empty() || ask_quick || ask_engine || ask_rules || ask_save || ask_load || leave.is_some();
        // the window is being closed (over another window `quit.rs` asks)
        let closing = !others && !monkey::on() && quit::take();
        if others || closing {
            train_sounds.hold();
            // A button held through a window does not turn the view or lay track.
            drag = None;
            lay = Lay::default();
        }
        // a page sounds as it opens, even with its alert off; that of a new engine
        // has no sound
        for c in std::mem::take(&mut game.cues) {
            if let Some(s) = &sfx {
                s.play(c);
            }
        }
        // the game stands until the new engine has been looked at: a click, Space, Enter or Esc
        for e in std::mem::take(&mut announced) {
            floats.clear();
            if !auction_small {
                (auction_small, auction_away) = (true, Some(left));
            }
            let t0 = get_time();
            if let (Some(s), Some(m)) = (sfx.as_mut(), music.as_mut()) {
                m.hold();
                s.screen_music(Some("AS2D_TURNTABLE"), false);
            }
            let back = Behind::new();
            next_frame().await;
            while !(is_mouse_button_pressed(MouseButton::Left)
                || [KeyCode::Space, KeyCode::Enter, KeyCode::KpEnter, KeyCode::Escape].into_iter().any(is_key_pressed))
            {
                draw_feature(&game, e, (get_time() - t0) as f32, models.as_mut(), &mut uitex, &opts);
                next_frame().await;
            }
            back.draw();
        }
        // the newspapers lie under it, the last one printed on top
        if shot.is_some() {
            if args.iter().any(|a| a == "--news")
                && let Some(p) = pages.last()
            {
                newspaper.draw(p, &mut uitex);
            }
        } else {
            while let Some(p) = pages.pop() {
                newspaper.show(&p, &mut uitex).await;
            }
        }
        if ask_quick {
            if ask_yes("Confirm QuickLoad", &format!("Are you sure you want to Quick Load? {LOSE}")).await
                && can_load(&quick_save_path()).await
            {
                load_next = Some(quick_save_path());
            }
        }
        if std::mem::take(&mut ask_engine)
            && let Some(d) = &mut buy
        {
            d.weigh(&game);
            let sale = game.engines_for_sale();
            let sources = smr_game::world::brought_engines(&install);
            let fits = d.fits.as_ref().filter(|f| !f.is_empty()).map(|f| f.iter().map(|x| x.1).collect());
            let list =
                enginesui::List::new(&game.world.engines, &sale, |e| (game.train_price(e), game.upkeep_of(0, e)), &sources, opts.metric);
            let mut list = list.planned(fits, |e| routeui::can_pull(&game, d, e), Some(game.players[0].cash), d.train.map(|_| d.engine));
            list.chosen = d.picking;
            let about = d.about(&game);
            if let Some((e, all)) = enginesui::choose(&mut uitex, &mut list, &mut opts.engines, &about).await {
                (d.picking, d.found) = (Some(e), if all.len() == sale.len() { Vec::new() } else { all });
            }
            opts.save();
        }
        if ask_rules {
            let start = game.rules.clone();
            let levels = game.world.difficulties.clone();
            let choice = rulesui::choose(&mut uitex, install, opts.metric, &levels, (game.difficulty, &start), Some(&mut game)).await;
            if let Some((level, rules)) = choice {
                game.change_rules(level, rules);
                if game.rules != start {
                    message = format!("Rules: {}", rulesui::name_of(&game.rules));
                }
            }
        }
        if ask_save {
            save_next = saves::choose(true, &mut uitex, None).await;
        }
        if ask_load
            && let Some(path) = saves::choose(false, &mut uitex, None).await
            && can_load(&path).await
        {
            load_next = Some(path);
        }
        match leave {
            Some(5) => {
                if ask_yes("Are you sure?", "Are you sure you want to retire?").await {
                    game.retire();
                    game_menu = false;
                }
            }
            Some(6) => {
                if ask_yes("Are you sure?", &format!("Are you sure you want to return to the main menu?\n{LOSE}")).await {
                    return After::Menu;
                }
            }
            Some(_) => {
                if quit::ask().await {
                    return After::Quit;
                }
            }
            None => {}
        }
        if closing && quit::ask().await {
            return After::Quit;
        }
        popmenu::show(&mut uitex);
        tips::show(mouse, &mut uitex);
        // `--bug-report <comment>`: a scripted run writes one too (check)
        let scripted_report = (frame == shot_frame && shot.is_some())
            .then(|| args.iter().position(|a| a == "--bug-report").and_then(|i| args.get(i + 1)))
            .flatten();
        let asked = std::mem::take(&mut debug.ask);
        let found = std::mem::take(&mut debug.report);
        if asked || found || scripted_report.is_some() {
            let screen = debug::Screen { camera: view.line(), tool: tool_name, speed: time_scale, paused };
            let picture = screen_picture();
            let words = if let Some(words) = scripted_report {
                Some((words.clone(), vec![mouse]))
            } else if asked {
                drag = None;
                debug::ask_comment().await
            } else {
                Some(("(written by itself: the health check found a problem)".to_string(), Vec::new()))
            };
            message = match words
                .map(|(comment, marks)| debug.write_report(&health::reports_dir(), &game, &screen, &matrix, picture, &comment, &marks))
            {
                Some(Ok(folder)) => format!("Bug report saved\n{}\nTo tell us: {}", folder.display(), health::ISSUES),
                Some(Err(e)) => format!("Report failed: {e}"),
                None => "Report cancelled".into(),
            };
            eprintln!("{}", message.replace('\n', ": "));
        }
        if std::mem::take(&mut snapshot) {
            let dir = save_dir().join("ScreenShots");
            let n = (0..).find(|n| !dir.join(format!("ScreenShot{n:04}.png")).exists()).unwrap_or(0);
            let _ = std::fs::create_dir_all(&dir);
            let file = dir.join(format!("ScreenShot{n:04}.png"));
            screen_picture().export_png(&file.to_string_lossy());
            eprintln!("screenshot: {}", file.display());
        }
        for (_, path) in more_shots.iter().filter(|s| s.0 == frame) {
            screen_picture().export_png(&path.to_string_lossy());
        }
        if let Some(path) = headless::cli().shot_path(frame) {
            screen_picture().export_png(&path.to_string_lossy());
        }
        if let Some(path) = &shot
            && frame == shot_frame
        {
            screen_picture().export_png(path);
        }
        if headless::cli().stop_frame(args, shot.is_some()) == Some(frame) {
            if shot.is_some() || headless::cli().shots.is_some() {
                println!("{}", debug.frame_summary());
                if let Some(t) = perf::table() {
                    println!("{t}");
                }
            }
            headless::finish();
            return After::Quit;
        }
        #[cfg(target_os = "ios")]
        if on_map && buy.is_none() && !game_menu && !others && !choosing && naming.is_none() && !painting && reports.open.is_none() {
            ipad::bar(tool, &matrix, paused);
            if debug.level == 0 {
                ipad::meter_button(debug.meter.bounds());
            }
        }
        #[cfg(target_os = "ios")]
        if let Some(d) = buy
            .as_ref()
            .filter(|d| d.picking.is_none() && !d.popup && d.train.is_none() && d.stops.len() >= 2 && route_ask.is_none() && !others)
        {
            ipad::route_buttons(d.stops.len());
        }
        #[cfg(target_os = "ios")]
        ipad::announce(
            if buy.is_some() {
                "routing"
            } else if on_map {
                tool_name
            } else {
                "menu"
            },
            &game,
            paused,
            #[cfg(target_abi = "sim")]
            &cam,
        );
        perf::mark("overlay");
        next_frame().await;
        perf::mark("next");
    }
}

/// Original game models used by the view; missing pieces fall back to boxes.
/// An engine's model with its animation and tender.
struct EngineModel {
    /// Paint schemes to choose from in Customize Train.
    skins: u8,
    couplings: smr_game::model::Couplings,
    /// Posed from its KF layers (wheels + engine), if they load.
    anim: Option<smr_game::render_model::Animated>,
    /// `RunLength` on the map.
    turn: f32,
    /// Where its engineer stands, if it has one.
    cab: Option<usize>,
    /// The last frame that asked for it.
    used: u64,
}

/// The wheels' and the engine's animations of a running train (`gait::EVENTS`).
const WHEELS: usize = 2;
const RUNNING: usize = 6;

impl EngineModel {
    /// Seconds of the wheels' layer over a way of `dist`: one round of it per `RunLength`.
    fn rolled(&self, dist: f32) -> f32 {
        let cycle = self.anim.as_ref().and_then(|a| a.body.acts[WHEELS].as_ref()).map_or(1.0, |s| s.stop - s.start);
        dist / self.turn * cycle
    }
}

/// A tender or wagon with its train's logo, animated by `wagons::EVENTS`.
struct Rolling {
    body: Rc<Body>,
    gpu: Rc<GpuModel>,
    couplings: smr_game::model::Couplings,
    turn: f32,
}

/// The tender and the wagons of a train, with what they were looked up by: the logo, the name of the
/// tender, the goods and the style of each wagon.
struct Pulled {
    logo: u8,
    tender: (Option<String>, Option<Rc<Rolling>>),
    cars: Vec<PulledCar>,
}

struct PulledCar {
    good: usize,
    style: String,
    steel: Option<steel::Size>,
    model: Option<Rc<Rolling>>,
}

type VehicleFiles = (String, String, f32, Option<steel::Size>);

/// The tender and the wagons.
type Towed = (Option<Rc<Rolling>>, Vec<Option<Rc<Rolling>>>);

/// What a train is seen doing.
#[derive(Default)]
struct Show {
    /// Which one it is (`Train::id`).
    id: usize,
    gait: Gait,
    /// How far it had come then.
    way: f32,
    /// What is to come up of its engine's animations, and which moment each is seen at.
    coming: Coming,
    acts: Vec<Act>,
    tender: Wagon,
    /// Its cars, each with its good.
    wagons: Vec<(usize, Wagon)>,
    engineer: Engineer,
}

/// A vehicle at `pos` with its heading and how it leans with the track; models face +y.
fn engine_place(pos: Vec3, (heading, lean): (f32, f32), scale: f32) -> Mat4 {
    Mat4::from_translation(pos)
        * Mat4::from_rotation_z(heading - PI / 2.0)
        * Mat4::from_rotation_x(lean)
        * Mat4::from_scale(Vec3::splat(scale))
}

/// A model with its origin at `pos`, its +y along `heading`.
fn standing(pos: Vec3, heading: f32) -> Mat4 {
    Mat4::from_translation(pos) * Mat4::from_rotation_z(heading - PI / 2.0)
}

/// The building of a station of that kind.
fn station_place(pos: Vec3, heading: f32, kind: &smr_game::depots::Depot) -> Mat4 {
    standing(pos, heading) * Mat4::from_scale(Vec3::splat(kind.scale.abs()))
}

/// An engine, its engineer, a tender or wagon as it is drawn this frame.
struct Vehicle {
    model: Rc<GpuModel>,
    pose: Pose,
    at: Mat4,
    hilight: Vec3,
    paint: Vec3,
    solid: f32,
}

struct Models {
    /// Smoke, steam and dust, and what each train is seen doing.
    fx: Effects,
    painter: Option<Painter>,
    shows: Vec<Show>,
    /// Dust on its way along new track: whose it is, the track and how far it is.
    dust: Vec<(Rc<()>, smr_game::network::Curve, f32)>,
    engineers: Vec<Rc<Body>>,
    /// The posts of signals with two lights and with three.
    gantries: Option<(String, String)>,
    assets: Assets,
    cache: ModelCache,
    /// Engine models by engine name, loaded on first use (None = failed).
    engines: std::collections::HashMap<String, Option<EngineModel>>,
    /// Counts frames.
    frame: u64,
    /// Tenders and wagons by .kfm, the file of their couplings and logo.
    vehicles: std::collections::HashMap<String, Option<Rc<Rolling>>>,
    /// What each train pulls, by its id, as long as it stays the same.
    pulled: std::collections::HashMap<usize, Pulled>,
    /// How many models of new trains may still be read in this frame.
    fresh: usize,
    /// Picture of the Customize Train view.
    view: Option<RenderTarget>,
    /// The new-engine screen, as large as the window.
    stage: Option<RenderTarget>,
    /// Where the picker's camera looks in the roundhouse, in degrees.
    turned: Option<f32>,
    /// RRT_TrainCars.xml: tender name, .kfm and `RunLength`.
    tenders: Vec<smr_game::world::Tender>,
    /// Car `szModel` (.kfm, without its variant) and `RunLength` per good index of `World::goods`.
    cars: Vec<smr_game::world::CarType>,
    depot: String,
    /// RRT_Depots.xml: depot or annex name -> .kfm, and resolved NIFs.
    depots: smr_game::depots::Depots,
    depot_nifs: std::collections::HashMap<String, String>,
    /// The models of every piece of track, with the key of what they were made from: only new
    /// pieces are bent again (all of a big network take seconds).
    track: Vec<(u64, PieceModels)>,
    /// What the track was when they were last looked through.
    track_key: u64,
    /// The engines, tenders and wagons in view this frame.
    vehicles_now: Vec<Vehicle>,
    /// Trains whose models are missing.
    plain_trains: Vec<usize>,
    /// The station, industry and train chosen: they are lit up.
    chosen: [Option<usize>; 3],
    depot_at: std::collections::HashMap<usize, Vec3>,
    /// The track being planned, drawn like built track: (rails, bridges and tunnels).
    ghost: Vec<PieceModels>,
    ghost_key: u64,
    bare: bool,
    /// City buildings, and the state of the cities they show (`Towns::version`).
    buildings: Option<(u32, Option<smr_game::render_model::Instanced>)>,
    /// Each city's houses, for the mouse, and the models of all.
    houses: Vec<Vec<(Rc<Solid>, Mat4)>>,
    house_solids: std::collections::HashMap<String, Option<Rc<Solid>>>,
    /// What stands where, besides what makes way for the track being planned.
    town: u64,
    /// The last plan the cities were told of, and when.
    planned: (u64, f64),
    /// Half the size of each city.
    city_half: Vec<f32>,
    /// City buildings and trees are see-through while track is being laid.
    faded: bool,
    /// Light added to each piece of track, and to the planned one.
    tint: Vec<Vec3>,
    ghost_tint: Vec3,
    /// Buffer stops: their piece of track (none of a plan's), place and heading.
    stops: Vec<(usize, Vec3, f32)>,
    /// The depot shown where none can stand.
    no_station: Option<(String, Mat4)>,
    /// Stockpiles, herds and derricks around the rural ones.
    yards: smr_game::yards::Yards,
    /// Station buildings.
    stands: smr_game::stands::Stands,
    /// The industries themselves.
    works: smr_game::works::Works,
    /// Rocks, rapids, animals and the like.
    scenery: smr_game::decor::Scenery,
}

/// What lights a model.
#[derive(Clone, Copy)]
enum Light {
    /// The sun and sky of the map.
    World,
    /// The lamps of the Customize Train view.
    Studio,
    /// The roundhouse.
    Room,
}

impl Models {
    fn new(install: &std::path::Path, world: &World) -> Option<Self> {
        let assets = Assets::open(install).map_err(|e| eprintln!("assets: {e:#}")).ok()?;
        let cache = ModelCache::new(install, &world.cube_light).map_err(|e| eprintln!("model shader: {e:#}")).ok()?;
        let plain = |good| smr_game::world::CarType {
            name: String::new(),
            good,
            kfm: "Passenger_Car.kfm".into(),
            dummies: "Passenger_Car_dummies.nif".into(),
            run_length: 30.0,
        };
        let car = |g: usize| world.car_types.iter().find(|c| c.good == g).cloned().unwrap_or_else(|| plain(g));
        let cars = (0..world.goods.len()).map(car).collect();
        let engineers = smr_game::world::engineer_models(install);
        let engineers = engineers.iter().filter_map(|k| Body::load(&assets, k, &wagons::ENGINEER).map(Rc::new)).collect();
        let gantries = assets.kfm_nif("Gantry1T2L.kfm").zip(assets.kfm_nif("Gantry1T3L.kfm"));
        let fx: Vec<u8> = smr_game::lists::layers(install, "Assets/XML/RRT_Effects.xml")
            .into_iter()
            .filter_map(|p| std::fs::read(p).ok())
            .flatten()
            .collect();
        let mut fx = Effects::load(&assets, &String::from_utf8_lossy(&fx));
        world.decor.kinds.iter().for_each(|k| fx.know(&assets, &k.model));
        let painter = Painter::new(&assets, &fx).map_err(|e| eprintln!("effects shader: {e:#}")).ok();
        Some(Self {
            fx,
            painter,
            shows: Vec::new(),
            dust: Vec::new(),
            engineers,
            gantries,
            buildings: None,
            houses: Vec::new(),
            house_solids: Default::default(),
            town: 0,
            faded: false,
            planned: Default::default(),
            city_half: Vec::new(),
            tint: Vec::new(),
            ghost_tint: Vec3::ZERO,
            stops: Vec::new(),
            no_station: None,
            yards: Default::default(),
            works: Default::default(),
            scenery: Default::default(),
            engines: Default::default(),
            frame: 0,
            vehicles: Default::default(),
            pulled: Default::default(),
            fresh: usize::MAX,
            view: None,
            stage: None,
            turned: None,
            tenders: smr_game::world::tender_models(install),
            cars,
            depot: "DepotUS.nif".into(),
            stands: smr_game::stands::Stands::new(world.depots.clone()),
            depots: world.depots.clone(),
            depot_nifs: Default::default(),
            track: Vec::new(),
            ghost: Default::default(),
            ghost_key: 0,
            track_key: u64::MAX,
            vehicles_now: Vec::new(),
            plain_trains: Vec::new(),
            chosen: [None; 3],
            depot_at: Default::default(),
            bare: false,
            assets,
            cache,
        })
    }

    /// A tender or wagon (its bounding box where its hookups are missing), with its `RunLength`.
    fn vehicle(&mut self, files: &VehicleFiles, logo: u8) -> Option<Rc<Rolling>> {
        let (kfm, dummies, turn, steel) = files;
        let key = vehicle_key(files, logo);
        if !self.vehicles.contains_key(&key) {
            let mut hooks = smr_game::model::Couplings::load(&self.assets, dummies, kfm);
            let by = steel.zip(hooks.as_mut()).map_or([0.0; 2], |(size, c)| size.fit(c));
            let v = self.cache.wagon(&self.assets, kfm, *steel, by).map(|body| {
                let gpu = self.cache.posed(&self.assets, &body.nif, &body.model, Some(logo));
                let (min, max) = (gpu.min.y, gpu.max.y);
                let couplings = hooks.unwrap_or(smr_game::model::Couplings { front: max, back: min, pivots: [max * 0.6, min * 0.6] });
                Rc::new(Rolling { body, gpu, couplings, turn: turn.max(1.0) })
            });
            self.vehicles.insert(key.clone(), v);
        }
        self.vehicles[&key].clone()
    }

    /// Load each existing consist once before the first animated frame.
    #[cfg(target_os = "ios")]
    async fn prepare_trains(&mut self, game: &Game, loading: &loading::Loading, tex: &mut ui::UiTex) {
        self.cache.get(&self.assets, "trackendblock.nif");
        for trains in game.trains.chunks(8) {
            for train in trains {
                self.whole(train);
            }
            loading.step(tex, 8).await;
        }
    }

    /// May another model of this train be read now? Of a new one it is one in a frame, so that it
    /// does not hold the game up; those that were there when the game began, and what changes on a
    /// train that has been seen, are read at once.
    fn reads(&mut self, t: &Train) -> bool {
        if self.pulled.contains_key(&t.id) {
            return true;
        }
        let may = self.fresh > 0;
        self.fresh = self.fresh.saturating_sub(1);
        may
    }

    /// The tender of a train, and each of its cars; None as long as not all its models are here.
    fn whole(&mut self, t: &Train) -> Option<Towed> {
        if !self.engines.contains_key(&engine_key(&t.engine.name, t.look())) && !self.reads(t) {
            return None;
        }
        // (read now, or marked as in use: `tidy`)
        let _ = self.engine(&t.engine, t.look());
        let logo = t.look().logo;
        let style = |c: &smr_game::economy::Car| c.body.as_ref().map_or(&t.engine.car, |b| &b.style).clone();
        let same = |p: &&Pulled| {
            p.logo == logo
                && p.tender.0 == t.engine.tender
                && p.cars.len() == t.cars.len()
                && p.cars.iter().zip(&t.cars).all(|(p, c)| {
                    p.good == c.good && p.style == *c.body.as_ref().map_or(&t.engine.car, |b| &b.style) && p.steel == steel::Size::of(c)
                })
        };
        if let Some(p) = self.pulled.get(&t.id).filter(same) {
            return Some((p.tender.1.clone(), p.cars.iter().map(|c| c.model.clone()).collect()));
        }
        let tender = t
            .engine
            .tender
            .as_ref()
            .and_then(|n| self.tenders.iter().find(|c| c.name == *n))
            .map(|c| (c.kfm.clone(), c.dummies.clone(), c.run_length, None));
        let car = |c: &smr_game::economy::Car| {
            let kind = self.cars.get(c.good).or(self.cars.first())?;
            let (kfm, dummies) = smr_game::world::car_variant(&self.assets, &kind.kfm, &kind.dummies, &style(c));
            Some((kfm, dummies, kind.run_length, steel::Size::of(c)))
        };
        let cars: Vec<_> = t.cars.iter().map(car).collect();
        for files in tender.iter().chain(cars.iter().flatten()) {
            if !self.vehicles.contains_key(&vehicle_key(files, logo)) {
                self.reads(t).then(|| self.vehicle(files, logo))?;
            }
        }
        let mut get = |v: Option<VehicleFiles>| v.and_then(|files| self.vehicle(&files, logo));
        let tender = get(tender);
        let cars: Vec<_> = cars.into_iter().map(get).collect();
        let known = t
            .cars
            .iter()
            .zip(&cars)
            .map(|(c, r)| PulledCar { good: c.good, style: style(c), steel: steel::Size::of(c), model: r.clone() })
            .collect();
        self.pulled.insert(t.id, Pulled { logo, tender: (t.engine.tender.clone(), tender.clone()), cars: known });
        Some((tender, cars))
    }

    /// The first train whose engine or a wagon the mouse's ray meets, yours before the rivals'.
    fn train_under(&mut self, game: &Game, o: Vec3, d: Vec3) -> Option<usize> {
        let d = d.normalize();
        let mut hit = |t: &Train| {
            let from = v3(t.pose(&game.net, t.shown).0) - o;
            if (from - d * from.dot(d)).length() > t.length().max(2500.0) {
                return false;
            }
            let Some((tender, cars)) = self.whole(t) else { return false };
            let mut front = t.shown;
            let mut meets = |solid: [Vec3; 2], c: &smr_game::model::Couplings, scale: f32| {
                let at = vehicle_place(t, game, front, c, scale);
                front -= c.length() * scale;
                at.is_some_and(|(at, turned)| smr_game::frustum::meets(engine_place(at, turned, scale), solid, o, d).is_some())
            };
            let engine = self.engine(&t.engine, t.look()).is_some_and(|e| {
                let solid = e.anim.as_ref().map_or([Vec3::splat(-20.0), Vec3::splat(20.0)], |a| [a.gpu.min, a.gpu.max]);
                meets(solid, &e.couplings, ENGINE_SCALE)
            });
            engine
                || tender.iter().any(|r| meets([r.gpu.min, r.gpu.max], &r.couplings, ENGINE_SCALE))
                || cars.iter().flatten().any(|r| meets([r.gpu.min, r.gpu.max], &r.couplings, 1.0))
        };
        let of = |p: usize| (0..game.trains.len()).filter(move |&i| game.trains[i].owner == p);
        (0..game.players.len()).flat_map(of).find(|&i| hit(&game.trains[i]))
    }

    /// Load an engine's model and its animations on first use.
    fn engine(&mut self, e: &smr_game::world::Engine, look: smr_game::train::Look) -> Option<&EngineModel> {
        let key = engine_key(&e.name, look);
        if !self.engines.contains_key(&key) {
            let loaded = self.assets.contains(&e.kfm).then(|| {
                let anim = self.cache.engine(&self.assets, &e.kfm, (look.skin, look.logo));
                let cab = anim.as_ref().filter(|_| e.engineer).and_then(|a| a.body.model.node("dummy_engineer"));
                let couplings = smr_game::model::Couplings::load(&self.assets, &e.dummies, &e.kfm).unwrap_or_else(|| {
                    let (min, max) = anim.as_ref().map_or((-25.0, 25.0), |a| (a.gpu.min.y, a.gpu.max.y));
                    smr_game::model::Couplings { front: max, back: min, pivots: [max * 0.5, min * 0.5] }
                });
                let skins = anim.as_ref().map_or(1, |a| smr_game::render_model::ModelCache::skins(&self.assets, &a.body.model));
                EngineModel { couplings, anim, turn: e.run_length.max(1.0) * ENGINE_SCALE, cab, skins, used: 0 }
            });
            self.engines.insert(key.clone(), loaded);
        }
        let model = self.engines.get_mut(&key)?.as_mut()?;
        model.used = self.frame;
        Some(model)
    }

    /// Once a frame. Mods bring hundreds of engines: when many are loaded, those that nobody asks
    /// for any more go.
    fn tidy(&mut self) {
        self.frame += 1;
        if self.engines.len() < 30 {
            return;
        }
        let old: Vec<String> =
            self.engines.iter().filter(|(_, e)| e.as_ref().is_some_and(|e| e.used + 60 < self.frame)).map(|e| e.0.clone()).collect();
        for key in old {
            if let Some(Some(EngineModel { anim: Some(smr_game::render_model::Animated { body, gpu }), .. })) = self.engines.remove(&key) {
                drop(gpu);
                self.cache.forget(&body);
            }
        }
    }

    /// Forget everything built from the previous game state (track, buildings, industries).
    fn reload(&mut self) {
        self.fresh = usize::MAX;
        self.track.clear();
        self.track_key = u64::MAX;
        self.buildings = None;
        self.shows.clear();
        self.fx.clear();
        self.dust.clear();
        self.yards.clear();
        self.works.clear();
        self.scenery.clear();
        self.stands.clear();
    }

    /// Model of a station: its depot level (Depot/Station/Terminal) or its annex.
    fn station_nif(&mut self, st: &smr_game::network::Station) -> String {
        let key = match st.serves {
            Serves::City(_) => st.def.name.clone(),
            Serves::Industry(_) => st.name.clone(),
        };
        if let Some(n) = self.depot_nifs.get(&key) {
            return n.clone();
        }
        let nif = self
            .depots
            .called(&key)
            .and_then(|d| self.assets.kfm_nif(&d.kfm))
            .filter(|n| self.cache.get(&self.assets, n).is_some())
            .unwrap_or_else(|| self.depot.clone());
        self.depot_nifs.insert(key, nif.clone());
        nif
    }

    fn sync_track(&mut self, game: &Game) {
        // a quick look first: hardly ever anything has changed
        let key = game.net.pieces.iter().fold(game.net.pieces.len() as u64, |k, p| {
            let (c, s) = (&p.curve, p.spans.iter().map(|s| s.start + s.side as f32).sum::<f32>());
            let mid = c.profile.get(c.profile.len() / 2).copied().unwrap_or(0.0);
            c.coeff
                .iter()
                .flatten()
                .chain([&mid, &s])
                .fold(k ^ p.owner as u64, |k, v| (k ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3))
        });
        let platforms: Vec<usize> = (0..game.net.stations.len()).flat_map(|s| game.net.station_tracks(s)).collect();
        let key = platforms.iter().fold(key, |k, &p| (k ^ p as u64).wrapping_mul(0x100_0000_01b3));
        if key == self.track_key {
            return;
        }
        self.track_key = key;
        self.depot_at.clear();
        let mut old: std::collections::HashMap<u64, Vec<PieceModels>> = Default::default();
        for (k, m) in self.track.drain(..) {
            old.entry(k).or_default().push(m);
        }
        for (p, piece) in game.net.pieces.iter().enumerate() {
            let platform = platforms.contains(&p);
            let k = piece_key(&piece.curve, &piece.spans, platform);
            let m = old.get_mut(&k).and_then(Vec::pop).unwrap_or_else(|| self.piece_models(game, &piece.curve, &piece.spans, platform));
            self.track.push((k, m));
        }
    }

    /// Everything bent along one piece of track; 1.1 gives a station's `platform` other rails.
    fn piece_models(
        &mut self,
        game: &Game,
        curve: &smr_game::network::Curve,
        spans: &[smr_game::structures::Span],
        platform: bool,
    ) -> PieceModels {
        use smr_game::structures::Kind;
        let [mut rails, mut bridges, mut tunnels] = [(); 3].map(|_| Laid::default());
        let structures = &game.world.structures;
        // everything is laid by its share of t, not by length along the rails, and what hangs
        // over an end is pressed onto it
        let at = |s: f32| {
            let t = (s / curve.length).clamp(0.0, 1.0);
            (curve.point(t), curve.heading(t))
        };
        // the rails lie on the curve itself; earthworks bring the ground 10 to 22 below it
        let place = |f: f32, y: f32, z: f32| {
            let s = f * curve.length;
            let (p, yaw) = at(s);
            // rails follow the curve in tunnels, elsewhere they rest on the ground
            (v3(p) + vec3(-yaw.sin() * y, yaw.cos() * y, z), yaw)
        };
        // copies of the rail model end to end; one that starts on a bridge has no gravel bed
        //
        let on = |s: f32| spans.iter().find(|p| (p.start..=p.start + structures.span_len(p)).contains(&s)).map(|p| p.kind);
        let plain = if platform && self.assets.contains("track_depot.nif") { "track_depot.nif" } else { "track.nif" };
        for (model, kind) in [(plain, None), ("track_no_gravel.nif", Some(Kind::Bridge)), (plain, Some(Kind::Tunnel))] {
            let out = if kind == Some(Kind::Tunnel) { &mut tunnels } else { &mut rails };
            self.cache.bend(&self.assets, model, curve.length, &|s| on(s) == kind, &place, out);
        }
        // bridges and tunnels: their pieces bent along the curve from the span start, the second
        // models of them all after the first ones: the pane in a portal darkens
        // what is in it and hides what comes after it
        for second in [false, true] {
            for span in spans {
                let out = if span.kind == Kind::Tunnel { &mut tunnels } else { &mut bridges };
                let ty = &structures.types(span.kind)[span.ty];
                let mut off = span.start;
                for &k in &span.pieces {
                    let def = &ty.list(span.side)[k];
                    let (start, len) = (off, def.len.max(1.0));
                    off += len;
                    let place = |f: f32, y: f32, z: f32| {
                        let (p, yaw) = at(start + f * len);
                        (v3(p) + vec3(-yaw.sin() * y, yaw.cos() * y, z), yaw)
                    };
                    let Some(model) = (if second { def.model2.as_ref() } else { Some(&def.model) }) else { continue };
                    self.cache.bend(&self.assets, model, len - 0.01, &|_| true, &place, out);
                }
            }
        }
        PieceModels { rails: rails.model(), bridges: bridges.model(), tunnels: tunnels.model() }
    }

    /// Models of the planned track, rebuilt when the plan changes.
    fn sync_ghost(&mut self, game: &Game, plan: &[(smr_game::network::Curve, Vec<smr_game::structures::Span>)]) {
        let key = plan_key(plan);
        if key == self.ghost_key {
            return;
        }
        self.ghost_key = key;
        self.ghost = Default::default();
        for (curve, spans) in plan {
            let m = self.piece_models(game, curve, spans, false);
            self.ghost.push(m);
        }
    }

    /// Dust rides along every piece of track just laid, 1000 units a second.
    fn settle(&mut self, game: &mut Game, dt: f32) {
        for line in game.laid.drain(..) {
            self.dust.push((Rc::new(()), line, 0.0));
        }
        let fx = &mut self.fx;
        self.dust.retain_mut(|(owner, line, way)| {
            if *way >= line.length {
                return false;
            }
            fx.place("FX_TRACK_LAYING_DUST", owner, v3(line.point(*way / line.length)));
            *way += 1000.0 * dt;
            true
        });
    }

    /// Go on by `dt` seconds with what the trains are seen doing, and with the smoke, steam and dust
    /// of all there is. `calls`: the train whose bell or whistle the player sounds.
    fn animate(&mut self, game: &Game, view: Mat4, dt: f32, calls: Option<(usize, [bool; 2])>) {
        // (whoever plays the sounds of the last frame has had them)
        self.fx.heard.clear();
        let sees = smr_game::frustum::Frustum::new(view);
        // trains come and go in the list
        if !self.shows.iter().map(|s| s.id).eq(game.trains.iter().map(|t| t.id)) {
            let mut old = std::mem::take(&mut self.shows);
            let mut known = |id| old.iter().position(|s| s.id == id).map(|k| old.swap_remove(k));
            self.shows = game.trains.iter().map(|t| known(t.id).unwrap_or_else(|| Show { id: t.id, ..Default::default() })).collect();
            self.pulled.retain(|id, _| game.trains.iter().any(|t| t.id == *id));
        }
        for (i, t) in game.trains.iter().enumerate() {
            let going = t.under_way();
            let Some((tender, cars)) = self.whole(t) else { continue };
            let near = train_near(t, game, &sees);
            let show = &mut self.shows[i];
            let lasts = |r: &Option<Rc<Rolling>>, act: usize| r.as_ref().map_or(0.0, |r| r.body.lasts(act));
            wagons::line_up(&mut show.wagons, t.cars.iter().map(|c| c.good));
            for h in game.handled.iter().filter(|h| h.train == i) {
                let (Some((_, w)), Some(r)) = (show.wagons.get_mut(h.car).filter(|w| w.0 == h.good), cars.get(h.car)) else { continue };
                let st = &game.net.stations[h.station];
                // world ticks are a quarter of a second
                let turn = matches!(st.serves, Serves::City(_)).then(|| st.def.turn_time as f32 * 0.25);
                if h.loaded { w.load(h.track, turn, lasts(r, wagons::LOAD + h.track.min(2))) } else { w.unload() }
            }
            show.engineer.tick(going, dt);
            let Some(Some(em)) = self.engines.get(&engine_key(&t.engine.name, t.look())) else { continue };
            let Some(anim) = &em.anim else { continue };
            let Show { gait, way: last, coming, acts, .. } = &mut self.shows[i];
            let way = (t.shown - std::mem::replace(last, t.shown)).clamp(0.0, 500.0);
            let motion = gait::Motion {
                running: going,
                braking: t.braking,
                labours: t.labours(&game.net),
                calls: calls.filter(|c| c.0 == i).map_or([false; 2], |c| c.1),
            };
            let len = |f: usize| anim.body.acts[f].as_ref().map_or(0.0, |s| s.stop - s.start);
            let played = gait.tick(&motion, dt, [t.shown - way, t.shown].map(|d| em.rolled(d.max(0.0))), len);
            let place = |front: f32, c: &smr_game::model::Couplings, scale: f32| {
                let (at, turned) = vehicle_place(t, game, front, c, scale).filter(|_| near)?;
                Some(engine_place(at, turned, scale))
            };
            let mut front = t.shown;
            let tunnel = near
                && t.locate_past(&game.net, front - em.couplings.front * ENGINE_SCALE).is_some_and(|(piece, s)| {
                    game.net.pieces[piece].spans.iter().any(|x| {
                        x.kind == smr_game::structures::Kind::Tunnel && (x.start..=x.start + game.world.structures.span_len(x)).contains(&s)
                    })
                });
            let root = place(front, &em.couplings, ENGINE_SCALE).filter(|r| anim.gpu.seen_at(&sees, *r));
            *acts = self.fx.act(coming, &Stage { model: &anim.body.model, acts: &anim.body.acts, root, quiet: tunnel }, &played, dt, &sees);
            // the wheels' layers are all the same turning
            acts[0] = (WHEELS, em.rolled(t.shown));
            front -= em.couplings.length() * ENGINE_SCALE;
            let show = &mut self.shows[i];
            let pulled = std::iter::once((&mut show.tender, &tender, false, ENGINE_SCALE));
            for (w, r, loaded, scale) in
                pulled.chain(show.wagons.iter_mut().zip(&cars).zip(&t.cars).map(|(((_, w), r), c)| (w, r, c.amount > 0.0, 1.0)))
            {
                let played = w.tick(going, loaded, dt, |a| lasts(r, a));
                let Some(r) = r else { continue };
                let root = place(front, &r.couplings, scale).filter(|at| r.gpu.seen_at(&sees, *at));
                front -= r.couplings.length() * scale;
                w.acts = self.fx.act(
                    &mut w.coming,
                    &Stage { model: &r.body.model, acts: &r.body.acts, root, quiet: false },
                    &[played],
                    dt,
                    &sees,
                );
            }
        }
        self.fx.tick(dt);
    }

    /// Draw an engine as it runs, for a view of it alone.
    fn draw_engine(&self, name: &str, look: smr_game::train::Look, pos: Vec3, turned: (f32, f32), light: Light) {
        let Some(a) = self.engines.get(&engine_key(name, look)).and_then(|e| e.as_ref()?.anim.as_ref()) else { return };
        let pose = a.pose([(WHEELS, 0.0), (RUNNING, 0.0)].into_iter());
        let one = Drawn { pose: Some(&pose), at: engine_place(pos, turned, ENGINE_SCALE), paint: look.paint(), ..(&*a.gpu).into() };
        match light {
            Light::World => self.cache.draw([one]),
            Light::Studio => self.cache.draw_studio(one),
            Light::Room => self.cache.draw_in_room(one, InRoom::Engine),
        }
    }

    /// The engine turning in the Customize Train window, as the original films it: from 0.02·R·(110, `away`, 35) towards (0, 0.4·R, 20), R the model's bounding
    /// radius, 45° field of view, 0.628 rad/s.
    fn train_view(&mut self, e: &smr_game::world::Engine, look: smr_game::train::Look, time: f32, away: f32) -> Option<Texture2D> {
        let (min, max) = self.engine(e, look)?.anim.as_ref().map(|a| (a.gpu.min, a.gpu.max))?;
        let k = (max - min).length() * 0.5 * ENGINE_SCALE * 0.02;
        let rt = self.view.get_or_insert_with(|| smr_game::passes::scene_picture(1024, 1024, 1)).clone();
        set_camera(&Camera3D {
            position: vec3(110.0, away, 35.0) * k,
            target: vec3(0.0, 20.0 * k, 20.0),
            up: Vec3::Z,
            fovy: 45f32.to_radians(),
            z_near: 1.0,
            z_far: 5000.0,
            render_target: Some(rt.clone()),
            ..Default::default()
        });
        clear_background(Color::from_rgba(24, 20, 16, 255));
        self.draw_engine(&e.name, look, Vec3::ZERO, (PI / 2.0 - (time * 0.628_319) % std::f32::consts::TAU, 0.0), Light::Studio);
        set_default_camera();
        Some(rt.texture)
    }

    /// Get the roundhouse's light ready for a view from `eye`, with the shadows of `casters`
    /// from a lamp `high` over the middle that shines `spread` aside for 1 of depth.
    fn shade_room(&mut self, eye: Vec3, (high, spread): (f32, f32), casters: impl FnOnce(&mut Self)) {
        if let Some((shadows, lamp)) = self.cache.room(&self.assets, eye, high, spread) {
            shadows.update(lamp, || casters(self));
        }
    }

    /// A part of the roundhouse, or of the light in it.
    fn draw_room(&mut self, part: &str, xf: Mat4, what: InRoom) {
        if let Some(m) = self.cache.get(&self.assets, part) {
            self.cache.draw_in_room(Drawn { at: xf, ..(&*m).into() }, what);
        }
    }

    /// A picture of the window's size to draw a scene of its own into, and its camera: at `eye`
    /// towards `along`, `corner` degrees from the middle to a corner.
    fn stage(&mut self, eye: Vec3, along: Vec3, corner: f32) -> RenderTarget {
        let (w, h) = screen::pixels();
        if self.stage.as_ref().is_none_or(|s| (s.texture.width() as u32, s.texture.height() as u32) != (w, h)) {
            // as many samples as the window has
            let sample_count = screen::card_number(screen::SAMPLES).max(1);
            self.stage = Some(smr_game::passes::scene_picture(w, h, sample_count));
        }
        let rt = self.stage.clone().unwrap();
        let half = corner.to_radians().tan() * (h as f32 / w as f32).atan().sin();
        set_camera(&Camera3D {
            position: eye,
            target: eye + along * 100.0,
            up: Vec3::Z,
            fovy: 2.0 * half.atan(),
            z_near: 1.0,
            z_far: 5000.0,
            render_target: Some(rt.clone()),
            ..Default::default()
        });
        clear_background(BLACK);
        rt
    }

    /// The roundhouse: the engines on sale stand in a circle of 600, one every
    /// 18°, their noses to the middle, and the camera there turns to the chosen one: every frame
    /// it goes 2·dt of the way, a tenth at most.
    fn roundhouse(&mut self, sale: &[&smr_game::world::Engine], k: usize, dt: f32) -> Option<Texture2D> {
        let aim = k as f32 * 18.0 - 162.0;
        let step = (2.0 * dt).min(0.1);
        // (to one found far off it does not go all the way)
        let turned = self.turned.filter(|t| (t - aim).abs() < 108.0).map_or(aim, |t| t * (1.0 - step) + aim * step);
        self.turned = Some(turned);
        // angles run clockwise from +y
        let ahead = |deg: f32| vec3(deg.to_radians().sin(), deg.to_radians().cos(), 0.0);
        let (f, r) = (ahead(turned - 18.0), ahead(turned + 72.0));
        let dip = 0.279_252_7f32;
        // the chosen one and its neighbours at once, then one more a frame
        let away = |i: usize| (i as f32 * 18.0 - 162.0 - turned).abs();
        let mut wanted: Vec<usize> = (0..sale.len()).filter(|&i| away(i) < 96.0).collect();
        wanted.sort_by(|&a, &b| away(a).total_cmp(&away(b)));
        let mut more = 1;
        for i in wanted {
            if !self.engines.contains_key(&engine_key(&sale[i].name, sale[i].look())) {
                if away(i) >= 27.0 && more == 0 {
                    break;
                }
                more = 0;
            }
            self.engine(sale[i], sale[i].look());
        }
        let engines = |m: &mut Self, light: Light| {
            for (e, at) in sale.iter().enumerate().map(|(i, e)| (e, i as f32 * 18.0 - 162.0)).filter(|(_, at)| (at - turned).abs() < 60.0) {
                m.draw_engine(&e.name, e.look(), ahead(at) * 600.0, ((-90.0 - at).to_radians(), 0.0), light);
            }
        };
        let eye = r * 180.0 - f * 100.0 + Vec3::Z * 190.0;
        self.shade_room(eye, (500.0, 2.0), |m| engines(m, Light::World));
        let rt = self.stage(eye, f * dip.cos() - Vec3::Z * dip.sin(), 22.5);
        let hall = Mat4::from_rotation_z(-9f32.to_radians());
        self.draw_room("Roundhouse.nif#bright", hall, InRoom::Bright);
        self.draw_room("Roundhouse.nif#hall", hall, InRoom::Walls);
        self.draw_room("Roundhouse.nif#rays", hall, InRoom::Rays);
        engines(self, Light::Room);
        set_default_camera();
        Some(rt.texture)
    }

    /// The engine on the turntable (`turntable.nif`), seen from the scene's Camera_TurnTable with
    /// a 30° half angle to the corner; one turn takes 33.3 s.
    fn roundhouse_view(&mut self, e: &smr_game::world::Engine, time: f32) -> Option<Texture2D> {
        self.engine(e, e.look())?;
        let turn = -time * std::f32::consts::TAU / 33.333_336;
        let engine = |m: &mut Self, light: Light| {
            m.draw_engine(&e.name, e.look(), Vec3::ZERO, (PI / 2.0 + turn, 0.0), light);
        };
        let eye = vec3(-181.59366, 467.84137, 117.412346);
        self.shade_room(eye, (400.0, 1.0), |m| engine(m, Light::World));
        let rt = self.stage(eye, vec3(0.36250407, -0.92391086, -0.12239125), 30.0);
        self.draw_room("turntable.nif#bright", Mat4::IDENTITY, InRoom::Bright);
        self.draw_room("turntable.nif#hall", Mat4::IDENTITY, InRoom::Walls);
        self.draw_room("turntable.nif#wheel", Mat4::from_rotation_z(turn), InRoom::Walls);
        self.draw_room("turntable.nif#rays", Mat4::IDENTITY, InRoom::Rays);
        engine(self, Light::Room);
        set_default_camera();
        Some(rt.texture)
    }

    /// Tell the cities of the plan (track, or a depot at the cursor) and take up what they and the
    /// industries have come to look like.
    fn sync_buildings(
        &mut self,
        game: &mut Game,
        plan: &[(smr_game::network::Curve, Vec<smr_game::structures::Span>)],
        depot: Option<(Vec3, f32, Option<Serves>)>,
    ) {
        use std::hash::{Hash, Hasher};
        // the plan counts as it was a tenth of a second ago at most
        let depot = depot.and_then(|(at, h, s)| if let Some(Serves::City(c)) = s { Some((c, [at.x, at.y], h)) } else { None });
        let key = {
            let mut k = std::hash::DefaultHasher::new();
            depot.map(|(c, at, h)| (c, [at[0], at[1], h].map(f32::to_bits))).hash(&mut k);
            plan_key(plan) ^ k.finish()
        };
        let none = plan.is_empty() && depot.is_none();
        if key != self.planned.0 && (none || get_time() - self.planned.1 > 0.1) {
            game.plan_towns(plan, depot);
            self.planned = (key, get_time());
        }
        self.town = {
            let mut h = std::hash::DefaultHasher::new();
            for p in &game.net.pieces {
                (p.a, p.b, (p.curve.length as i64)).hash(&mut h);
            }
            for s in &game.net.stations {
                (s.piece, s.size, s.flip).hash(&mut h);
            }
            game.world.cities.iter().for_each(|c| c.level.hash(&mut h));
            game.world.industries.iter().for_each(|i| i.site.len().hash(&mut h));
            h.finish()
        };
        let Some(towns) = &game.towns else { return };
        if self.buildings.as_ref().is_some_and(|b| b.0 == towns.version) {
            return;
        }
        let mut groups: Vec<InstGroup> = Vec::new();
        self.houses.clear();
        self.houses.resize_with(game.world.cities.len(), Vec::new);
        for (city, nif, p, yaw) in towns.buildings(&game.world) {
            let scale = smr_game::cities::CITY_SCALE;
            let z = smr_game::structures::surface(&game.world, p).0;
            let (s, c) = yaw.sin_cos();
            let (s, c) = (s * scale, c * scale);
            if !self.house_solids.contains_key(nif) {
                self.house_solids.insert(nif.to_string(), self.cache.points(&self.assets, nif).map(|v| Rc::new(Solid::new(v))));
            }
            if let Some(solid) = &self.house_solids[nif] {
                let root = Mat4::from_translation(vec3(p[0], p[1], z)) * Mat4::from_rotation_z(yaw) * Mat4::from_scale(Vec3::splat(scale));
                self.houses[city].push((solid.clone(), root));
            }
            let inst = smr_game::clutter::Instance {
                rows: [[c, -s, 0.0, p[0]], [s, c, 0.0, p[1]], [0.0, 0.0, scale, z]],
                tint: [1.0, 1.0, 1.0, city as f32],
            };
            match groups.iter_mut().find(|g| g.nif == nif) {
                Some(g) => g.instances.push(inst),
                None => groups.push(InstGroup { nif: nif.to_string(), instances: vec![inst], shading: InstShading::City }),
            }
        }
        self.city_half = towns.halves();
        self.buildings = None; // free the old buffers first
        self.buildings = Some((towns.version, self.cache.instanced(&self.assets, &groups)));
    }

    /// The first city one of whose houses is on the ray from `o` along `d`, and
    /// how many times `d` away the nearest of them is.
    fn city_under(&self, o: Vec3, d: Vec3) -> Option<(usize, f32)> {
        let nearest = |all: &Vec<(Rc<Solid>, Mat4)>| all.iter().filter_map(|(s, at)| s.met(*at, o, d)).min_by(f32::total_cmp);
        self.houses.iter().enumerate().find_map(|(c, all)| Some((c, nearest(all)?)))
    }

    fn draw_cities(&self, view_proj: Mat4, eye: Option<Vec3>) {
        if let Some((_, Some(city))) = &self.buildings {
            city.draw(view_proj, eye);
        }
    }

    fn draw_works(&self, view_proj: Mat4) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        self.cache.draw(self.works.drawn(self.chosen[1]).chain(self.yards.drawn()).filter(|d| d.model.seen_at(&f, d.at)));
    }

    /// Rocks, rapids, animals and the like: the original draws them last, over the water.
    fn draw_scenery(&self, view_proj: Mat4) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        self.cache.draw(self.scenery.drawn().filter(|d| d.model.seen_at(&f, d.at)));
    }

    /// The bridges near water, for its pictures.
    fn draw_bridges_by(&self, f: &smr_game::frustum::Frustum, game: &Game) {
        let near = |p: Vec3| game.world.near_shore([p.x, p.y], smr_game::mirror::TRACK_NEAR);
        let laid = self
            .track
            .iter()
            .zip(&game.net.pieces)
            .enumerate()
            .filter(|(_, (_, p))| near(v3(p.curve.point(0.5))))
            .flat_map(|(p, (t, _))| t.1.bridges.iter().map(move |m| (p, m)));
        let planned = self.ghost.iter().flat_map(|m| &m.bridges).filter(|m| near((m.min + m.max) * 0.5)).map(|m| (usize::MAX, m));
        self.cache.draw_built(laid.chain(planned).filter(|(_, m)| m.seen(f)).map(|(p, m)| Drawn { hilight: self.tint_of(p), ..m.into() }));
    }

    /// Of the works, their yards and the decorations those near water, for its pictures.
    fn by_water<'a>(&'a self, f: &'a smr_game::frustum::Frustum, game: &'a Game) -> impl Iterator<Item = Drawn<'a>> {
        let works = self.works.drawn(self.chosen[1]).chain(self.yards.drawn()).filter(|_| !self.bare);
        works.filter(|d| near_water(game, d)).chain(self.scenery.by_water()).filter(|d| d.model.seen_at(f, d.at))
    }

    /// What of all this is under water, over its bed.
    fn draw_sunk(&mut self, view_proj: Mat4, eye: Vec3, game: &Game) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        self.cache.set_eye(Some(eye));
        self.cache.draw(self.by_water(&f, game));
        self.draw_bridges_by(&f, game);
    }

    /// What water mirrors: of track the bridges alone, no stations or signals, and
    /// land and trees only with the best shaders. It shines as seen by the camera itself, at `eye`.
    fn draw_mirrored(
        &mut self,
        view_proj: Mat4,
        eye: Vec3,
        game: &Game,
        terrain: &Terrain3d,
        clutter: Option<&smr_game::render_model::Instanced>,
    ) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        self.cache.set_eye(Some(eye));
        if terrain.quality() > 1 {
            terrain.draw_ground(view_proj, eye);
        }
        self.draw_bridges_by(&f, game);
        if let Some((_, Some(city))) = self.buildings.as_ref().filter(|_| !self.bare) {
            let by: Vec<bool> = game.world.cities.iter().map(|c| game.world.near_shore(c.pos, smr_game::mirror::NEAR)).collect();
            city.draw_of(view_proj, eye, &by);
        }
        let moving = self.vehicles().chain(self.stands.mirrored()).filter(|d| near_water(game, d) && d.model.seen_at(&f, d.at));
        self.cache.draw(self.by_water(&f, game).chain(moving));
        if let Some(c) = clutter.filter(|_| terrain.quality() > 1 && !self.bare) {
            c.draw(view_proj, Some(eye));
        }
    }

    /// Trees and city buildings see-through, as strong as the original's blend factors
    /// 0xB0B0B0B0 and 0x90909090 make them.
    fn draw_faded(&self, view_proj: Mat4, eye: Vec3, clutter: Option<&smr_game::render_model::Instanced>) {
        if let Some((_, Some(city))) = &self.buildings {
            city.draw_faded(view_proj, eye, 144.0 / 255.0);
        }
        if let Some(c) = clutter {
            c.draw_faded(view_proj, eye, 176.0 / 255.0);
        }
    }

    fn tint_of(&self, p: usize) -> Vec3 {
        if p == usize::MAX { self.ghost_tint } else { self.tint.get(p).copied().unwrap_or(Vec3::ZERO) }
    }

    /// Some of the models of laid track that this view sees and, if `planned`, those of the plan.
    fn laid<'a>(&'a self, view_proj: Mat4, planned: bool, which: fn(&PieceModels) -> &Option<GpuModel>) -> impl Iterator<Item = Drawn<'a>> {
        let f = smr_game::frustum::Frustum::new(view_proj);
        let track = self.track.iter().enumerate().map(|(p, t)| (p, &t.1));
        let plan = self.ghost.iter().filter(move |_| planned).map(|m| (usize::MAX, m));
        track
            .chain(plan)
            .flat_map(move |(p, m)| which(m).iter().map(move |g| (p, g)))
            .filter(move |g| g.1.seen(&f))
            .map(|(p, g)| Drawn { hilight: self.tint_of(p), ..g.into() })
    }

    /// Rails and the blocks at their ends.
    fn draw_rails(&mut self, view_proj: Mat4) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        let stop = self.cache.get(&self.assets, "trackendblock.nif");
        let ends = self.stops.iter().filter(|s| f.sees_sphere(s.1, 900.0));
        let ends = stop
            .iter()
            .flat_map(|m| ends.clone().map(|&(p, at, h)| Drawn { at: standing(at, h), hilight: self.tint_of(p), ..(&**m).into() }));
        self.cache.draw_rails(self.laid(view_proj, true, |m| &m.rails).chain(ends));
    }

    /// Tunnels go over the rails and the trains, which are seen through the dark pane in a portal,
    /// and before the ground, which that pane hides.
    fn draw_tunnels(&self, view_proj: Mat4) {
        self.cache.draw_built(self.laid(view_proj, true, |m| &m.tunnels));
    }

    /// Bridges go over the ground: their edges are not all solid.
    fn draw_bridges(&self, view_proj: Mat4) {
        self.cache.draw_built(self.laid(view_proj, true, |m| &m.bridges));
    }

    /// What throws shadows of track: bridges and tunnels already built.
    fn shade_of_track(&self, view_proj: Mat4) {
        self.cache.draw_built(self.laid(view_proj, false, |m| &m.bridges).chain(self.laid(view_proj, false, |m| &m.tunnels)));
    }

    fn vehicles(&self) -> impl Iterator<Item = Drawn<'_>> {
        self.vehicles_now.iter().map(|v| Drawn {
            model: &v.model,
            pose: Some(&v.pose),
            at: v.at,
            hilight: v.hilight,
            paint: v.paint,
            solid: v.solid,
        })
    }

    /// Draw the vehicles of the trains that this view sees, one after another. A
    /// faint one hides what is drawn after it, the ground too: through it are seen the rails and
    /// the colour under the map.
    fn draw_trains(&self, view_proj: Mat4) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        let mut solid = Vec::new();
        for d in self.vehicles().filter(|d| d.model.seen_at(&f, d.at)) {
            solid.push(d);
            if d.faint() {
                self.cache.draw(solid.drain(..));
                self.cache.draw_faint([d]);
            }
        }
        self.cache.draw(solid);
    }

    /// What throws shadows of trains: all that is solid.
    fn shade_of_trains(&self, view_proj: Mat4) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        self.cache.draw(self.vehicles().filter(|d| d.model.seen_at(&f, d.at)));
    }

    /// Whatever stands and is coming or going, the farthest first: the ground is seen through it.
    fn draw_faint(&self, view_proj: Mat4, eye: Vec3) {
        let f = smr_game::frustum::Frustum::new(view_proj);
        let works = self.works.drawn(self.chosen[1]).chain(self.yards.drawn()).filter(|_| !self.bare);
        let all = works.chain(self.stands.drawn(self.chosen[0]));
        let mut all: Vec<_> = all.filter(|d| d.faint() && d.model.seen_at(&f, d.at)).collect();
        let far = |d: &Drawn| d.at.w_axis.truncate().distance_squared(eye);
        all.sort_by(|a, b| far(b).total_cmp(&far(a)));
        self.cache.draw_faint(all);
    }

    /// Trees and city buildings. No `eye`: for shadows, see [`ModelCache::set_eye`].
    fn draw_towns(&self, view_proj: Mat4, eye: Option<Vec3>, clutter: Option<&smr_game::render_model::Instanced>) {
        if self.bare || self.faded {
            return;
        }
        if let Some(c) = clutter {
            c.draw(view_proj, eye);
        }
        self.draw_cities(view_proj, eye);
    }

    /// Industries, `small`, stations and signals (NIF, place). They have edges to be seen
    /// through, so the ground has to be there before them.
    fn draw_standing(&mut self, view_proj: Mat4, small: &[(String, Mat4)]) {
        if !self.bare {
            self.draw_works(view_proj);
        }
        let f = smr_game::frustum::Frustum::new(view_proj);
        let (assets, cache) = (&self.assets, &mut self.cache);
        let little: Vec<_> = small
            .iter()
            .filter(|s| f.sees_sphere(s.1.w_axis.truncate(), 900.0))
            .filter_map(|(nif, at)| Some((cache.get(assets, nif)?, *at)))
            .collect();
        let little = little.iter().map(|(m, at)| Drawn { at: *at, ..(&**m).into() });
        self.cache.draw(self.stands.drawn(self.chosen[0]).filter(|d| d.model.seen_at(&f, d.at)).chain(little));
    }

    /// Where the vehicles of the trains are this frame, of those in `view` or close to it.
    fn place_trains(&mut self, game: &Game, view: Mat4) {
        let near = smr_game::frustum::Frustum::new(view);
        self.vehicles_now.clear();
        self.plain_trains.clear();
        for (i, t) in game.trains.iter().enumerate().filter(|(_, t)| train_near(t, game, &near)) {
            if let Some(towed) = self.whole(t)
                && self.place_train(i, t, game, towed).is_none()
            {
                self.plain_trains.push(i);
            }
        }
        self.fresh = 1;
    }

    /// Where the engine's model stands.
    fn train_point(&self, t: &Train, game: &Game) -> Option<Vec3> {
        let engine = self.engines.get(&engine_key(&t.engine.name, t.look()))?.as_ref()?;
        Some(vehicle_place(t, game, t.shown, &engine.couplings, ENGINE_SCALE)?.0)
    }

    /// None if the game lacks any of its models.
    fn place_train(&mut self, i: usize, t: &Train, game: &Game, (tender, cars): Towed) -> Option<()> {
        let look = t.look();
        let cars: Vec<_> = cars.into_iter().collect::<Option<_>>()?;
        let em = self.engines.get(&engine_key(&t.engine.name, look))?.as_ref()?;
        let anim = em.anim.as_ref()?;
        let show = self.shows.iter_mut().find(|s| s.id == t.id)?;
        let hilight = if self.chosen[2] == Some(i) { smr_game::actors::CHOSEN } else { Vec3::ZERO };
        let paint = look.paint();
        let clear = if t.passed { 0.59 } else { 1.0 };
        let mut front = t.shown;
        if let Some((at, turned)) = vehicle_place(t, game, front, &em.couplings, ENGINE_SCALE) {
            let playing = || show.acts.iter().copied();
            let place = engine_place(at, turned, ENGINE_SCALE);
            if let (Some(cab), false) = (em.cab, self.engineers.is_empty()) {
                let man = &self.engineers[t.id % self.engineers.len()];
                let model = self.cache.posed(&self.assets, &man.nif, &man.model, None);
                let (act, time) = show.engineer.act();
                let at = engine_place(place.transform_point3(anim.node_at(playing(), cab)), turned, ENGINE_SCALE * wagons::ENGINEER_SCALE);
                self.vehicles_now.push(Vehicle {
                    model,
                    pose: man.pose(&[(act, time)]),
                    at,
                    hilight: Vec3::ZERO,
                    paint: Vec3::ONE,
                    solid: 1.0,
                });
            }
            self.vehicles_now.push(Vehicle {
                model: anim.gpu.clone(),
                pose: anim.pose(playing()),
                at: place,
                hilight,
                paint,
                solid: clear,
            });
        }
        front -= em.couplings.length() * ENGINE_SCALE;
        // coupled hookup to hookup from the head back, each vehicle standing on its two pivots
        let tender = tender.iter().zip([&mut show.tender]).map(|(r, w)| (r, w, ENGINE_SCALE));
        for (r, wagon, scale) in tender.chain(cars.iter().zip(&mut show.wagons).map(|(r, w)| (r, &mut w.1, 1.0))) {
            let place = vehicle_place(t, game, front, &r.couplings, scale);
            front -= r.couplings.length() * scale;
            // not out of the depot yet
            let Some((at, turned)) = place else {
                wagon.solid = 0.0;
                continue;
            };
            let mut acts = vec![(wagons::WHEELS, t.shown / r.turn * r.body.lasts(wagons::WHEELS))];
            acts.extend(&wagon.acts);
            let pose = r.body.pose(&acts);
            self.vehicles_now.push(Vehicle {
                model: r.gpu.clone(),
                pose,
                at: engine_place(at, turned, scale),
                hilight,
                paint,
                solid: clear * wagon.solid,
            });
        }
        Some(())
    }
}

/// Whether any of a train may be in view.
fn train_near(t: &Train, game: &Game, view: &smr_game::frustum::Frustum) -> bool {
    t.locate_past(&game.net, t.shown).is_none_or(|(piece, s)| view.sees_sphere(rail_point(game, piece, s), t.length().max(2500.0)))
}

/// Where the first industry of this kind in the country is.
fn industry_named(world: &World, name: &str) -> Option<[f32; 2]> {
    world.industries.iter().find(|i| world.industry_types[i.ty].name == name && i.city.is_none()).map(|i| i.pos)
}

/// What a script asks of the game: the camera over a place, where one is in the window, a train.
fn answer(line: &str, game: &mut Game, cam: &mut Cam) {
    let v: Vec<&str> = line.split(' ').collect();
    let n = |k: usize| v[k].parse::<f32>().expect("a number");
    let place = |k: usize| {
        let name = v[k..].join(" ");
        script::place(game, &name).unwrap_or_else(|| panic!("no city, industry or train {name}"))
    };
    let at = match v[0] {
        "go" => {
            let p = place(2);
            (cam.target, cam.dist, cam.pitch, cam.free) = (p.into(), n(1), camera_pitch(n(1)), true);
            let eye = cam.eye();
            cam.floor = game.world.height_at([eye.x, eye.y]) + OVER_GROUND;
            return cam.settle();
        }
        "dot" => routeui::station_at(game, n(1) as usize),
        // the next page of news, or a mayor's mission
        "event" => return game.fire_event(),
        "mission" => {
            game.offer_mayor();
            return;
        }
        // `line`: two depots and track between them, at the nearest cities where that can be built
        "line" => {
            let at: Vec<(String, [f32; 2])> = game.world.cities.iter().map(|c| (c.name.clone(), c.pos)).collect();
            let far = |&(a, b): &(usize, usize)| (at[a].1[0] - at[b].1[0]).hypot(at[a].1[1] - at[b].1[1]);
            let mut pairs: Vec<(usize, usize)> =
                (0..at.len()).flat_map(|a| (0..a).map(move |b| (a, b))).filter(|p| far(p) > 2500.0).collect();
            pairs.sort_by(|a, b| far(a).total_cmp(&far(b)));
            let done = pairs.iter().find(|p| {
                let before = (game.net.clone(), game.players[0].cash, game.players[0].ledger.clone());
                let built = game.demo(&at[p.0].0, &at[p.1].0);
                if built.is_err() {
                    (game.net, game.players[0].cash, game.players[0].ledger) = before;
                }
                built.is_ok()
            });
            eprintln!("line: {:?}", done.map(|p| (&at[p.0].0, &at[p.1].0)));
            return;
        }
        // `train ENGINE:GOOD,GOOD`: full wagons between the player's last two stations, in place of
        // the trains there were; no engine: the usual one; `*N`: the N-th eight of the map's goods
        "train" => {
            let what = v[1..].join(" ");
            let (engine, goods) = what.split_once(':').expect("ENGINE:GOODS");
            let named = |name: &str| game.world.goods.iter().position(|g| g.name == name).unwrap_or_else(|| panic!("no good {name}"));
            let goods: Vec<usize> = match goods.strip_prefix('*') {
                Some(k) => (0..game.world.goods.len()).skip(k.parse::<usize>().expect("a number") * 8).take(8).collect(),
                None => goods.split(',').filter(|g| !g.is_empty()).map(named).collect(),
            };
            let engine = if engine.is_empty() {
                game.usual_engine()
            } else {
                game.world.engines.iter().position(|e| e.name == engine || e.title == engine)
            };
            let mine: Vec<usize> = (0..game.net.stations.len()).filter(|&s| game.net.stations[s].owner == 0).collect();
            let [.., from, to] = mine[..] else { panic!("two stations") };
            game.trains.clear();
            let Some(engine) = engine else {
                return eprintln!("train: only {:?}", game.world.engines.iter().map(|e| (&e.name, &e.title)).collect::<Vec<_>>());
            };
            match game.buy_train_with(engine, from, to, &goods) {
                Ok(t) => {
                    for g in goods {
                        let car = game.new_car(&game.trains[t].engine, g);
                        game.trains[t].cars.push(smr_game::economy::Car { amount: 1.0, ..car });
                    }
                    // until it has gone its own length, or as far as the line lets it
                    let x = &game.trains[t];
                    let (mut last, out) = (x.dist, x.dist + x.engine_len() + x.cars.iter().map(|c| x.car_len(c)).sum::<f32>());
                    for _ in 0..600 {
                        match game.trains.get(t) {
                            Some(x) if x.dist < out && x.dist >= last => last = x.dist,
                            _ => break,
                        }
                        game.step();
                    }
                }
                Err(e) => eprintln!("train: {e:#}"),
            }
            return;
        }
        _ => {
            let p = place(3);
            let q = cam.camera().matrix().project_point3(vec3(p[0] + n(1), p[1] + n(2), p[2]));
            vec2((q.x + 1.0) * screen_width(), (1.0 - q.y) * screen_height()) / 2.0
        }
    };
    *script::PLACE.lock().unwrap() = at;
}

/// Trees, rocks and shrubs from the atlas, instanced on the GPU.
struct Scenery {
    sets: smr_game::clutter::ClutterSets,
    scan: Option<SceneryScan>,
}

struct SceneryScan {
    job: smr_game::clutter::Scatter,
    keep_out: Vec<([f32; 2], f32)>,
}

impl Scenery {
    fn load(install: &std::path::Path) -> Option<Self> {
        let sets = smr_game::clutter::ClutterSets::load(install).map_err(|e| eprintln!("clutter: {e:#}")).ok()?;
        Some(Self { sets, scan: None })
    }

    fn advance(&mut self, m: &mut Models, world: &World, density: u8, rows: usize) -> Option<smr_game::render_model::Instanced> {
        let sets = &self.sets;
        let SceneryScan { job, keep_out } = self.scan.get_or_insert_with(|| {
            let keep_out: Vec<([f32; 2], f32)> =
                world.industries.iter().filter(|i| i.city.is_none()).map(|i| (i.at(), world.industry_types[i.ty].half_diag)).collect();
            SceneryScan { job: Default::default(), keep_out }
        });
        if !job.advance(world, sets, density.into(), keep_out, rows) {
            return None;
        }
        let groups: Vec<InstGroup> = self
            .scan
            .take()
            .unwrap()
            .job
            .finish()
            .into_iter()
            .map(|((kind, k), instances)| {
                let list = match kind {
                    0 => &sets.trees,
                    1 => &sets.rocks,
                    _ => &sets.shrubs,
                };
                InstGroup {
                    nif: list[k].nif.clone(),
                    instances,
                    shading: InstShading::Clutter { textures: sets.textures[kind as usize].clone(), weights: list[k].weights },
                }
            })
            .collect();
        m.cache.instanced(&m.assets, &groups)
    }
}

/// Top of the rails at arc length `s` of a piece.
fn rail_point(game: &Game, piece: usize, s: f32) -> Vec3 {
    v3(game.net.pieces[piece].curve.point_past(s))
}

/// Local movement, clockwise turn, tilt toward the ground and zoom in.
fn camera_input(down: impl Fn(KeyCode) -> bool) -> (Vec2, f32, f32, f32) {
    let [w, s, a, d, q, e, r, f, z, x, _, _] = keys::CAMERA_IDS;
    let axis = |plus, minus| (down(plus) as i32 - down(minus) as i32) as f32;
    let movement = vec2(axis(d, a), axis(w, s));
    let yaw = axis(e, q);
    let tilt = axis(r, f);
    let zoom = axis(x, z);
    (movement, yaw, tilt, zoom)
}

/// Keys that scroll the view, with how far right and ahead each takes it; those between the
/// arrows go slantwise.
const SCROLL_KEYS: [(KeyCode, f32, f32); 8] = [
    (KeyCode::Left, -1.0, 0.0),
    (KeyCode::Right, 1.0, 0.0),
    (KeyCode::Up, 0.0, 1.0),
    (KeyCode::Down, 0.0, -1.0),
    (KeyCode::Home, -1.0, 1.0),
    (KeyCode::PageUp, 1.0, 1.0),
    (KeyCode::End, -1.0, -1.0),
    (KeyCode::PageDown, 1.0, -1.0),
];

fn save_dir() -> std::path::PathBuf {
    health::documents()
}

/// The next of the files Auto0, Auto1, … that automatic saves go to in turn: one
/// not there yet, else the oldest.
fn autosave_path() -> std::path::PathBuf {
    (0..options::AUTOSAVES)
        .map(|k| save_dir().join(format!("Auto{k}.json")))
        .min_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        .unwrap_or_default()
}

/// A picture of the window's inside. What was drawn there half through is not so in it.
fn screen_picture() -> Image {
    #[cfg(not(target_vendor = "apple"))]
    let mut picture = get_screen_data();
    #[cfg(target_vendor = "apple")]
    let mut picture = if smr_game::native_metal() {
        // SAFETY: render thread, flush all queued batches before the readback.
        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
        let (width, height, bytes) = gl.quad_context.capture_rgba();
        Image { width: width as _, height: height as _, bytes }
    } else {
        get_screen_data()
    };
    picture.bytes.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
    picture
}

/// The stopped game's last frame, to stand behind a window that waits for an answer; and alone when
/// it has one, or the rest of that frame would be black.
struct Behind(Texture2D, u32, #[allow(dead_code)] hold::Kept);

impl Behind {
    fn new() -> Self {
        tips::none();
        Self(Texture2D::from_image(&screen_picture()), 0, hold::Kept::new())
    }

    fn draw(&self) {
        draw_texture_ex(
            &self.0,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(screen_width(), screen_height())), flip_y: true, ..Default::default() },
        );
    }

    /// The window's frame is done. `--window-shot <png>`: a picture of the fifth, or of frame
    /// `--frames` (check).
    async fn next(&mut self) {
        self.1 += 1;
        let args: Vec<String> = std::env::args().collect();
        if self.1 == shown_frame(&args)
            && let Some(p) = args.iter().position(|a| a == "--window-shot").and_then(|i| args.get(i + 1))
        {
            screen_picture().export_png(p);
            headless::exit(0);
        }
        next_frame().await;
    }
}

/// The frame of a window that a picture shows.
fn shown_frame(args: &[String]) -> u32 {
    args.iter().position(|a| a == "--frames").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(5)
}

fn enter_pressed() -> bool {
    is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter)
}

/// A message or a question over the stopped game: which of the buttons `labels` was pressed; Enter
/// is the first, Escape the last. Those about files stand in the `middle` ([`ui::Popup`]).
async fn ask(title: &str, text: &str, labels: &[&str], middle: bool) -> usize {
    let mut back = Behind::new();
    next_frame().await;
    loop {
        back.draw();
        let mouse = Vec2::from(mouse_position());
        let p = ui::Popup::new(text, labels, middle).moved("Question", mouse);
        p.draw(title, labels, mouse);
        let hit = if enter_pressed() {
            Some(0)
        } else if is_key_pressed(KeyCode::Escape) {
            Some(labels.len() - 1)
        } else if is_mouse_button_pressed(MouseButton::Left) {
            p.buttons.iter().position(|b| b.contains(mouse))
        } else {
            None
        };
        if let Some(k) = hit {
            back.draw();
            return k;
        }
        back.next().await;
    }
}

/// Yes to a question of the game's own?
async fn ask_yes(title: &str, question: &str) -> bool {
    ask(title, question, &["Yes", "No"], false).await == 0
}

/// What the column says once a game is saved.
const SAVED: &str = "The game has been saved.";

/// The window that says why a game could not be saved.
async fn not_saved(path: &std::path::Path, why: &anyhow::Error) {
    let text = format!("Failed to save '{}'. {why:#}", path.file_name().unwrap_or_default().to_string_lossy());
    ask("File Error", &text, &["OK"], false).await;
}

/// Why a file cannot be loaded, in the original's words.
fn file_error(path: &std::path::Path, why: &str) -> String {
    format!("Failed to load '{}'. {why}", path.file_name().unwrap_or_default().to_string_lossy())
}

/// Can the file `path` be loaded? Else a window says why not.
async fn can_load(path: &std::path::Path) -> bool {
    match Game::bad_save(path) {
        Some(why) => {
            ask("File Error", &file_error(path, why), &["OK"], false).await;
            false
        }
        None => true,
    }
}

fn quick_save_path() -> std::path::PathBuf {
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    if std::env::var_os("SMR_IPAD_TEST").is_some() {
        return save_dir().join("simulator-test.json");
    }
    save_dir().join("quick.json")
}

/// Where a vehicle stands on its two pivots, its front hookup at `front` of the train's way: the
/// place, heading and lean with the track, past whose ends it goes straight on. The engine is
/// always there, what it pulls once its front pivot is on the track.
fn vehicle_place(t: &Train, game: &Game, front: f32, c: &smr_game::model::Couplings, scale: f32) -> Option<(Vec3, (f32, f32))> {
    let origin = front - c.front * scale;
    let [pf, pb] = c.pivots.map(|p| p * scale);
    let (first, second) = (t.locate_past(&game.net, origin + pf)?, t.locate_past(&game.net, origin + pb)?);
    if front < t.shown && !(0.0..=game.net.pieces[first.0].curve.length).contains(&first.1) {
        return None;
    }
    let [a, b] = [first, second].map(|(piece, s)| rail_point(game, piece, s));
    let h = (a.y - b.y).atan2(a.x - b.x);
    let lean = (a.z - b.z).atan2((a.x - b.x).hypot(a.y - b.y));
    Some((b + (a - b) * (-pb / (pf - pb)), (h, lean)))
}

/// Tenders and wagons are built per model, length and logo.
fn vehicle_key((kfm, dummies, _, steel): &VehicleFiles, logo: u8) -> String {
    let key = format!("{kfm}|{dummies}|{logo}");
    if let Some(size) = steel { size.key(&key) } else { key }
}

/// Engine models are built per engine, skin and logo.
fn engine_key(name: &str, look: smr_game::train::Look) -> String {
    format!("{name}|{}|{}", look.skin, look.logo)
}

/// Engine, stops and consist being chosen for a new train.
#[derive(Clone)]
struct BuyDialog {
    /// Stations in route order (2..=10); clicking a station on the map adds it.
    stops: Vec<usize>,
    /// Index into `World::engines`.
    engine: usize,
    /// Consist and "wait for full load" per stop.
    plan: Vec<smr_game::train::StopPlan>,
    /// Stop whose consist the goods rows edit (Tab cycles).
    edit: usize,
    /// "Priority:" (IF_ROUTINGSCREEN_PRIORITY_COMBO), Normal 2 by default.
    priority: u8,
    /// The train being re-routed (Route on the train panel); None = a new train.
    train: Option<usize>,
    /// Only its engine is to be changed (Upgrade): the hall is all there is of this.
    swap: bool,
    /// Opened from the report of trains: the clock goes on, as in the report.
    runs: bool,
    /// The panel of stop `edit` is open over the map, `beside` the list when it was opened there.
    popup: bool,
    beside: bool,
    /// Where the callouts of the stops stand; empty until the first is placed.
    spots: Vec<routeui::Spot>,
    /// A stop, and the pixels rolled away of the goods in its panel.
    rolled: std::cell::Cell<(usize, usize)>,
    /// The list of priorities.
    listing: droplist::DropList,
    /// The engine picker is open, showing this engine.
    picking: Option<usize>,
    /// The engines found in the list, in their order: the hall goes through these. Empty: all.
    found: Vec<usize>,
    /// What each engine on sale would do on this route, while the picker is open.
    fits: Option<Vec<(usize, smr_game::worth::Fit)>>,
    /// When a button held down there goes on to the next engine.
    again: f64,
}

/// Nothing chosen yet.
const NO_ROUTE: BuyDialog = BuyDialog {
    stops: Vec::new(),
    engine: 0,
    plan: Vec::new(),
    edit: 0,
    priority: 2,
    train: None,
    swap: false,
    runs: false,
    popup: false,
    beside: false,
    spots: Vec::new(),
    rolled: std::cell::Cell::new((0, 0)),
    listing: droplist::DropList::SHUT,
    picking: None,
    found: Vec::new(),
    fits: None,
    again: f64::INFINITY,
};

impl BuyDialog {
    /// A new train: no stops yet, they are clicked on the map.
    fn empty(game: &Game) -> Self {
        Self { engine: game.usual_engine().unwrap_or(0), ..NO_ROUTE }
    }

    fn new(game: &Game, a: usize, b: usize) -> Self {
        let engine = game.usual_engine().unwrap_or(0);
        let cars = game.default_consist(a, b);
        let plan = vec![smr_game::train::StopPlan { cars, wait_full: false }; 2];
        Self { stops: vec![a, b], engine, plan, ..NO_ROUTE }
    }

    /// The routing screen for train `i` as it runs: its stops, consists, engine and priority.
    fn for_train(game: &Game, i: usize) -> Self {
        let t = &game.trains[i];
        let engine = game.world.engines.iter().position(|e| e.name == t.engine.name).unwrap_or(0);
        let (stops, plan) = t.ordered();
        let plan = if plan.len() == stops.len() {
            plan.to_vec()
        } else {
            vec![smr_game::train::StopPlan { cars: t.cars.iter().map(|c| c.good).collect(), wait_full: false }; stops.len()]
        };
        Self { stops: stops.to_vec(), engine, plan, priority: t.priority, train: Some(i), ..NO_ROUTE }
    }

    /// The hall for another engine of train `i`, the one it has first.
    fn to_swap(game: &Game, i: usize) -> Self {
        let d = Self::for_train(game, i);
        let sale = game.engines_for_sale();
        Self { swap: true, picking: sale.iter().copied().find(|&e| e == d.engine).or(sale.last().copied()), ..d }
    }
}

impl BuyDialog {
    /// The engines the hall goes through.
    fn hall(&self, game: &Game) -> Vec<usize> {
        let sale = game.engines_for_sale();
        let found: Vec<usize> = self.found.iter().copied().filter(|e| sale.contains(e)).collect();
        if found.is_empty() { sale } else { found }
    }

    /// Reckon once what the engines would do on this route when the hall opens.
    fn weigh(&mut self, game: &Game) {
        if self.picking.is_none() {
            (self.fits, self.found) = (None, Vec::new());
        } else if self.fits.is_none() {
            let sale = game.engines_for_sale();
            let fits = game.fits(&self.stops, &self.plan, self.train, &sale).unwrap_or_default();
            self.fits = Some(sale.into_iter().zip(fits).collect());
        }
    }

    /// The route in words, for the list of engines.
    fn about(&self, game: &Game) -> String {
        if self.stops.len() < 2 {
            return "Choose the stations and cars first to see how much each engine would earn.".into();
        }
        let ends: Vec<&str> = self.stops.iter().map(|&s| game.net.stations[s].name.as_str()).collect();
        let ends = ends.join(" - ");
        if self.fits.as_ref().is_none_or(|f| f.is_empty()) {
            return format!("{ends}: not connected by track yet.");
        }
        // the most cars of each good it has at once
        let most = |g: usize| self.plan.iter().map(|p| p.with_good(g)).max().unwrap_or(0);
        let cars: Vec<String> =
            (0..game.world.goods.len()).filter(|&g| most(g) > 0).map(|g| format!("{} {}", most(g), game.world.goods[g].name)).collect();
        if cars.is_empty() { format!("{ends}, with the best cars for each engine") } else { format!("{ends}, cars: {}", cars.join(", ")) }
    }

    /// The next stop; with `on` (Copy Consist Changes to Following Stops) it starts with the previous
    /// stop's consist.
    fn add_stop(&mut self, s: usize, on: bool) {
        if self.stops.last() == Some(&s) || self.stops.len() >= smr_game::train::MAX_STOPS {
            return;
        }
        self.edit = self.stops.len();
        self.stops.push(s);
        let last = self.plan.last().filter(|_| on).cloned().unwrap_or_default();
        self.plan.push(smr_game::train::StopPlan { wait_full: false, ..last });
    }

    /// A handled press must not also submit or close the route.
    fn route_key(&mut self, next: bool, wait: bool, selected: bool, last: bool) -> bool {
        if next {
            if !self.stops.is_empty() {
                self.edit = (self.edit + 1) % self.stops.len();
            }
        } else if wait {
            if let Some(plan) = self.plan.get_mut(self.edit) {
                plan.wait_full = !plan.wait_full;
            }
        } else if last || self.popup && selected {
            self.delete_by_key(selected, last);
        } else {
            return false;
        }
        true
    }

    /// A single press can match both Delete Selected and Remove Last Stop.
    fn delete_by_key(&mut self, selected: bool, last: bool) {
        if self.popup && selected {
            self.drop_stop();
        } else if last && !self.stops.is_empty() {
            let edit = self.edit;
            let popup = self.popup && edit < self.stops.len() - 1;
            self.edit = self.stops.len() - 1;
            self.drop_stop();
            self.edit = edit.min(self.stops.len().saturating_sub(1));
            self.popup = popup;
        }
    }

    /// The open stop goes, with its panel.
    fn drop_stop(&mut self) {
        if self.edit < self.spots.len() {
            self.spots.remove(self.edit);
        }
        if self.edit < self.stops.len() {
            self.stops.remove(self.edit);
            self.plan.remove(self.edit);
        }
        self.edit = self.edit.min(self.stops.len().saturating_sub(1));
        self.popup = false;
    }

    /// Closes the panel of the open stop.
    fn shut(&mut self, game: &Game) {
        self.popup = false;
        routeui::arrange(game, self, None);
    }

    /// One car more of good `g` at the open stop, if it has room; the cars stand in the order of
    /// the goods. With `on` the stops after it get one too, up to the first that is
    /// full or has more of them than this one had.
    fn add_car(&mut self, g: usize, on: bool) -> bool {
        let count = |p: &smr_game::train::StopPlan| p.cars.iter().filter(|&&c| c == g).count();
        let Some(had) = self.plan.get(self.edit).filter(|p| p.cars.len() < 8).map(count) else { return false };
        let add = |p: &mut smr_game::train::StopPlan| p.cars.insert(p.cars.iter().position(|&c| c > g).unwrap_or(p.cars.len()), g);
        add(&mut self.plan[self.edit]);
        self.plan[self.edit + 1..].iter_mut().take_while(|p| on && p.cars.len() < 8 && count(p) <= had).for_each(add);
        true
    }

    /// Car `i` of the open stop goes. With `on` the stops after it lose one of that good too, up to
    /// the first without.
    fn drop_car(&mut self, i: usize, on: bool) {
        let g = self.plan[self.edit].cars.remove(i);
        for p in &mut self.plan[self.edit + 1..] {
            let Some(k) = p.cars.iter().rposition(|&c| on && c == g) else { break };
            p.cars.remove(k);
        }
    }
}

/// "Gentle Uphill" and so on (thresholds 1°, 3°, 9°), with the way or without.
fn grade_word(pitch: f32, with_way: bool) -> String {
    let word = match pitch.abs() {
        a if a < 1.0 => return "No Grade".into(),
        a if a < 3.0 => "Gentle",
        a if a < 9.0 => "Moderate",
        _ => "Steep",
    };
    match with_way {
        false => word.into(),
        true => format!("{word} {}", if pitch > 0.0 { "Uphill" } else { "Downhill" }),
    }
}

/// Keep Playing and Exit, at the right of the strip at the bottom.
fn end_buttons() -> (Rect, Rect) {
    let wide = |s: &str| ui::said(s, 14.0, ui::Face::Bold).ceil() + 18.0;
    let (right, y) = (screen_width() - 104.0, screen_height() - 53.0);
    let cont = Rect::new(right - wide("Keep Playing"), y, wide("Keep Playing"), 26.0);
    (cont, Rect::new(cont.x - wide("Exit") - 4.0, y, wide("Exit"), 26.0))
}

/// Column of Int_Alert_Icons.tga for a ticker line (RailroadTheme_Custom.thm, styles
/// Button_Alert_*: 0 StockPurchase, 1 StockSale, 2 StockBuyout, 3 NewTrain, 4 StuckTrain,
/// 5 Newspaper, 6 CityGrowth, 7 IndustryGrowth, 8 AuctionUpdates, 9 PatentAuctionConclusion,
/// 10 IndustryAuctionConclusion, 11 Chat, 12 GameSaved). Ours: picked by the message text.
fn alert_icon(line: &str) -> usize {
    let has = |s: &str| line.contains(s);
    if has("been saved") {
        return 12;
    }
    if has("ANNOUNCES NEW ENGINE") {
        3
    } else if has("immobile") {
        4
    } else if has(" TAKEOVER") || has("END OF THE LINE FOR") {
        2
    } else if has(" bought 10% ") {
        0
    } else if has(" sold 10% ") {
        1
    } else if has(" has grown to be a ") {
        6
    } else if has(" grew to ") {
        7
    } else if has("Paid ") && has(" exclusivity") {
        9
    } else if has("Winning bid: ") {
        10
    } else {
        5
    }
}

/// The map from straight above, without shadows: ground, the simple water
/// (`TerrainWaterShaderPSLow`), fields, track and cities. On the `small` one track
/// has its owner's colour, on that of the route screen stations stand too. `how`
/// gets what draws it in a view.
fn map_picture<T>(
    small: bool,
    game: &Game,
    terrain: &mut Terrain3d,
    mut models: Option<&mut Models>,
    fields: Option<&smr_game::fields::Fields>,
    shadows: &smr_game::passes::Shadows,
    how: impl FnOnce(&mut dyn FnMut(Mat4, Vec3)) -> T,
) -> T {
    terrain.no_shadows();
    if let Some(m) = models.as_mut() {
        m.cache.no_shadows();
        m.tint = game.net.pieces.iter().map(|p| if small { owner_tint(p.owner) } else { Vec3::ZERO }).collect();
    }
    let picture = how(&mut |view, eye| {
        terrain.draw_ground(view, eye);
        terrain.draw_plain_water(view);
        if let Some(f) = fields {
            f.draw(view, -Vec3::Z, 0.0, None);
        }
        if let Some(m) = models.as_mut() {
            m.cache.set_eye(Some(eye));
            m.draw_rails(view);
            m.draw_tunnels(view);
            m.draw_bridges(view);
            m.draw_cities(view, Some(eye));
            if !small {
                m.cache.draw(m.stands.drawn(None));
            }
        }
    });
    terrain.set_shadows(shadows);
    if let Some(m) = models {
        m.cache.set_shadows(shadows);
    }
    picture
}

/// Whether a model stands near enough to water to be in its pictures.
fn near_water(game: &Game, d: &Drawn) -> bool {
    game.world.near_shore([d.at.w_axis.x, d.at.w_axis.y], smr_game::mirror::NEAR)
}

/// What its owner adds to the colour of track.
fn owner_tint(owner: usize) -> Vec3 {
    let c = ui::owner_color(owner);
    vec3(c.r, c.g, c.b) * 0.5
}

/// The new-engine screen: the locomotive on the turntable of the roundhouse, above
/// it "@MANUFACTURER Announces A New Engine!" and " @TRAIN ", below its top speed (MaxSpeed·10 mph,
/// km/h = round(mph·1.609344 + 0.5)), "Preferred Cargo: …" and price.
fn draw_feature(game: &Game, e: usize, time: f32, models: Option<&mut Models>, tex: &mut ui::UiTex, opts: &options::Options) {
    use ui::Face;
    let eng = &game.world.engines[e];
    let (w, h) = (screen_width(), screen_height());
    match models.and_then(|m| m.roundhouse_view(eng, time)) {
        Some(v) => draw_texture_ex(
            &v,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(w, h)), flip_y: !smr_game::native_metal(), ..Default::default() },
        ),
        None => draw_rectangle(0.0, 0.0, w, h, Color::from_rgba(24, 20, 16, 255)),
    }
    let maker = if eng.manufacturer.is_empty() { eng.name.clone() } else { eng.manufacturer.clone() };
    let mid =
        |t: &str, x: f32, y: f32, size: f32, face: Face| ui::dropped(t, ui::middle(t, size, face, x, 0.0), y, size, face, WHITE, ui::SHADE);
    let lines = [(format!("{maker} Announces A New Engine!"), 22.0, Face::Italic, 43.0), (eng.model_name(), 48.0, Face::Normal, 100.0)];
    let wide = lines.iter().map(|(t, s, f, _)| ui::said(t, *s, *f)).fold(0.0, f32::max) + 198.0;
    ui::plate(tex, Rect::new((w - wide) * 0.5, 0.0, wide, 127.0), true);
    for (t, size, face, y) in &lines {
        mid(t, w * 0.5, *y, *size, *face);
    }
    let speed = smr_game::players::speed(eng.max_speed * 10.0, opts.metric);
    let stats = [speed, format!("Preferred Cargo: {}", eng.preferred_cargo()), money(game.train_price(eng))];
    // the lower plate reaches from side to side
    let low = Rect::new(0.0, h - 73.0, w, 73.0);
    ui::plate(tex, low, false);
    let cell = (w - 48.0) / 3.0;
    for (k, t) in stats.iter().enumerate() {
        mid(t, 24.0 + cell * (k as f32 + 0.5), low.y + 42.0, 22.0, Face::Normal);
    }
}

/// The in-game menu: buttons and their tooltips.
const GAME_MENU: [(&str, &str); 8] = [
    ("Resume Game", "Continue the game you are currently playing."),
    ("Options", "The options screen allows you to change settings in the game."),
    ("Game Rules", "Change the rules of this game, add cash, skip time and more."),
    ("Save Game", "Save the game so you can continue playing it at a later point."),
    ("Load Game", "Load and continue playing a previously saved game."),
    ("Retire", "Retire your position over the railroads and see how you scored!"),
    ("Quit to Main Menu", "Stop playing the current scenario and return to the Railroads! main menu."),
    ("Quit to Desktop", "Close the Railroads! program and return to the desktop where it's boring."),
];

const LOSE: &str = "You will lose all progress in your current game.";

/// Every control, in two columns, over the stopped game. This window is ours, in English only.
fn draw_keys() {
    use ui::Face::Bold;
    let lines: Vec<[String; 2]> = keys::list(keys::MAC).into_iter().map(|l| [keys::now(l), l.1.into()]).collect();
    let split = lines.iter().position(|l| l[1] == "Game").unwrap_or(lines.len() / 2);
    let columns = [&lines[..split], &lines[split..]];
    let rows = columns.iter().map(|c| c.len()).max().unwrap_or(0) as f32;
    let row = (screen_height() - 90.0).min(rows * 24.0) / rows;
    let mut size = (row * 0.75).min(17.0);
    let (w, h) = (1180.0f32.min(screen_width() - 10.0), rows * row + 82.0);
    // room for the longest keys and the longest words of a column
    let room = |column: &[[String; 2]], size: f32| {
        let most =
            |part: usize| column.iter().filter(|l| !l[0].is_empty()).map(|l| ui::typed_width(&l[part], size, Bold)).fold(0.0, f32::max);
        (most(0) + 8.0, most(1) + 12.0)
    };
    while size > 9.0 && columns.iter().map(|c| room(c, size)).map(|r| r.0 + r.1).sum::<f32>() > w - 24.0 {
        size -= 1.0;
    }
    let first = room(columns[0], size);
    let (x, y) = ((screen_width() - w) * 0.5, (screen_height() - h) * 0.5);
    draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.35));
    ui::panel(x, y, w, h);
    ui::caps_label(if keys::MAC { "KEYS (MACOS)" } else { "KEYS" }, x + w * 0.5, y + 28.0, 22.0, GOLD);
    for (i, column) in columns.iter().enumerate() {
        let left = x + 16.0 + i as f32 * (w * 0.5).max(first.0 + first.1);
        let words = left + room(column, size).0;
        for (k, [press, does]) in column.iter().enumerate() {
            let at = y + 56.0 + k as f32 * row;
            if press.is_empty() {
                ui::typed(does, left, at, size + 2.0, Bold, GOLD);
            } else {
                ui::typed(press, left, at, size, Bold, YELLOW);
                ui::typed(does, words, at, size, Bold, WHITE);
            }
        }
    }
    let close = keys::help_footer(keys::bound(KeyCode::Slash, true));
    ui::text(&close, x + 16.0, y + h - 8.0, 14.0, LIGHTGRAY);
}

/// The menu's window, as big as its buttons ask.
fn game_menu_frame() -> Rect {
    ui::centred(
        GAME_MENU.iter().map(|m| ui::push_width(m.0) + 40.0).fold(180.0, f32::max).ceil(),
        28.5 + 32.0 * (GAME_MENU.len() + 1) as f32 - 0.5,
    )
}

fn game_menu_rect(i: usize) -> Rect {
    let r = game_menu_frame();
    Rect::new(r.x + 23.0, r.y + 47.0 + i as f32 * 32.0, r.w - 46.0, 18.0)
}

fn draw_game_menu(train_table: bool, mouse: Vec2) {
    ui::window(game_menu_frame(), "Main Menu");
    for (i, &(title, desc)) in GAME_MENU.iter().enumerate() {
        let (r, on) = (game_menu_rect(i), i != 5 || !train_table);
        ui::button_if(r, title, on, mouse);
        tips::over(r, mouse, tips::says(if on { desc } else { "No retiring in train table mode." }));
    }
}

/// Retirement: over the whole screen the careers in a column, the
/// new one bold, its picture (RRT_Quayle.xml `szImage`), the scores, Exit and Keep Playing.
fn draw_end_screen(game: &Game, tex: &mut ui::UiTex, mouse: Vec2) {
    use reports::{At, INK, put, put_soft};
    use ui::Face;
    let (w, h) = (screen_width(), screen_height());
    let (score, rank) = game.retirement();
    let strip = |tex: &mut ui::UiTex, y: f32, high: f32| {
        reports::skin(
            tex,
            "panel_color_top.tga",
            Rect::new(8.0, y, w - 16.0, high),
            [0.0; 4],
            ui::Fill::Stretch,
            Color::from_rgba(235, 217, 13, 255),
        );
    };
    // what the plates leave free
    let (top, bottom) = (96.0, h - 78.0);
    reports::dark(tex, Rect::new(8.0, 27.0, w - 16.0, h - 35.0));
    strip(tex, 27.0, 69.0);
    strip(tex, bottom, 70.0);
    let side = (w * 320.0 / 1024.0).floor();
    reports::dark(tex, Rect::new(8.0, top, side, bottom - top));
    reports::bevel(tex, Rect::new(18.0 + side, top + 10.0, w - side - 226.0, bottom - top - 20.0));
    let all = &game.world.rank_images;
    let row = (bottom - top) / all.len().max(1) as f32;
    for (k, (name, _)) in all.iter().enumerate() {
        let (x, y) = (16.0 + side * 0.5, top + (k as f32 + 0.5) * row);
        if *name == rank { put_soft(name, x, y, Face::Bold, INK, At::Mid) } else { put(name, x, y, 14.0, Face::Normal, INK, At::Mid) }
    }
    reports::frame(tex, Rect::new(0.0, 0.0, w, h), true);
    let mid = (24.0 + w - 264.0) * 0.5;
    let career = smr_game::lang::tr(&format!("Upon your retirement you embark\non a new career as a {rank}")).into_owned();
    for (k, line) in career.split('\n').enumerate() {
        put(line, mid, 49.0 + 26.0 * k as f32, 22.0, Face::Bold, INK, At::Mid);
    }
    let cell = (w - 208.0) / 3.0;
    let scores = [
        ("Net Worth", game.net_worth_score() as i64),
        ("Objectives", game.objectives_score() as i64),
        ("Prestige", game.players[0].prestige as i64),
    ];
    for (k, (name, n)) in scores.iter().enumerate() {
        put_soft(
            &format!("{name} Score: {}", smr_game::players::grouped(*n)),
            104.0 + cell * (k as f32 + 0.5),
            bottom + 14.0,
            Face::Bold,
            INK,
            At::Mid,
        );
    }
    let (cont, quit) = end_buttons();
    put(
        &format!("Total Score: {}", smr_game::players::grouped(score)),
        (104.0 + quit.x) * 0.5,
        quit.y + 13.0,
        22.0,
        Face::Bold,
        INK,
        At::Mid,
    );
    ui::button(quit, "Exit", mouse);
    if !game.players[0].out {
        ui::button(cont, "Keep Playing", mouse);
    }
    let image = all.iter().find(|r| r.0 == rank).map(|r| r.1.clone());
    if let Some(t) = image.and_then(|i| tex.get(&i)) {
        let (u, v) = (w / 1024.0, h / 768.0);
        draw_texture_ex(
            &t,
            (364.0 * u).floor(),
            (40.0 * v).floor(),
            WHITE,
            DrawTextureParams { dest_size: Some(vec2((384.0 * u).floor(), h)), ..Default::default() },
        );
    }
}

const ERA: &str = "Era";

/// The era introduction (seen live in the original at game start): a framed box centred near
/// the middle of the screen, the era name in the title strip, its szEraDescription below on a
/// dark see-through field and an OK button at the bottom right. It can be moved.
fn era_intro_rects() -> (Rect, Rect) {
    // 600×300 of 1024×768; on a screen smaller than any of the original's as on its least
    let share = |of: f32, all: f32, least: f32| (of * all).floor().max(least.min(all - 20.0));
    let r = hold::moved(ERA, ui::centred(share(600.0 / 1024.0, screen_width(), 468.0), share(300.0 / 768.0, screen_height(), 234.0)));
    (r, Rect::new(r.x + r.w - 73.0, r.y + r.h - 33.0, 58.0, 18.0))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum CustomHit {
    SkinPrev,
    SkinNext,
    LogoPrev,
    LogoNext,
    LogoAll,
    /// Hue across, saturation up.
    Hue,
    Value,
    ColorAll,
    Cancel,
    Apply,
}

/// The Customize Train screen while it is open.
struct Customize {
    train: usize,
    look: smr_game::train::Look,
    hsv: [i32; 3],
    /// Colour control being dragged.
    drag: Option<CustomHit>,
    /// "Apply Logo to All Trains" and "Apply Color to All Trains": switched on until Apply does it.
    all: [bool; 2],
    /// How far away the train is seen from: the wheel moves it 50 a notch, up to 200 or 500.
    away: f32,
    /// Opened from the report of trains, over which it stands.
    report: bool,
    /// Opened with a tool in hand, which is so older than this window.
    tool: bool,
}

impl Customize {
    fn new(train: usize, look: smr_game::train::Look) -> Self {
        Self {
            train,
            look,
            hsv: smr_game::train::rgb_to_hsv(look.color),
            drag: None,
            all: [false; 2],
            away: 250.0,
            report: false,
            tool: false,
        }
    }

    /// A click on a control; true when it closes the screen. `most`: how many skins and logos there are.
    fn press(&mut self, hit: CustomHit, game: &mut Game, most: [u8; 2]) -> bool {
        let [skins, logos] = most;
        let look = &mut self.look;
        match hit {
            CustomHit::SkinPrev => look.skin = (look.skin + skins - 1) % skins,
            CustomHit::SkinNext => look.skin = (look.skin + 1) % skins,
            CustomHit::LogoPrev => look.logo = if look.logo <= 1 { logos } else { look.logo - 1 },
            CustomHit::LogoNext => look.logo = if look.logo >= logos { 1 } else { look.logo + 1 },
            CustomHit::Hue | CustomHit::Value => self.drag = Some(hit),
            CustomHit::LogoAll => self.all[0] ^= true,
            CustomHit::ColorAll => self.all[1] ^= true,
            CustomHit::Apply => {
                game.paint_train(self.train, *look, self.all);
                return true;
            }
            CustomHit::Cancel => return true,
        }
        false
    }

    /// Which arrows move the mark on `hit`; at the end they go on to the next control.
    fn arrows(&self, hit: CustomHit) -> [bool; 4] {
        let [hue, sat, val] = self.hsv;
        match hit {
            CustomHit::Hue => [hue > 0, hue < 359, sat < 255, sat > 0],
            CustomHit::Value => [false, false, val < 255, val > 0],
            _ => [false; 4],
        }
    }

    /// The arrows in the colour and in its brightness.
    fn keys(&mut self) {
        let Some(hit) = customize_rects().1.iter().find(|h| focus::on(h.0)).map(|h| h.1) else { return };
        let keys = [KeyCode::Left, KeyCode::Right, KeyCode::Up, KeyCode::Down];
        let its = self.arrows(hit);
        let Some(k) = (0..4).find(|&k| its[k] && field::struck(keys[k])) else { return };
        let (i, most, step) = if hit == CustomHit::Value {
            (2, 255, 4)
        } else if k < 2 {
            (0, 359, 6)
        } else {
            (1, 255, 6)
        };
        self.hsv[i] = (self.hsv[i] + if k == 1 || k == 2 { step } else { -step }).clamp(0, most);
        self.look.color = smr_game::train::hsv_to_rgb(self.hsv);
    }

    /// Drag the held colour control to `m`.
    fn drag_to(&mut self, m: Vec2) {
        let Some(d) = self.drag else { return };
        let b = customize_rects().1.iter().find(|h| h.1 == d).unwrap().0;
        let (x, y) = (((m.x - b.x) / b.w).clamp(0.0, 1.0), 1.0 - ((m.y - b.y) / b.h).clamp(0.0, 1.0));
        if d == CustomHit::Hue {
            (self.hsv[0], self.hsv[1]) = ((x * 359.0).round() as i32, (y * 255.0).round() as i32);
        } else {
            self.hsv[2] = (y * 255.0).round() as i32;
        }
        self.look.color = smr_game::train::hsv_to_rgb(self.hsv);
    }
}

fn custom_label(hit: CustomHit) -> &'static str {
    match hit {
        CustomHit::Hue | CustomHit::Value => "",
        CustomHit::SkinPrev => "Previous Skin",
        CustomHit::SkinNext => "Next Skin",
        CustomHit::LogoPrev => "Previous Logo",
        CustomHit::LogoNext => "Next Logo",
        CustomHit::LogoAll => "Apply Logo to All Trains",
        CustomHit::ColorAll => "Apply Color to All Trains",
        CustomHit::Cancel => "Cancel",
        CustomHit::Apply => "Apply",
    }
}

/// The Customize Train screen (builder): 3D view, "Previous Skin / Train Skin / Next
/// Skin", "Previous Logo / Train Logo / Next Logo", "Apply Logo to All Trains", "Train Color"
/// (hue-saturation field and value bar), "Apply Color to All Trains", Cancel, Apply. The controls
/// are the original's, their placement ours (its sizers were not evaluated).
fn customize_rects() -> (Rect, [(Rect, CustomHit); 10]) {
    let r = hold::moved(
        "Customize Train",
        Rect::new(((screen_width() - 612.0) * 0.5).floor(), ((screen_height() - 554.0) * 0.5).floor(), 612.0, 554.0),
    );
    let b = |x: f32, y: f32, w: f32, h: f32| Rect::new(r.x + x, r.y + y, w, h);
    // wider on both sides where a language needs more
    let button = |x: f32, y: f32, w: f32, hit: CustomHit| {
        let more = ((ui::said(custom_label(hit), 14.0, ui::Face::Bold) + 8.0 - w) * 0.5).ceil().max(0.0);
        (b(x - more, y, w + more * 2.0, 18.0), hit)
    };
    (
        r,
        [
            button(56.0, 256.0, 160.0, CustomHit::SkinPrev),
            button(396.0, 256.0, 160.0, CustomHit::SkinNext),
            button(20.0, 440.0, 98.0, CustomHit::LogoPrev),
            button(198.0, 440.0, 98.0, CustomHit::LogoNext),
            (b(26.0, 474.0, 264.0, 18.0), CustomHit::LogoAll),
            (b(322.0, 309.0, 232.0, 118.0), CustomHit::Hue),
            (b(566.0, 309.0, 20.0, 118.0), CustomHit::Value),
            (b(322.0, 474.0, 264.0, 18.0), CustomHit::ColorAll),
            (b(18.0, 518.0, 280.0, 18.0), CustomHit::Cancel),
            (b(314.0, 518.0, 280.0, 18.0), CustomHit::Apply),
        ],
    )
}

fn draw_customize(game: &Game, c: &Customize, mouse: Vec2, tex: &mut ui::UiTex, models: Option<&mut Models>) {
    use smr_game::train::hsv_to_rgb;
    let look = c.look;
    let t = &game.trains[c.train];
    let (r, hits) = customize_rects();
    ui::window(r, &t.engine.model_name());
    // frames: the preview with the skin row, below it the logo and the colour side by side
    for (x, y, w, h) in [(14.0, 38.0, 584.0, 251.0), (14.0, 297.0, 288.0, 208.0), (310.0, 297.0, 288.0, 208.0)] {
        draw_rectangle(r.x + x, r.y + y, w, h, Color::new(0.0, 0.0, 0.0, 0.25));
        draw_rectangle_lines(r.x + x, r.y + y, w, h, 2.0, Color::from_rgba(110, 108, 102, 255));
    }
    let view = Rect::new(r.x + 50.0, r.y + 48.0, 512.0, 195.0);
    if let Some(v) = models.and_then(|m| m.train_view(&t.engine, look, get_time() as f32, c.away)) {
        // the original shows the rows from 2/7 to 2/3 of the rendered picture
        let (w, h) = (v.width(), v.height());
        let (top, rows) = (h * 2.0 / 7.0, h * (2.0 / 3.0 - 2.0 / 7.0));
        draw_texture_ex(
            &v,
            view.x,
            view.y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(view.w, view.h)),
                source: Some(Rect::new(0.0, if smr_game::native_metal() { top } else { h - top - rows }, w, rows)),
                flip_y: !smr_game::native_metal(),
                ..Default::default()
            },
        );
    }
    let label = |s: &str, x: f32, y: f32| ui::bright(s, ui::middle(s, 14.0, ui::Face::Bold, x, 0.0), y);
    label("Train Skin", r.x + 306.0, r.y + 270.0);
    label("Train Logo", r.x + 158.0, r.y + 454.0);
    label("Train Color", r.x + 454.0, r.y + 454.0);
    if let Some(l) = tex.get(&format!("train_decal_{}.dds", look.logo)) {
        draw_texture_ex(
            &l,
            r.x + 97.0,
            r.y + 305.0,
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(122.0, 122.0)), ..Default::default() },
        );
    }
    let [hue, sat, val] = c.hsv;
    for (b, h) in hits {
        hold::control(b);
        focus::add(b, focus::Kind::Own(c.arrows(h)));
        match h {
            CustomHit::Hue => {
                let (nx, ny) = (54, 30);
                let (cw, ch) = (b.w / nx as f32, b.h / ny as f32);
                for ix in 0..nx {
                    for iy in 0..ny {
                        let [cr, cg, cb] = hsv_to_rgb([ix * 360 / nx, 255 - iy * 255 / (ny - 1), 255]);
                        draw_rectangle(b.x + ix as f32 * cw, b.y + iy as f32 * ch, cw + 0.5, ch + 0.5, Color::from_rgba(cr, cg, cb, 255));
                    }
                }
                let (x, y) = (b.x + hue as f32 / 359.0 * b.w, b.y + (255 - sat) as f32 / 255.0 * b.h);
                draw_circle_lines(x, y, 5.0, 2.0, BLACK);
                draw_circle_lines(x, y, 4.0, 1.0, WHITE);
                continue;
            }
            CustomHit::Value => {
                for iy in 0..61 {
                    let [cr, cg, cb] = hsv_to_rgb([hue, sat, 255 - iy * 255 / 60]);
                    draw_rectangle(b.x, b.y + iy as f32 * 2.0, b.w, 2.0, Color::from_rgba(cr, cg, cb, 255));
                }
                draw_rectangle_lines(b.x - 2.0, b.y + (255 - val) as f32 / 255.0 * b.h - 2.0, b.w + 4.0, 5.0, 2.0, WHITE);
                continue;
            }
            _ => {}
        }
        ui::toggle(b, custom_label(h), h == CustomHit::LogoAll && c.all[0] || h == CustomHit::ColorAll && c.all[1], mouse);
    }
    focus::shy();
}

/// The question after a buyout: a 400×200 field in a window whose corner stands at
/// 312/1024 and 100/768 of the screen, Liquidate at the left under the text, Merge at the right.
fn buyout_rects(game: &Game, bought: usize) -> (Rect, String, Rect, Rect) {
    let r = Rect::new((screen_width() * 312.0 / 1024.0).floor(), (screen_height() * 100.0 / 768.0).floor(), 448.0, 248.0);
    let text = format!(
        "You have gained control of {}'s railroad.  Would you like to liquidate the railroad and receive {}, or merge this railroad into your existing operation?",
        game.players[bought].name,
        money(game.liquidation_value(bought))
    );
    let rows = reports::wrap(&text, 396.0, reports::S, ui::Face::Bold).len() as f32;
    let y = r.y + 49.0 + rows * 18.0;
    let wide = |s: &str, least: f32| (ui::said(s, 14.0, ui::Face::Bold) + 12.0).max(least);
    let merge = wide("Merge", 52.0);
    (r, text, Rect::new(r.x + 14.0, y, wide("Liquidate", 78.0), 18.0), Rect::new(r.x + 408.0 - merge, y, merge, 18.0))
}

fn draw_buyout(game: &Game, bought: usize, mouse: Vec2) {
    let (r, text, scrap, merge) = buyout_rects(game, bought);
    ui::window(r, "");
    ui::message(&text, r.x + 13.0, r.y + 49.0, 396.0);
    ui::button(scrap, "Liquidate", mouse);
    ui::button(merge, "Merge", mouse);
}

/// What is asked when a route is confirmed.
enum RouteAsk {
    /// The goods nobody on it pays for (since 1.1).
    Unsold(String),
    /// "Transfer Train": the train cannot get there by track, and what moving it costs.
    Transfer(i64),
}

/// The questions of the routing screen: a 384×256 dialog centred
/// on the screen, its words at the top.
fn route_ask_rects() -> (Rect, Rect, Rect) {
    let r = hold::moved("Transfer Train", ui::centred(384.0, 256.0));
    let y = r.y + r.h - 33.0;
    (r, Rect::new(r.x + r.w - 137.0, y, 58.0, 18.0), Rect::new(r.x + r.w - 73.0, y, 58.0, 18.0))
}

fn draw_route_ask(ask: &RouteAsk, mouse: Vec2) {
    let (r, yes, no) = route_ask_rects();
    let (title, body) = match ask {
        RouteAsk::Unsold(goods) => (
            "",
            format!(
                "The following goods are being picked up on your route but are not being delivered: {goods}\n\nThis route may lose money. Are you sure you want to create this route?"
            ),
        ),
        RouteAsk::Transfer(cost) => {
            let pay = if *cost < 1 { String::new() } else { format!("pay {} to ", money(*cost)) };
            (
                "Transfer Train",
                format!(
                    "There are no tracks that this train can safely use to get to that route.  Would you like to {pay}transfer this train to that new route?"
                ),
            )
        }
    };
    ui::window(r, title);
    ui::message(&body, r.x + 13.0, r.y + 49.0, r.w - 26.0);
    ui::button(yes, "Yes", mouse);
    ui::button(no, "No", mouse);
}

fn draw_era_intro(era: &smr_game::goals::Era, mouse: Vec2) {
    let (r, ok) = era_intro_rects();
    ui::window(r, &era.name);
    ui::message(&era.description, r.x + 13.0, r.y + 49.0, r.w - 26.0);
    ui::button(ok, "OK", mouse);
}

/// Why it could not be done, or nothing when it was.
fn refusal<T>(r: anyhow::Result<T>) -> String {
    r.err().map(|e| e.to_string()).unwrap_or_default()
}

/// The panel of a city or an industry that is chosen: your station there if you have one, else its
/// own; an industry in a city always has its own. The station, or else the place.
fn panel_of(game: &Game, p: usize) -> (Option<usize>, Option<usize>) {
    let yours = |&s: &usize| game.net.stations[s].owner == 0 && game.station_producers(s).contains(&p);
    let station = (0..game.net.stations.len()).find(yours).filter(|_| !game.producers[p].in_city);
    (station, Some(p).filter(|_| station.is_none()))
}

/// Sell the track piece `p`, or say over its end why not; whether it is sold.
fn sell_track(game: &mut Game, p: usize, texts: &mut Vec<(Vec3, String, bool, f64)>) -> bool {
    let piece = &game.net.pieces[p];
    let (at, mine) = (v3(piece.curve.point(1.0)), piece.owner == 0);
    let sold = game.delete_track(p).is_ok();
    if !sold {
        let why = if mine { "Can't delete this piece of track." } else { "Not yours to delete!" };
        texts.push((at, why.into(), false, get_time()));
    }
    sold
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wherever the mouse is, also far beside its window, it points at land that is drawn or at nothing;
    /// in a minimised window, one dot large, always at nothing.
    #[test]
    #[ignore = "needs the original game"]
    fn the_mouse_points_at_drawn_land_only() {
        let install = world::install_dir();
        if !install.exists() {
            return;
        }
        for size in [0, 2] {
            the_mouse_points_at_drawn_land_of(&World::load_layout(&install, "US_East", Layout { size, ..Layout::default() }).unwrap());
        }
    }

    fn the_mouse_points_at_drawn_land_of(world: &World) {
        let half = world.map_half();
        // fifty cells of land are drawn beyond the edges
        let edge = -world.grid_to_world([0.0, 0.0])[0] + 50.0 * 64.0;
        let (mut land, mut none) = (0, 0);
        for size in [vec2(1280.0, 800.0), vec2(3420.0, 2138.0), vec2(700.0, 1600.0), Vec2::ONE] {
            for k in 0..60 {
                let turn = k as f32 * 2.399;
                let at = vec2(turn.cos(), turn.sin()) * half * (k as f32 / 30.0).min(1.4);
                let mut cam = Cam {
                    target: at.clamp(Vec2::splat(-half), Vec2::splat(half)).extend(LOOK_Z),
                    dist: DIST[k % 2],
                    yaw: k as f32,
                    manual_pitch: false,
                    pitch: 0.0,
                    goal: (Vec2::ZERO, DIST[0], 1.0),
                    free: false,
                    floor: f32::MIN,
                };
                cam.pitch = camera_pitch(cam.dist);
                let fov = (22.5f32.to_radians().tan() * (size.y / size.x).atan().sin()).atan() * 2.0;
                let m = Mat4::perspective_rh_gl(fov, size.x / size.y, 100.0, 150_000.0) * Mat4::look_at_rh(cam.eye(), cam.target, Vec3::Z);
                for i in 0..200 {
                    let mouse = vec2((i % 20) as f32 - 5.0, (i / 20) as f32 - 3.0) * vec2(300.0, 311.0) + vec2(26.0, 11.0);
                    let hit = pointed_ground(world, mouse_ray(&m, mouse, size), size);
                    if let Some(p) = hit {
                        assert!(size != Vec2::ONE && p.x.abs().max(p.y.abs()) <= edge, "{p} {mouse} {size}");
                        land += 1;
                    } else {
                        // within a window of usual shape there is land everywhere
                        assert!(
                            size.y > size.x || size == Vec2::ONE || mouse.cmplt(Vec2::ZERO).any() || mouse.cmpgt(size).any(),
                            "{mouse} {size} {at}"
                        );
                        none += 1;
                    }
                }
            }
        }
        assert!(land > 10_000 && none > 12_000, "{land} {none}");
    }

    /// Close to a train the map's own camera stays at its least distance, turned as it was.
    #[test]
    #[ignore = "needs the original game"]
    fn a_locked_camera_goes_nearer_than_the_maps() {
        let install = world::install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let mut main = Cam {
            target: Vec3::ZERO,
            dist: 8000.0,
            yaw: 1.0,
            pitch: 0.5,
            manual_pitch: false,
            goal: (Vec2::ZERO, 8000.0, 1.0),
            free: false,
            floor: f32::MIN,
        };
        let mut ride = Cam { dist: RIDE_START, goal: (Vec2::ZERO, RIDE_DIST[0], PI / 2.0), ..main };
        let train = vec3(300.0, 200.0, 900.0);
        ride.ride(train, &mut main, &world, 0.25);
        assert_eq!((ride.target, ride.dist, main.dist), (train, 3250.0, DIST[0]));
        (0..40).for_each(|_| ride.ride(train, &mut main, &world, 0.25));
        assert!((ride.dist - RIDE_DIST[0]).abs() < 0.1);
        assert_eq!((main.target, main.goal), (train, (train.truncate(), DIST[0], 1.0)));
        assert!(ride.floor > OVER_GROUND);
    }

    #[test]
    fn free_camera_starts_at_the_visible_eye_and_turns_in_place() {
        let cam = Cam {
            target: Vec3::ZERO,
            dist: 8000.0,
            yaw: 1.0,
            pitch: 0.5,
            manual_pitch: false,
            goal: (Vec2::ZERO, 8000.0, 1.0),
            free: false,
            floor: 4500.0,
        };
        let mut flight = cam.for_flight();
        let eye = cam.eye().truncate().extend(cam.floor);
        assert!(flight.eye().distance(eye) < 0.01);
        flight.fly(Vec2::ZERO, vec2(300.0, 200.0), false, 1.0, 20_000.0);
        assert!(flight.eye().distance(eye) < 0.01);
        flight.face_north_in_place();
        assert!(flight.eye().distance(eye) < 0.01);
        assert!(flight.forward2().distance(Vec2::Y) < 0.00001);
        assert_eq!((cam.target, cam.dist), (Vec3::ZERO, 8000.0));
    }

    #[test]
    fn free_camera_stays_inside_the_map_and_can_fly_back() {
        let mut flight = Cam {
            target: vec3(500.0, 0.0, 1000.0),
            dist: 500.0,
            yaw: 0.0,
            pitch: 0.0,
            manual_pitch: false,
            goal: (Vec2::ZERO, 500.0, 0.0),
            free: true,
            floor: f32::MIN,
        };
        flight.fly(Vec2::Y, Vec2::ZERO, true, 1.0, 1000.0);
        assert_eq!(flight.eye(), vec3(1000.0, 0.0, 1000.0));
        flight.fly(-Vec2::Y, Vec2::ZERO, false, 1.0, 1000.0);
        assert_eq!(flight.eye(), vec3(800.0, 0.0, 1000.0));
    }

    #[test]
    fn farther_out_the_camera_looks_down_on_the_map() {
        let deg = |d: f32| camera_pitch(d).to_degrees();
        assert!((deg(DIST[1]) - 35.0).abs() < 1e-3 && (deg(4.0 * DIST[1]) - 62.0).abs() < 1e-3 && deg(1e6) < 62.1);
        // without a jump where the original ends
        for d in (4250..60_000).step_by(50) {
            assert!((0.0..0.2).contains(&(deg(d as f32 + 50.0) - deg(d as f32) + 0.01)), "{d}");
        }
        assert_eq!([0, 1].map(|k| farthest(k, 13_000.0)), [DIST[1], 2.0 * DIST[1]]);
        assert!(farthest(2, 13_000.0) > 50_000.0 && farthest(2, 26_000.0) > 100_000.0);
        assert_eq!([beyond(6000.0), beyond(DIST[1]), beyond(3.0 * DIST[1])], [0.0, 0.0, 2.0]);
    }

    #[test]
    fn camera_keys_combine_and_opposites_cancel() {
        use KeyCode::*;
        let input = |keys: &[KeyCode]| {
            camera_input(|id| keys.contains(&keys::CAMERA_KEYS[keys::CAMERA_IDS.iter().position(|&k| k == id).unwrap()]))
        };
        assert_eq!(input(&[W, D, E, R, X]), (Vec2::ONE, 1.0, 1.0, 1.0));
        assert_eq!(input(&[S, A, Q, F, Z]), (-Vec2::ONE, -1.0, -1.0, -1.0));
        assert_eq!(input(&[W, A, S, D, Q, E, R, F, Z, X]), (Vec2::ZERO, 0.0, 0.0, 0.0));
    }

    #[test]
    fn north_cancels_rotation_without_recentering_or_changing_tilt() {
        let mut cam = Cam {
            target: Vec3::X,
            dist: START_DIST,
            yaw: 0.0,
            pitch: 0.5,
            manual_pitch: false,
            goal: (Vec2::Y, DIST[0], 1.0),
            free: false,
            floor: f32::MIN,
        };
        cam.tilt(10.0);
        assert_eq!(cam.pitch, 85f32.to_radians());
        cam.north();
        assert!(cam.forward2().distance(Vec2::Y) < 0.00001);
        assert_eq!(cam.goal, (Vec2::Y, DIST[0], PI / 2.0));
        assert_eq!((cam.target, cam.dist, cam.pitch), (Vec3::X, START_DIST, 85f32.to_radians()));
        cam.tilt(-10.0);
        assert_eq!(cam.pitch, 12f32.to_radians());
        cam.see(None);
        assert!(!cam.manual_pitch);
        assert_eq!(cam.pitch, camera_pitch(cam.dist));
    }

    #[test]
    fn route_bindings_consume_delete_and_enter() {
        let mut d = NO_ROUTE;
        for i in 0..3 {
            d.add_stop(i, false);
        }
        (d.edit, d.popup) = (0, true);
        assert!(d.route_key(true, false, true, false));
        assert_eq!((d.edit, d.stops.as_slice(), d.plan.len()), (1, &[0, 1, 2][..], 3));
        assert!(d.route_key(false, true, true, false));
        assert!(d.plan[1].wait_full);
        let submit = !d.route_key(false, false, false, true) && d.stops.len() > 1;
        assert!(!submit);
        assert_eq!(d.stops, [0, 1]);
        assert_eq!(d.plan.len(), 2);
        assert!(!d.route_key(false, false, false, false));
    }

    #[test]
    fn one_route_shortcut_removes_at_most_one_stop() {
        for (popup, selected, last, expected) in [
            (true, true, true, vec![1, 2]),
            (true, true, false, vec![1, 2]),
            (false, true, true, vec![0, 1]),
            (false, true, false, vec![0, 1, 2]),
            (true, false, true, vec![0, 1]),
        ] {
            let mut d = NO_ROUTE;
            for i in 0..3 {
                d.add_stop(i, false);
            }
            (d.edit, d.popup) = (0, popup);
            d.delete_by_key(selected, last);
            assert_eq!(d.stops, expected);
            assert_eq!(d.plan.len(), d.stops.len());
        }
    }

    #[test]
    fn a_changed_consist_goes_on_to_the_stops_after_it() {
        let mut d = NO_ROUTE;
        d.add_stop(0, true);
        assert!(d.add_car(5, true));
        // a new stop starts with the cars of the one before, or empty when nothing is copied
        d.add_stop(1, true);
        d.add_stop(0, true);
        d.add_stop(2, false);
        let cars = |d: &BuyDialog| d.plan.iter().map(|p| p.cars.clone()).collect::<Vec<_>>();
        assert_eq!(cars(&d), [vec![5], vec![5], vec![5], vec![]]);
        // a car more: from the open stop on
        d.edit = 1;
        d.add_car(7, true);
        assert_eq!(cars(&d), [vec![5], vec![5, 7], vec![5, 7], vec![7]]);
        d.add_car(5, false);
        assert_eq!(cars(&d), [vec![5], vec![5, 5, 7], vec![5, 7], vec![7]]);
        // the next one has fewer of them, the last none: they get one all the same; a stop with more ends it
        d.edit = 0;
        d.add_car(7, true);
        assert_eq!(cars(&d), [vec![5, 7], vec![5, 5, 7], vec![5, 7], vec![7]]);
        // a car less, up to the first stop without
        d.edit = 1;
        d.drop_car(0, true);
        assert_eq!(cars(&d), [vec![5, 7], vec![5, 7], vec![7], vec![7]]);
        d.drop_car(0, true);
        assert_eq!(cars(&d), [vec![5, 7], vec![7], vec![7], vec![7]]);
        d.drop_car(0, false);
        assert_eq!(cars(&d), [vec![5, 7], vec![], vec![7], vec![7]]);
        // no more than eight, and a full stop lets nothing past
        d.plan[1].cars = vec![1; 8];
        assert!(!d.add_car(1, true));
        d.edit = 0;
        assert!(d.add_car(9, true));
        assert_eq!(cars(&d), [vec![5, 7, 9], vec![1; 8], vec![7], vec![7]]);
    }
}
