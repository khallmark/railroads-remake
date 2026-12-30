//! What the left mouse button has caught, until it is let go: the grip, the track or an arrow of
//! a scroll bar, the same of a slider, or a window. Till then the keys and the other buttons do nothing elsewhere; Esc and the right
//! button put it back.

use crate::pace::get_time;
use crate::pointer;
use crate::popmenu::{self, Of};
use crate::{ctrl_held, focus, is_mouse_button_down, is_mouse_button_pressed, key_itself, mouse_position, mouse_struck, shift_held};
use macroquad::prelude::*;
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    /// Caught so far from its top, with the first row then in sight.
    Grip(f32, usize),
    /// An arrow or the track beside the grip, up or down; when it counts again.
    Arrow(bool, f64),
    Track(bool, f64),
    /// Put back, but the button is still down.
    Nothing,
}

/// What the mouse holds of a slider: its grip, so far from the middle and where that stood; or its
/// way beside the grip, by how many of 100 it goes and when again.
#[derive(Clone, Copy)]
enum Slid {
    Grip(f32, f32),
    Way(f32, f64),
    Nothing,
}

/// How far a window has been moved, and how much wider and higher it is than it opens.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct By {
    at: Vec2,
    size: Vec2,
}

/// A window on its way: its name, where the mouse caught it and how it stood; or it was put back.
#[derive(Clone, Copy)]
struct Window {
    name: &'static str,
    from: Vec2,
    r: Rect,
    was: By,
    /// Which edge is held, -1 the left or upper one, 1 the right or lower one. None: all of it.
    edge: Vec2,
    back: bool,
}

/// What was drawn over what: a window, or something in one that takes a click.
#[derive(Clone, Copy)]
enum Drawn {
    Window(Rect),
    Control(Rect),
}

/// A window that was moved: its name, how far, on a screen of what size, and whether it is there in
/// this frame.
type Moved = (&'static str, By, Vec2, bool);

/// What is seen of a window at least (`DefaultMin_Normal`, less the shadow in its pictures).
const LEAST: Vec2 = vec2(162.0, 59.0);

thread_local! {
    static HELD: Cell<Option<(Rect, Part)>> = const { Cell::new(None) };
    static SLID: Cell<Option<(Rect, Slid)>> = const { Cell::new(None) };
    /// How large the page is drawn that the bars stand on.
    static SIZE: Cell<f32> = const { Cell::new(1.0) };
    static WINDOW: Cell<Option<Window>> = const { Cell::new(None) };
    /// The last frame's and this one's.
    static DRAWN: RefCell<[Vec<Drawn>; 2]> = const { RefCell::new([Vec::new(), Vec::new()]) };
    static MOVED: RefCell<Vec<Moved>> = const { RefCell::new(Vec::new()) };
    /// The title of the window drawn last, in the last frame and in this one.
    static FRONT: RefCell<[String; 2]> = const { RefCell::new([String::new(), String::new()]) };
}

/// These open in their usual place each time: another question is of another size.
const FORGOTTEN: [&str; 2] = ["Question", crate::ERA];
/// So much of a window stays on the screen, with its title, wherever it is moved to.
const REACH: Vec2 = vec2(96.0, 28.0);

/// Has the mouse caught something?
pub fn on() -> bool {
    HELD.get().is_some() || SLID.get().is_some() || WINDOW.get().is_some()
}

/// The window that is on its way with the mouse.
pub fn carried() -> Option<&'static str> {
    WINDOW.get().map(|w| w.name)
}

/// The next frame begins. A window opens where it was left (ours: the original forgets it), but
/// questions in their usual place.
pub fn next() {
    if !is_mouse_button_down(MouseButton::Left) {
        HELD.set(None);
        SLID.set(None);
        WINDOW.set(None);
    }
    DRAWN.with_borrow_mut(|[last, now]| {
        std::mem::swap(last, now);
        now.clear();
    });
    FRONT.with_borrow_mut(|[last, now]| *last = std::mem::take(now));
    MOVED.with_borrow_mut(|all| {
        all.retain(|m| m.3 || !FORGOTTEN.contains(&m.0));
        all.iter_mut().for_each(|m| m.3 = false);
    });
}

