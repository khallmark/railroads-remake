//! Touch is resolved before the shared HUD gets its click. A drag, pinch or
//! interrupted touch never produces a click, even if fingers lift in separate frames.
use super::{Cam, Tool};
use macroquad::miniquad::{EventHandler, TouchPhase, window};
use macroquad::prelude::*;
use std::cell::RefCell;

#[derive(Default, Clone, Copy)]
struct Motion {
    pan: Vec2,
    turn: f32,
    zoom: f32,
    tilt: f32,
    pivot: Vec2,
    aim: Option<Vec2>,
    tap: Option<Vec2>,
}

#[derive(Default)]
struct Gesture {
    fingers: Vec<(u64, Vec2)>,
    start: Vec2,
    multi: bool,
    dragged: bool,
    building: bool,
    motion: Motion,
}

impl Gesture {
    fn event(&mut self, phase: TouchPhase, id: u64, at: Vec2) {
        if phase == TouchPhase::Started {
            if self.fingers.is_empty() {
                self.start = at;
                self.multi = false;
                self.dragged = false;
            } else {
                self.multi = true;
            }
            self.fingers.push((id, at));
            return;
        }
        if phase == TouchPhase::Cancelled {
            self.fingers.clear();
            self.motion = Motion::default();
            return;
        }
        let Some(i) = self.fingers.iter().position(|f| f.0 == id) else { return };
        let old = self.fingers[i].1;
        self.fingers[i].1 = at;
        self.dragged |= at.distance(self.start) > 8.0;
        if self.fingers.len() == 2 {
            let other = self.fingers[1 - i].1;
            let (before, after) = (old - other, at - other);
            if before.length().min(after.length()) > 16.0 {
                self.motion.zoom += (after.length() / before.length()).ln();
                self.motion.turn += before.angle_between(after);
                self.motion.pivot = (other + at) * 0.5;
            }
            if self.building {
                self.motion.pan += (at - old) * 0.5;
            } else {
                self.motion.tilt += (at.y - old.y) * 0.5;
            }
        } else if !self.multi && self.dragged {
            if self.building {
                self.motion.aim = Some(at - vec2(0., 55.));
            } else {
                self.motion.pan += at - old;
            }
        }
        if phase == TouchPhase::Ended {
            if !self.multi && !self.dragged {
                self.motion.tap = Some(at);
            }
            self.fingers.remove(i);
        }
    }
}

