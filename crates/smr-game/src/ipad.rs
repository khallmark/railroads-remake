//! Touch is resolved before the shared HUD gets its click. A drag, pinch or
//! interrupted touch never produces a click, even if fingers lift in separate frames.
use super::{Cam, Tool};
use crate::gestures::Motion;
#[cfg(test)]
use crate::gestures::{orbit_delta, orient};
use macroquad::miniquad::{EventHandler, TouchPhase, window};
use macroquad::prelude::*;
use std::cell::RefCell;

#[derive(Clone, Copy)]
enum TwoFinger {
    Zoom,
    Orbit,
}

struct Pair {
    start: [Vec2; 2],
    last: [Vec2; 2],
    mode: Option<TwoFinger>,
    pending: bool,
}

impl Pair {
    fn update(&mut self, now: [Vec2; 2], motion: &mut Motion, ending: bool) {
        // UIKit reports fingers separately. Decide from the complete pair
        // once per frame, then keep that decision until either finger lifts.
        let [a, b] = now;
        let [x, y] = self.last;
        let shift = ((a - x) + (b - y)) * 0.5;
        let (before, after) = (x.distance(y), a.distance(b));
        if self.mode.is_none() {
            const SLOP: f32 = 6.;
            let spread = (after - before).abs();
            let travel = shift.abs().max_element();
            // A parallel swipe can straddle two display frames. Give
            // the trailing finger one frame to catch up before zooming.
            if spread >= SLOP && !ending && (a == x || b == y) && !self.pending {
                self.pending = true;
                return;
            }
            if spread >= SLOP && spread >= travel {
                self.mode = Some(TwoFinger::Zoom);
            } else if travel >= SLOP && (a - x).dot(b - y) > 0. {
                self.mode = Some(TwoFinger::Orbit);
            } else {
                return;
            }
        }
        match self.mode.unwrap() {
            TwoFinger::Zoom => {
                // A fixed focus prevents drift when one finger moves faster.
                motion.pivot = Some((self.start[0] + self.start[1]) * 0.5);
                motion.zoom += (after.max(16.) / before.max(16.)).ln();
            }
            TwoFinger::Orbit => {
                motion.orbit(shift);
            }
        }
        self.last = now;
    }
}

#[derive(Default)]
struct Gesture {
    fingers: Vec<(u64, Vec2)>,
    start: Vec2,
    multi: bool,
    dragged: bool,
    pair: Option<Pair>,
    motion: Motion,
}

impl Gesture {
    fn flush_pair(&mut self, ending: bool) {
        if let (Some(pair), [(_, a), (_, b)]) = (&mut self.pair, self.fingers.as_slice()) {
            pair.update([*a, *b], &mut self.motion, ending);
        }
    }