/// The bars that follow stand on a page drawn `k` times its size, and so are the places they are told.
pub fn page(k: f32) {
    SIZE.set(k);
}

/// Something that takes a click is drawn in `r`: a press there does not move its window.
pub fn control(r: Rect) {
    DRAWN.with_borrow_mut(|d| d[1].push(Drawn::Control(r)));
}

/// The window `title` is drawn in `r`, over all that was drawn there before.
pub fn window(r: Rect, title: &str) {
    DRAWN.with_borrow_mut(|d| d[1].push(Drawn::Window(r)));
    FRONT.with_borrow_mut(|f| f[1] = title.into());
}

/// Does the window `title` stand before all others?
pub fn front(title: &str) -> bool {
    FRONT.with_borrow(|f| f[0] == title)
}

/// Is an empty place of a window at `m`?
fn empty(drawn: &[Drawn], m: Vec2) -> bool {
    let top = drawn.iter().rev().find(|d| matches!(d, Drawn::Window(r) | Drawn::Control(r) if r.contains(m)));
    matches!(top, Some(Drawn::Window(_)))
}

fn screen() -> Vec2 {
    vec2(screen_width(), screen_height())
}

/// How far the window `name` was moved. On a screen of another size it could be out of sight: there
/// it stands in its usual place.
fn by(name: &str) -> By {
    MOVED.with_borrow(|all| all.iter().find(|m| m.0 == name && m.2 == screen()).map_or(By::default(), |m| m.1))
}

/// Where the window `name` stands that opens in `r`.
pub fn moved(name: &'static str, r: Rect) -> Rect {
    MOVED.with_borrow_mut(|all| all.iter_mut().filter(|m| m.0 == name).for_each(|m| m.3 = true));
    let by = by(name);
    if by.at == Vec2::ZERO && by.size == Vec2::ZERO { r } else { placed(r, by, screen()) }
}

/// `r` where it was moved to, on a screen of size `room`: it may be smaller now than when it was.
fn placed(r: Rect, by: By, room: Vec2) -> Rect {
    let r = Rect::new(r.x + by.at.x, r.y + by.at.y, r.w + by.size.x, r.h + by.size.y);
    r.offset(back_in(r, room))
}

/// The edge or corner of the window in `r` that is under `m` (`ForceSizableMargin`, `DragCorner`).
fn edge(r: Rect, m: Vec2) -> Option<Vec2> {
    let out = Rect::new(r.x - 3.0, r.y - 1.0, r.w + 6.0, r.h + 5.0);
    let (a, b) = (m - out.point(), out.point() + out.size() - m);
    if !out.contains(m) || a.x >= 9.0 && b.x >= 9.0 && a.y >= 4.0 && b.y >= 10.0 {
        return None;
    }
    let side = |a: f32, b: f32, near: [f32; 2]| {
        if a < near[0] {
            -1.0
        } else if b < near[1] {
            1.0
        } else {
            0.0
        }
    };
    let corner = vec2(side(a.x, b.x, [20.0; 2]), side(a.y, b.y, [20.0; 2]));
    Some(if corner.x != 0.0 && corner.y != 0.0 { corner } else { vec2(side(a.x, b.x, [9.0; 2]), side(a.y, b.y, [4.0, 10.0])) })
}

/// The window held at `edge` when the mouse has gone by `d`: no smaller than it may be.
fn pulled(r: Rect, was: By, edge: Vec2, d: Vec2) -> By {
    if edge == Vec2::ZERO {
        return By { at: was.at + d, ..was };
    }
    let more = (edge * d).max(LEAST - r.size());
    By { at: was.at - more * edge.min(Vec2::ZERO).abs(), size: was.size + more }
}

/// The way back for a window at `r` that has left a screen of size `room` too far to be caught again.
fn back_in(r: Rect, room: Vec2) -> Vec2 {
    let to = |at: f32, least: f32, most: f32| at.min(most).max(least) - at;
    let x = REACH.x.min(r.w);
    vec2(to(r.x, x - r.w, room.x - x), to(r.y, 0.0, room.y - REACH.y))
}