impl EventHandler for Gesture {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn touch_event(&mut self, phase: TouchPhase, id: u64, x: f32, y: f32) {
        self.event(phase, id, vec2(x, y) / window::native_dpi_scale());
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Key(KeyCode),
    Build,
    North,
}

#[derive(Default)]
struct Touch {
    subscriber: usize,
    gesture: Gesture,
    buttons: Vec<(Rect, Action)>,
    pointer: Vec2,
    click: bool,
    command: Option<Action>,
    tilt: Option<f32>,
    pin: Option<Vec3>,
    mode: Option<Tool>,
    aimed: bool,
    saved: bool,
}

thread_local! { static INPUT: RefCell<Touch> = RefCell::new(Touch::default()); }

pub fn start() {
    macroquad::input::simulate_mouse_with_touch(false);
    INPUT.with_borrow_mut(|s| s.subscriber = macroquad::input::utils::register_input_subscriber());
}

pub fn next() {
    INPUT.with_borrow_mut(|s| {
        s.gesture.motion = Motion::default();
        macroquad::input::utils::repeat_all_miniquad_input(&mut s.gesture, s.subscriber);
        let m = s.gesture.motion;
        let k = window::native_dpi_scale() / window::dpi_scale();
        if m.tap.is_some() || m.aim.is_some() {
            s.saved = false;
        }
        s.command = None;
        s.click = false;
        s.aimed = false;
        if let Some(p) = m.tap.map(|p| p * k) {
            s.command = s.buttons.iter().find(|(r, _)| r.contains(p)).map(|b| b.1);
            if s.command.is_none() {
                s.pointer = p;
                s.click = true;
            }
        } else if let Some(p) = m.aim {
            s.pointer = p * k;
            s.aimed = true;
        }
        s.buttons.clear();
        s.gesture.building = false;
    });
}

pub fn pointer() -> (f32, f32) {
    INPUT.with_borrow(|s| s.pointer.into())
}
pub fn click() -> bool {
    INPUT.with_borrow(|s| s.click)
}
pub fn key(k: KeyCode) -> bool {
    INPUT.with_borrow(|s| s.command == Some(Action::Key(k)))
}

pub fn camera(cam: &mut Cam, limit: f32, half: f32) {
    INPUT.with_borrow_mut(|s| {
        let m = s.gesture.motion;
        let k = window::native_dpi_scale() / window::dpi_scale();
        let size = vec2(screen_width(), screen_height());
        let anchor = |cam: &Cam, p: Vec2| {
            let (a, d) = super::mouse_ray(&cam.camera().matrix(), p, size);
            (d.z < -0.05).then(|| (a + d * ((cam.target.z - a.z) / d.z)).truncate())
        };
        let pivot = if m.pivot == Vec2::ZERO { size * 0.5 } else { m.pivot * k };
        let before = anchor(cam, pivot - m.pan * k);
        if s.command == Some(Action::North) {
            cam.yaw = std::f32::consts::FRAC_PI_2;
            cam.goal.2 = cam.yaw;
            s.tilt = None;
            return;
        }
        if m.tilt != 0. {
            s.tilt = Some((s.tilt.unwrap_or(cam.pitch) + m.tilt * 0.004).clamp(0.3, 1.45));
        }
        if let Some(pitch) = s.tilt {
            cam.pitch = pitch;
        }
        if m.zoom != 0. {
            cam.dist = (cam.dist * (-m.zoom).exp()).clamp(super::DIST[0], limit.max(17100.0));
            cam.goal.1 = cam.dist;
        }
        if m.turn != 0. {
            cam.turn(m.turn);
        }
        if (m.pan != Vec2::ZERO || m.zoom != 0. || m.turn != 0.)
            && let (Some(a), Some(b)) = (before, anchor(cam, pivot))
        {
            cam.goal.0 = (cam.target.truncate() + a - b).clamp(Vec2::splat(-half), Vec2::splat(half));
            cam.target = cam.goal.0.extend(cam.target.z);
        }
    });
}

// Pin to world coordinates so moving the camera cannot retarget a pending purchase.
pub fn placement(tool: Tool, hit: Option<Vec3>, picked: bool, on_map: bool) -> (Option<[f32; 2]>, bool) {
    INPUT.with_borrow_mut(|s| {
        if s.mode != Some(tool) || !on_map {
            s.mode = Some(tool);
            s.pin = None;
        }
        if on_map && (picked || s.aimed) {
            s.pin = hit;
        }
        (s.pin.map(|p| [p.x, p.y]), on_map && s.pin.is_some() && s.command == Some(Action::Build))
    })
}

fn controls(tool: Tool) -> &'static [(&'static str, Action)] {
    use Action::*;
    use KeyCode::*;
    match tool {
        Tool::Station => &[("Cancel", Key(Escape)), ("Rotate", Key(E)), ("Build", Build)],
        Tool::Signal => &[("Cancel", Key(Escape)), ("Place", Build)],
        Tool::Track(None) => &[("Cancel", Key(Escape)), ("Next end", Key(X))],
        Tool::Parallel(_) => &[("Cancel", Key(Escape)), ("Build", Build)],
        Tool::Look => &[
            ("Station", Key(Key1)),
            ("Track", Key(T)),
            ("Train", Key(Key3)),
            ("North", North),
            ("Pause", Key(P)),
            ("Speed", Key(G)),
            ("Save", Key(F9)),
            ("Load", Key(F12)),
        ],
        _ => &[("Cancel", Key(Escape)), ("Lower", Key(Minus)), ("Ground", Key(Enter)), ("Raise", Key(Equal)), ("Build", Build)],
    }
}

/// Keep Super's city labels clear of the touch controls at every window width.
pub fn toolbar_bounds(tool: Tool) -> Rect {
    let count = controls(tool).len();
    let width = screen_width().min(count as f32 * 92.);
    Rect::new((screen_width() - width) * 0.5, 42., width, 50.)
}

pub fn bar(tool: Tool, matrix: &Mat4, paused: bool) {
    use Action::*;
    use KeyCode::*;
    INPUT.with_borrow_mut(|s| {
        let building = matches!(
            tool,
            Tool::Station | Tool::Parallel(_) | Tool::Track(Some(_)) | Tool::TrackFree(_) | Tool::TrackCut(..) | Tool::Signal
        );
        s.gesture.building = building;
        if s.mode != Some(tool) {
            s.pin = None;
        }
        let controls = controls(tool);
        if building && let Some(at) = s.pin.and_then(|p| super::project(matrix, p)) {
            draw_circle_lines(at.x, at.y, 16., 3., WHITE);
            draw_circle_lines(at.x, at.y, 18., 1., BLACK);
            draw_circle(at.x, at.y, 3., GOLD);
        }
        let bar = toolbar_bounds(tool);
        let step = bar.w / controls.len() as f32;
        for (i, &(label, act)) in controls.iter().enumerate() {
            let r = Rect::new(bar.x + step * i as f32, bar.y, step - 2., bar.h);
            let label = if paused && act == Key(P) { "Play" } else { label };
            let enabled = act != Build || s.pin.is_some();
            crate::ui::push(r, label, 18., crate::ui::Face::Bold, enabled, Vec2::NEG_ONE);
            s.buttons.push((r, act));
        }
    })
}