    fn event(&mut self, phase: TouchPhase, id: u64, at: Vec2) {
        if phase == TouchPhase::Cancelled {
            *self = Self::default();
            return;
        }
        if phase == TouchPhase::Started {
            if self.fingers.is_empty() {
                self.start = at;
                self.multi = false;
                self.dragged = false;
            } else {
                self.multi = true;
                self.motion = Motion::default();
                self.pair = if self.fingers.len() == 1 {
                    let start = [self.fingers[0].1, at];
                    Some(Pair { start, last: start, mode: None, pending: false })
                } else {
                    None
                };
            }
            self.fingers.push((id, at));
            return;
        }
        let Some(i) = self.fingers.iter().position(|f| f.0 == id) else { return };
        let old = self.fingers[i].1;
        self.fingers[i].1 = at;
        self.dragged |= at.distance(self.start) > 8.0;
        if !self.multi && self.dragged {
            self.motion.pan += at - old;
            self.motion.pivot = Some(at);
        }
        if phase == TouchPhase::Ended {
            self.flush_pair(true);
            self.pair = None;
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
    Meter,
}

#[derive(Default)]
struct Touch {
    subscriber: usize,
    gesture: Gesture,
    buttons: Vec<(Rect, Action)>,
    pointer: Vec2,
    hover: Option<Vec2>,
    indirect: Motion,
    click: bool,
    command: Option<Action>,
    pin: Option<Vec3>,
    mode: Option<Tool>,
    saved: bool,
}

thread_local! { static INPUT: RefCell<Touch> = RefCell::new(Touch::default()); }

thread_local! {static LAST:RefCell<String>=const{RefCell::new(String::new())};}
pub fn start() {
    LAST.take();
    INPUT.take();
    macroquad::input::simulate_mouse_with_touch(false);
    INPUT.with_borrow_mut(|s| s.subscriber = macroquad::input::utils::register_input_subscriber());
}

// UIKit gives hover and trackpad deltas in view points. Scale only
// when projecting to the HUD, just like touches after normalization.
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
extern "C" fn ipad_hover(active: bool, x: f32, y: f32) {
    INPUT.with_borrow_mut(|s| {
        if !active && s.hover.is_some() {
            s.pointer = Vec2::splat(-1.);
        }
        s.hover = active.then_some(vec2(x, y));
    });
}
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
extern "C" fn ipad_scroll(x: f32, y: f32) {
    INPUT.with_borrow_mut(|s| s.indirect.orbit(vec2(x, y)));
}
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
extern "C" fn ipad_pinch(scale: f32, x: f32, y: f32) {
    INPUT.with_borrow_mut(|s| s.indirect.pinch(scale, vec2(x, y)));
}
pub fn hover() -> bool {
    INPUT.with_borrow(|s| s.hover.is_some() || s.click)
}

pub fn next() {
    INPUT.with_borrow_mut(|s| {
        s.gesture.motion = Motion::default();
        macroquad::input::utils::repeat_all_miniquad_input(&mut s.gesture, s.subscriber);
        s.gesture.flush_pair(false);
        s.resolve(window::native_dpi_scale() / window::dpi_scale());
    });
}

impl Touch {
    fn resolve(&mut self, k: f32) {
        // A click or direct touch owns its release frame too. Never queue a
        // competing trackpad gesture for the next frame.
        let indirect = std::mem::take(&mut self.indirect);
        if self.gesture.fingers.is_empty() && self.gesture.motion == Motion::default() {
            self.gesture.motion = indirect;
        }
        let m = self.gesture.motion;
        if let Some(at) = self.hover {
            self.pointer = at * k;
        }
        if m.tap.is_some() {
            self.saved = false;
        }
        self.command = None;
        self.click = false;
        if let Some(p) = m.tap.map(|p| p * k) {
            self.command = self.buttons.iter().find(|(r, _)| r.contains(p)).map(|b| b.1);
            if self.command.is_none() {
                self.pointer = p;
                self.click = true;
            }
        }
        self.buttons.clear();
    }
}

pub fn pointer() -> (f32, f32) {
    INPUT.with_borrow(|s| s.pointer.into())
}
pub fn click() -> bool {
    INPUT.with_borrow(|s| s.click)
}
pub fn meter_tapped() -> bool {
    INPUT.with_borrow(|s| s.command == Some(Action::Meter))
}
pub fn meter_button(bounds: Rect) {
    INPUT.with_borrow_mut(|s| s.buttons.push((bounds, Action::Meter)));
}
pub fn key(k: KeyCode) -> bool {
    INPUT.with_borrow(|s| s.command == Some(Action::Key(k)))
}

pub fn camera(cam: &mut Cam, limit: f32, half: f32) {
    INPUT.with_borrow(|s| {
        if s.command == Some(Action::North) {
            cam.north();
            cam.manual_pitch = false;
            return;
        }
        s.gesture.motion.apply(cam, limit, half);
    });
}

// Pin to world coordinates so moving the camera cannot retarget a pending purchase.
pub fn placement(tool: Tool, hit: Option<Vec3>, picked: bool, on_map: bool) -> (Option<[f32; 2]>, bool) {
    INPUT.with_borrow_mut(|s| {
        if s.mode != Some(tool) || !on_map {
            s.mode = Some(tool);
            s.pin = None;
        }
        if on_map && picked {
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
    fn pair() -> Gesture {
        let mut g = Gesture::default();
        g.event(Started, 7, vec2(100., 100.));
        g.event(Started, 3, vec2(200., 100.));
        g
    }

    #[test]
    fn pointer_hover_scales_without_selecting_and_direct_touch_wins() {
        let mut s = Touch { hover: Some(vec2(30., 40.)), ..Default::default() };
        s.indirect.orbit(vec2(24., 24.));
        s.resolve(2.);
        assert_eq!(s.pointer, vec2(60., 80.));
        assert!(!s.click && s.gesture.motion.turn > 0. && s.gesture.motion.tilt > 0.);
        s.gesture.motion = Motion::default();
        s.indirect.pinch(1.5, Vec2::Y);
        s.gesture.event(Started, 1, Vec2::ZERO);
        s.gesture.event(Moved, 1, vec2(22., 0.));
        s.resolve(2.);
        assert_eq!(s.gesture.motion.zoom, 0.);
        assert_eq!(s.gesture.motion.pan, vec2(22., 0.));
        assert_eq!(s.indirect.zoom, 0.);
        s.gesture.motion = Motion::default();
        s.gesture.event(Ended, 1, vec2(28., 0.));
        s.indirect.pinch(1.5, Vec2::Y);
        s.resolve(2.);
        assert_eq!(s.gesture.motion.pan, vec2(6., 0.));
        assert_eq!(s.gesture.motion.zoom, 0.);
    }

    #[test]
    fn pointer_click_on_the_meter_does_not_click_the_map() {
        let mut s = Touch::default();
        s.buttons.push((Rect::new(40., 60., 40., 40.), Action::Meter));
        s.gesture.event(Started, 1, vec2(30., 40.));
        s.gesture.event(Ended, 1, vec2(30., 40.));
        s.resolve(2.);
        assert!(s.command == Some(Action::Meter) && !s.click);
    }

    #[test]
    fn horizontal_swipe_turns_even_with_staggered_events() {
        let mut g = pair();
        g.event(Moved, 7, vec2(115., 102.));
        g.flush_pair(false);
        assert_eq!(g.motion.zoom, 0.);
        g.event(Moved, 3, vec2(217., 101.));
        g.flush_pair(false);
        assert!((g.motion.turn - 8f32.to_radians()).abs() < 0.0001);
        assert_eq!((g.motion.zoom, g.motion.tilt, g.motion.pan), (0., 0., Vec2::ZERO));
    }

    #[test]
    fn a_drag_can_change_direction_without_lifting() {
        let mut g = pair();
        g.event(Moved, 3, vec2(202., 66.));
        g.event(Moved, 7, vec2(99., 64.));
        g.flush_pair(false);
        assert!((g.motion.tilt + 0.14).abs() < 0.0001);
        assert_eq!(g.motion.turn, 0.);
        g.motion = Motion::default();
        g.event(Moved, 3, vec2(232., 36.));
        g.event(Moved, 7, vec2(129., 34.));
        g.flush_pair(false);
        assert!((g.motion.turn - 15f32.to_radians()).abs() < 0.0001);
        assert!((g.motion.tilt + 0.12).abs() < 0.0001);
        g.motion = Motion::default();
        g.event(Moved, 3, vec2(202., 36.));
        g.event(Moved, 7, vec2(99., 34.));
        g.flush_pair(false);
        assert!(g.motion.turn < 0.);
        assert_eq!((g.motion.tilt, g.motion.zoom, g.motion.pan), (0., 0., Vec2::ZERO));
    }

    #[test]
    fn ten_degree_axis_zones_blend_into_all_four_diagonals() {
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let drag = |degrees: f32| vec2(x, y * degrees.to_radians().tan());
                for degrees in [0., 9.99, 10.] {
                    let v = drag(degrees);
                    assert_eq!(orbit_delta(v), vec2(x, 0.));
                    assert_eq!(orbit_delta(vec2(v.y, v.x)), vec2(0., x));
                }
                let just = orbit_delta(drag(10.01));
                assert!(just.y * y > 0. && just.y.abs() < 0.001);
                let v = drag(28.);
                let blended = orbit_delta(v);
                assert_eq!(blended.x, x);
                assert!(blended.y * y > 0. && blended.y.abs() < v.y.abs());
                assert_eq!(orbit_delta(vec2(v.y, v.x)), vec2(blended.y, x));
                assert_eq!(orbit_delta(vec2(x, y)), vec2(x, y));
            }
        }
        assert_eq!(orbit_delta(Vec2::ZERO), Vec2::ZERO);
    }

    #[test]
    fn a_twisting_pinch_changes_only_distance_and_keeps_its_focus() {
        let mut g = pair();
        g.event(Moved, 3, vec2(245., 120.));
        g.event(Moved, 7, vec2(65., 80.));
        g.flush_pair(false);
        g.event(Moved, 7, vec2(90., 20.));
        g.event(Moved, 3, vec2(235., 215.));
        g.flush_pair(false);
        assert!(g.motion.zoom > 0.5);
        assert_eq!((g.motion.turn, g.motion.tilt, g.motion.pan), (0., 0., Vec2::ZERO));
        assert_eq!(g.motion.pivot, Some(vec2(150., 100.)));
        let mut cam = Cam {
            dist: 16000.,
            yaw: 0.6,
            pitch: 1.,
            manual_pitch: false,
            target: Vec3::ZERO,
            goal: (Vec2::ZERO, 16000., 0.6),
            free: false,
            floor: f32::MIN,
        };
        orient(&mut cam, g.motion, 20000.);
        assert_eq!((cam.yaw, cam.goal.2, cam.pitch), (0.6, 0.6, 1.));
        assert!(cam.manual_pitch && cam.dist < 16000. && cam.dist == cam.goal.1);
    }

    #[test]
    fn pure_twist_and_lingering_finger_do_nothing() {
        let mut g = pair();
        g.event(Moved, 7, vec2(150., 50.));
        g.event(Moved, 3, vec2(150., 150.));
        g.flush_pair(false);
        g.event(Ended, 7, vec2(150., 50.));
        g.event(Moved, 3, vec2(180., 190.));
        g.event(Ended, 3, vec2(180., 190.));
        assert_eq!((g.motion.turn, g.motion.tilt, g.motion.zoom, g.motion.pan), (0., 0., 0., Vec2::ZERO));
        assert!(g.motion.tap.is_none());
    }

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
        let mut g = Gesture::default();
        g.event(Started, 1, Vec2::ZERO);
        g.event(Moved, 1, vec2(0., 35.));
        g.event(Ended, 1, vec2(0., 35.));
        assert_eq!(g.motion.pan, vec2(0., 35.));
        assert!(g.motion.tap.is_none());
        let target = Some(vec3(15., 20., 0.));
        let moved = Some(vec3(100., 120., 0.));
        assert_eq!(placement(Tool::Station, target, true, true), (Some([15., 20.]), false));
        INPUT.with_borrow_mut(|s| s.command = Some(Action::Build));
        assert_eq!(placement(Tool::Station, moved, false, true), (Some([15., 20.]), true));
        assert_eq!(placement(Tool::Signal, moved, false, true), (None, false));
        INPUT.with_borrow_mut(|s| *s = Touch::default());
    }

    #[test]
    fn panning_and_interruption_never_click() {
        let mut g = Gesture::default();
        g.event(Started, 1, Vec2::ZERO);
        g.event(Moved, 1, vec2(100., 155.));
        assert_eq!(g.motion.pan, vec2(100., 155.));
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
pub fn announce(mode: &str, game: &super::Game, paused: bool, #[cfg(target_abi = "sim")] cam: &Cam) {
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
    #[cfg(target_abi = "sim")]
    let value = if std::env::var_os("SMR_TEST_CAMERA").is_some() {
        format!("{value}, {}, camera {}", smr_game::driver::Driver::active().name(), cam.line())
    } else {
        value
    };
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