/// Moves the window `name`, now in `r`, while it is held by its title, its frame or an empty place
/// in it.
pub fn drag(name: &'static str, r: Rect, m: Vec2) {
    match WINDOW.get() {
        Some(w) if w.name == name && !w.back => {
            let back = put_back();
            WINDOW.set(Some(Window { back, ..w }));
            // (`m` may be kept from it by a window over this one)
            let m = Vec2::from(mouse_position());
            let mut by = if back { w.was } else { pulled(w.r, w.was, w.edge, (m - w.from).round()) };
            if w.edge == Vec2::ZERO && !back {
                by.at += back_in(w.r.offset(by.at - w.was.at), screen());
            }
            MOVED.with_borrow_mut(|all| {
                all.retain(|x| x.0 != name);
                all.push((name, by, screen(), true));
            });
        }
        None if is_mouse_button_pressed(MouseButton::Left) && r.contains(m) && DRAWN.with_borrow(|d| empty(&d[0], m)) => {
            catch(name, r, m, Vec2::ZERO)
        }
        _ => {}
    }
}

fn catch(name: &'static str, r: Rect, m: Vec2, edge: Vec2) {
    WINDOW.set(Some(Window { name, from: m, r, was: by(name), edge, back: false }));
}

/// The same for a window that is made larger and smaller by its edges.
pub fn drag_or_size(name: &'static str, r: Rect, m: Vec2) {
    let at = WINDOW.get().filter(|w| w.name == name).map(|w| w.edge).or(edge(r, m).filter(|_| !on()));
    if let Some(at) = at.filter(|&at| at != Vec2::ZERO) {
        pointer::want(match at.x * at.y {
            0.0 if at.x == 0.0 => pointer::Kind::SizeV,
            0.0 => pointer::Kind::SizeH,
            1.0 => pointer::Kind::SizeDown,
            _ => pointer::Kind::SizeUp,
        });
        if is_mouse_button_pressed(MouseButton::Left) {
            catch(name, r, m, at);
        }
    }
    drag(name, r, m);
}