pub fn suggest_route(game: &super::Game) -> Option<super::BuyDialog> {
    let mut stations = game.net.stations.iter().enumerate().filter_map(|(i, s)| (s.owner == 0).then_some(i));
    let (a, b) = (stations.next()?, stations.next()?);
    if stations.next().is_some() || game.net.route(a, b).is_none() {
        return None;
    }
    let mut d = super::BuyDialog::new(game, a, b);
    crate::routeui::arrange(game, &mut d, None);
    Some(d)
}

pub fn route_buttons(stops: usize) {
    let title = format!("Buy train · {stops} stops");
    let r = Rect::new(22., screen_height() - 80., 202., 52.);
    crate::ui::push(r, &title, 18., crate::ui::Face::Bold, true, Vec2::NEG_ONE);
    INPUT.with_borrow_mut(|s| s.buttons.push((r, Action::Key(KeyCode::Enter))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use TouchPhase::*;
    #[test]
    fn one_lift_does_not_end_both_touches_or_make_a_purchase() {
        let mut g = Gesture::default();
        for (phase, id, x) in [(Started, 1, 0.), (Started, 2, 100.), (Moved, 2, 150.), (Ended, 2, 150.), (Ended, 1, 0.)] {
            g.event(phase, id, vec2(x, 0.));
        }
        assert!(g.motion.zoom > 0.3 && g.motion.tap.is_none());
        assert!(g.fingers.is_empty());
    }
    #[test]
    fn moving_the_map_does_not_move_the_pending_purchase() {
        let mut g = Gesture { building: true, ..Default::default() };
        g.event(Started, 1, Vec2::ZERO);
        g.event(Started, 2, vec2(100., 0.));
        g.event(Moved, 1, vec2(0., 35.));
        g.event(Moved, 2, vec2(100., 35.));
        assert_eq!(g.motion.pan, vec2(0., 35.));
        assert!(g.motion.aim.is_none() && g.motion.tap.is_none());
        let target = Some(vec3(15., 20., 0.));
        let moved = Some(vec3(100., 120., 0.));
        assert_eq!(placement(Tool::Station, target, true, true), (Some([15., 20.]), false));
        INPUT.with_borrow_mut(|s| s.command = Some(Action::Build));
        assert_eq!(placement(Tool::Station, moved, false, true), (Some([15., 20.]), true));
        assert_eq!(placement(Tool::Signal, moved, false, true), (None, false));
        INPUT.with_borrow_mut(|s| *s = Touch::default());
    }

    #[test]
    fn aiming_and_interruption_never_click() {
        let mut g = Gesture { building: true, ..Default::default() };
        g.event(Started, 1, Vec2::ZERO);
        g.event(Moved, 1, vec2(100., 155.));
        assert_eq!(g.motion.aim, Some(vec2(100., 100.)));
        g.event(Ended, 1, vec2(100., 155.));
        assert!(g.motion.tap.is_none());
        g.event(Started, 2, Vec2::ZERO);
        g.event(Cancelled, 2, Vec2::ZERO);
        g.event(Ended, 2, Vec2::ZERO);
        assert!(g.motion.tap.is_none());
        g.event(Started, 3, Vec2::ZERO);
        g.event(Ended, 3, Vec2::ONE);
        assert_eq!(g.motion.tap, Some(Vec2::ONE));
    }
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
unsafe extern "C" fn ipad_valid(path: *const std::ffi::c_char) -> bool {
    use std::os::unix::ffi::OsStrExt;
    // UIKit lends a filesystem representation for the duration of this call.
    let bytes = unsafe { std::ffi::CStr::from_ptr(path) }.to_bytes();
    smr_game::locate::valid_import(std::path::Path::new(std::ffi::OsStr::from_bytes(bytes)))
}

#[cfg(target_os = "ios")]
pub fn saved() {
    INPUT.with_borrow_mut(|s| s.saved = true);
}

#[cfg(target_os = "ios")]
pub fn announce(mode: &str, game: &super::Game, paused: bool) {
    unsafe extern "C" {
        fn ipad_status(value: *const std::ffi::c_char);
    }
    let value = format!(
        "{mode}, {} stations, {} tracks, {} trains, {}, {}{}",
        game.net.stations.len(),
        game.net.pieces.len(),
        game.trains.len(),
        if paused { "paused" } else { "playing" },
        if game.players[0].delivered.iter().any(|n| *n > 0) { "delivered cargo" } else { "no deliveries" },
        if INPUT.with_borrow(|s| s.saved) { ", saved" } else { "" }
    );
    thread_local! {static LAST:RefCell<String>=const{RefCell::new(String::new())};}
    LAST.with_borrow_mut(|last| {
        if *last != value {
            // UIKit copies the text synchronously on the main thread.
            unsafe {
                ipad_status(std::ffi::CString::new(value.as_str()).unwrap().as_ptr());
            }
            *last = value;
        }
    });
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
extern "C" fn ipad_take_asset_reads() -> u64 {
    smr_game::assets::take_read_count()
}