/// The places of the windows that stand still behind another one, which come back with them, and
/// where the keys went in them.
pub struct Kept(Vec<Moved>, #[allow(dead_code)] crate::focus::Kept);

impl Kept {
    pub fn new() -> Self {
        Self(MOVED.with_borrow(|all| all.iter().map(|m| (m.0, m.1, m.2, true)).collect()), crate::focus::Kept::new())
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        MOVED.with_borrow_mut(|now| {
            // (what was moved since stays where it is)
            now.extend(std::mem::take(&mut self.0).into_iter().filter(|m| !now.iter().any(|n| n.0 == m.0)).collect::<Vec<_>>());
        });
    }
}

/// Esc or the right button, while something is held.
fn put_back() -> bool {
    escaped() || mouse_struck(MouseButton::Right)
}

fn escaped() -> bool {
    key_itself(KeyCode::Escape, macroquad::input::is_key_pressed)
}

const MENU: [&str; 10] = ["Scroll Here", "", "Top", "Bottom", "", "Page Up", "Page Down", "", "Line Up", "Line Down"];
/// The track beside the grip and the arrows count again after so long, and then every so often
/// (`TrackStepping_First`, `TrackStepping_Repeat`).
const AGAIN: [f64; 2] = [0.25, 0.09];

/// A scroll bar of `all` rows with `seen` in sight; its arrows are `end` high and go `line` rows,
/// the track beside the grip goes `page`.
#[derive(Clone, Copy)]
pub struct Bar {
    pub r: Rect,
    pub end: f32,
    pub all: usize,
    pub seen: usize,
    pub line: usize,
    pub page: usize,
}

impl Bar {
    fn most(&self) -> usize {
        self.all.saturating_sub(self.seen)
    }

    /// How far the grip can go.
    fn run(&self) -> f32 {
        self.r.h - 2.0 * self.end - self.grip(0).h
    }

    /// The grip with row `at` the first in sight.
    pub fn grip(&self, at: usize) -> Rect {
        let run = self.r.h - 2.0 * self.end;
        let h = (run * self.seen as f32 / self.all.max(1) as f32).max(self.end);
        let gone = if self.most() > 0 { (run - h) * at as f32 / self.most() as f32 } else { 0.0 };
        Rect::new(self.r.x, self.r.y + self.end + gone, self.r.w, h)
    }

    pub fn arrow(&self, up: bool) -> Rect {
        let y = if up { self.r.y } else { self.r.y + self.r.h - self.end };
        Rect::new(self.r.x, y, self.r.w, self.end)
    }

    /// The row that is first with the grip's top at `y`.
    fn row(&self, y: f32) -> usize {
        let most = self.most() as f32;
        ((y - self.r.y - self.end) / self.run().max(1.0) * most).round().clamp(0.0, most) as usize
    }

    fn step(&self, at: usize, by: usize, up: bool) -> usize {
        if up { at.saturating_sub(by) } else { (at + by).min(self.most()) }
    }

    /// What of it is at `m`, when `at` is the first row.
    fn part(&self, m: Vec2, at: usize, shift: bool) -> Option<Part> {
        let grip = self.grip(at);
        if !self.r.contains(m) {
            None
        } else if let Some(up) = [true, false].into_iter().find(|&up| self.arrow(up).contains(m)) {
            Some(Part::Arrow(up, 0.0))
        } else if grip.contains(m) {
            Some(Part::Grip(m.y - grip.y, at))
        } else if shift {
            Some(Part::Grip((grip.h * 0.5).floor(), at))
        } else {
            Some(Part::Track(m.y < grip.y, 0.0))
        }
    }

    /// What is held of it.
    pub fn held(&self) -> Option<Part> {
        HELD.get().filter(|h| h.0 == self.r).map(|h| h.1)
    }

    /// This frame's mouse (its menu): the first row in sight after it.
    pub fn mouse(&self, mut at: usize, m: Vec2) -> usize {
        let (now, k) = (get_time(), SIZE.get());
        let old = self.held();
        let m = if old.is_some() { Vec2::from(mouse_position()) / k } else { m };
        let new = if old.is_none() && is_mouse_button_pressed(MouseButton::Left) { self.part(m, at, shift_held()) } else { None };
        if let Some(part) = old.or(new) {
            let turn = |next: f64| if new.is_some() { Some(now + AGAIN[0]) } else { (now >= next).then_some(now + AGAIN[1]) };
            let part = match part {
                Part::Grip(_, from) if new.is_none() && put_back() => {
                    at = from;
                    Part::Nothing
                }
                Part::Arrow(..) | Part::Track(..) if new.is_none() && put_back() => Part::Nothing,
                Part::Grip(by, _) => {
                    at = self.row(m.y - by);
                    part
                }
                Part::Arrow(up, next) => turn(next).filter(|_| self.arrow(up).contains(m)).map_or(part, |next| {
                    at = self.step(at, self.line, up);
                    Part::Arrow(up, next)
                }),
                // it stops where the grip comes under the mouse
                Part::Track(up, next) => {
                    turn(next).filter(|_| matches!(self.part(m, at, false), Some(Part::Track(now, _)) if now == up)).map_or(part, |next| {
                        at = self.step(at, self.page, up);
                        Part::Track(up, next)
                    })
                }
                Part::Nothing => part,
            };
            HELD.set(Some((self.r, part)));
        } else if is_mouse_button_pressed(MouseButton::Right) && self.r.contains(m) {
            popmenu::open(Of::Bar(self.r), m * k, &MENU);
        }
        if let Some((n, from)) = popmenu::chosen(Of::Bar(self.r)) {
            at = match MENU[n] {
                "Scroll Here" => self.row(from.y / k - (self.grip(at).h * 0.5).floor()),
                "Top" => 0,
                "Bottom" => self.most(),
                "Page Up" | "Page Down" => self.step(at, self.page, n == 5),
                _ => self.step(at, self.line, n == 8),
            };
        }
        at
    }
}

const SLIDER: [&str; 10] = ["Step Here", "", "Line Right", "Line Left", "", "Page Right", "Page Left", "", "End", "Home"];
/// What of a slider's grip takes the mouse (`HGrip`).
const GRIP: Vec2 = vec2(18.0, 26.0);

/// The grip of a slider that stands at `v` of `way`.
pub fn slider_grip(way: Rect, v: f32) -> Rect {
    Rect::new((way.x + way.w * v - GRIP.x * 0.5).round(), way.center().y - GRIP.y * 0.5, GRIP.x, GRIP.y)
}

/// Is the grip of the slider in `r` held?
pub fn slides(r: Rect) -> bool {
    matches!(SLID.get(), Some((s, Slid::Grip(..))) if s == r)
}

/// `v` gone on by `n` of 100.
pub fn slid(v: f32, n: f32) -> f32 {
    (((v * 100.0).round() + n) / 100.0).clamp(0.0, 1.0)
}

/// This frame's mouse and keys on the slider in `r`, at `v` of `way`: where it stands
/// after them. The grip is held where it is taken, and beside it by its middle; with Shift it comes
/// by 1 of 100 at a time, with Ctrl by 10. Esc puts it back, the right button opens its menu.
pub fn slide(r: Rect, way: Rect, v: f32, m: Vec2) -> f32 {
    let now = get_time();
    let old = SLID.get().filter(|s| s.0 == r).map(|s| s.1);
    let m = if old.is_some() { mouse_position().into() } else { m };
    let at = |x: f32| ((x - way.x) / way.w.max(1.0)).clamp(0.0, 1.0);
    let off = m.x - (way.x + way.w * v);
    let beside = !slider_grip(way, v).contains(m);
    let new = old.is_none() && r.contains(m) && is_mouse_button_pressed(MouseButton::Left);
    let part = if !new {
        old
    } else if !beside {
        Some(Slid::Grip(off, v))
    } else {
        let step = if shift_held() {
            1.0
        } else if ctrl_held() {
            10.0
        } else {
            0.0
        };
        Some(if step > 0.0 { Slid::Way(step * off.signum(), now) } else { Slid::Grip(0.0, v) })
    };
    let (part, v) = match part {
        Some(Slid::Grip(_, was)) if !new && escaped() => (Some(Slid::Nothing), was),
        Some(Slid::Way(..)) if !new && escaped() => (Some(Slid::Nothing), v),
        Some(Slid::Grip(off, _)) => (part, at(m.x - off)),
        Some(Slid::Way(n, next)) if now >= next => {
            (Some(Slid::Way(n, now + AGAIN[usize::from(!new)])), if beside && off * n > 0.0 { slid(v, n) } else { v })
        }
        _ => (part, v),
    };
    SLID.set(part.map(|p| (r, p)).or(SLID.get()));
    if part.is_none() && r.contains(m) && is_mouse_button_pressed(MouseButton::Right) {
        popmenu::open(Of::Bar(r), m, &SLIDER);
    }
    match popmenu::chosen(Of::Bar(r)).map(|(k, from)| (SLIDER[k], from)) {
        Some(("Step Here", from)) => at(from.x),
        Some(("Line Right", _)) => slid(v, 1.0),
        Some(("Line Left", _)) => slid(v, -1.0),
        Some(("Page Right", _)) => slid(v, 10.0),
        Some(("Page Left", _)) => slid(v, -10.0),
        Some(("End", _)) => 1.0,
        Some(_) => 0.0,
        None => focus::slid(way).unwrap_or(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_goes_by_whole_hundredths() {
        assert_eq!([(1.0 / 7.0, 1.0), (0.5, -10.0), (0.96, 10.0), (0.03, -100.0)].map(|(v, n)| slid(v, n)), [0.15, 0.4, 1.0, 0.0]);
        let way = Rect::new(100.0, 40.0, 500.0, 24.0);
        assert_eq!(slider_grip(way, 0.5), Rect::new(341.0, 39.0, 18.0, 26.0));
    }

    #[test]
    fn a_window_is_caught_where_nothing_in_it_takes_the_click() {
        let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(x, y, w, h);
        let below = r(0.0, 0.0, 50.0, 50.0);
        let drawn = [Drawn::Control(below), Drawn::Window(r(20.0, 20.0, 200.0, 100.0)), Drawn::Control(r(100.0, 90.0, 60.0, 18.0))];
        assert!(empty(&drawn, vec2(30.0, 30.0)), "a button under the window is not in the way");
        assert!(!empty(&drawn, vec2(110.0, 95.0)) && !empty(&drawn, vec2(10.0, 10.0)) && !empty(&drawn, vec2(500.0, 10.0)));
    }

    #[test]
    fn a_window_that_opens_smaller_than_it_was_left_is_still_in_reach() {
        let (room, by) = (vec2(1100.0, 760.0), By { at: vec2(904.0, 0.0), size: Vec2::ZERO });
        assert_eq!(placed(Rect::new(100.0, 40.0, 900.0, 680.0), by, room).x, 1004.0);
        assert_eq!(placed(Rect::new(220.0, 200.0, 660.0, 360.0), by, room).x, 1004.0);
    }

    #[test]
    fn a_window_cannot_be_lost_beyond_the_edges() {
        let room = vec2(800.0, 600.0);
        let at = |x: f32, y: f32| {
            let r = Rect::new(x, y, 400.0, 300.0);
            let r = r.offset(back_in(r, room));
            (r.x, r.y)
        };
        assert_eq!(at(50.0, 40.0), (50.0, 40.0));
        assert_eq!([at(-900.0, -50.0), at(790.0, 640.0)], [(-304.0, 0.0), (704.0, 572.0)]);
    }

    #[test]
    fn a_window_is_pulled_by_its_edges() {
        let r = Rect::new(100.0, 100.0, 400.0, 300.0);
        let at = |x: f32, y: f32| edge(r, vec2(x, y)).map(|e| (e.x, e.y));
        assert_eq!(
            [at(300.0, 250.0), at(101.0, 250.0), at(300.0, 401.0), at(110.0, 100.0), at(495.0, 400.0)],
            [None, Some((-1.0, 0.0)), Some((0.0, 1.0)), Some((-1.0, -1.0)), Some((1.0, 1.0))]
        );
        let by = |e: (f32, f32), d: (f32, f32)| {
            let b = pulled(r, By::default(), e.into(), d.into());
            [b.at.x, b.at.y, b.size.x, b.size.y]
        };
        assert_eq!(by((0.0, 0.0), (5.0, -7.0)), [5.0, -7.0, 0.0, 0.0]);
        assert_eq!(by((1.0, 1.0), (30.0, 20.0)), [0.0, 0.0, 30.0, 20.0]);
        assert_eq!(by((-1.0, 0.0), (-30.0, 20.0)), [-30.0, 0.0, 30.0, 0.0]);
        // the other edge stays where it is
        assert_eq!(by((-1.0, 0.0), (900.0, 0.0)), [238.0, 0.0, -238.0, 0.0]);
    }

    #[test]
    fn the_track_goes_by_pages_and_the_grip_keeps_its_place_under_the_mouse() {
        let bar = Bar { r: Rect::new(100.0, 50.0, 16.0, 234.0), end: 17.0, all: 40, seen: 10, line: 1, page: 10 };
        let grip = bar.grip(15);
        assert_eq!((grip.y, grip.h), (142.0, 50.0));
        let at = |y: f32, shift| bar.part(vec2(105.0, y), 15, shift);
        assert_eq!((at(60.0, false), at(280.0, false)), (Some(Part::Arrow(true, 0.0)), Some(Part::Arrow(false, 0.0))));
        assert_eq!((at(100.0, false), at(200.0, false)), (Some(Part::Track(true, 0.0)), Some(Part::Track(false, 0.0))));
        assert_eq!(at(150.0, false), Some(Part::Grip(8.0, 15)));
        assert_eq!(at(100.0, true), Some(Part::Grip(25.0, 15)), "with Shift its middle comes under the mouse");
        assert_eq!(bar.part(vec2(90.0, 150.0), 15, false), None);
        assert_eq!([142.0, 147.0, -500.0, 900.0].map(|y| bar.row(y)), [15, 16, 0, 30]);
        assert_eq!((bar.step(5, 10, true), bar.step(25, 10, false)), (0, 30));
    }
}
