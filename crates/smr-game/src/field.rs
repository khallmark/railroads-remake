//! A line of text to type in, as the original's (`GFC_Control_StandardEdit_Style`): Garamond 22 in a frame 32 px high, with a caret that goes where the mouse and
//! the arrows put it, a part that can be selected, the clipboard's keys and the menu that the
//! right button opens.

use crate::focus;
use crate::pace::get_time;
use crate::popmenu::{self, Of};
use crate::reports::clip;
use crate::ui::{self, Face, Fill, UiTex};
use crate::{caught, held, is_mouse_button_down, monkey, mouse_position, mouse_struck, pointer, scripted};
use macroquad::prelude::*;
use std::cell::{Cell, RefCell};

/// The caret of a line and what is selected of it.
#[derive(Clone, Copy, Debug)]
pub struct Sel {
    from: usize,
    /// The letter the caret stands before; what is between `from` and it is selected.
    to: usize,
    /// Letters are typed over those that stand there (Insert).
    over: bool,
    /// How far the text is pushed to the left.
    push: f32,
    /// The caret blinks from then on; None: it has just moved.
    since: Option<f64>,
}

impl Sel {
    /// All from letter `from` to the caret at `to`.
    pub const fn new(from: usize, to: usize) -> Self {
        Self { from, to, over: false, push: 0.0, since: None }
    }

    /// The caret at the end of `text`.
    pub fn end(text: &str) -> Self {
        let k = text.chars().count();
        Self::new(k, k)
    }

    fn set(&mut self, from: usize, to: usize) {
        if (from, to) != (self.from, self.to) {
            (self.from, self.to, self.since) = (from, to, None);
        }
    }

    /// The first letter that is selected and the first after it.
    fn ends(self) -> (usize, usize) {
        (self.from.min(self.to), self.from.max(self.to))
    }
}

pub const HEIGHT: f32 = 32.0;
const SIZE: f32 = 22.0;
/// Where the text stands in the frame: its border and the view's margin.
const IN: f32 = 10.0;
/// Behind what is selected.
const LIT: Color = Color::new(128.0 / 255.0, 168.0 / 255.0, 1.0, 89.0 / 255.0);
const MENU: [&str; 9] = ["Undo", "Redo", "", "Cut", "Copy", "Paste", "Delete", "", "Select All"];

/// What was done to the line that was typed in last.
#[derive(Default)]
struct Past {
    /// The line as it was left; another one has no past.
    now: String,
    back: Vec<(String, Sel)>,
    again: Vec<(String, Sel)>,
    /// What was done last a letter at a time: one step takes all of that back.
    last: One,
}

/// A change of a single letter.
#[derive(Clone, Copy, Default, PartialEq)]
enum One {
    #[default]
    Nothing,
    Typed,
    /// By Backspace.
    Before,
    /// By Delete.
    After,
}

/// What the mouse does while its button is down.
#[derive(Clone, Copy, PartialEq)]
enum Pull {
    /// It selects.
    Letters,
    Words,
    /// It went down on what is selected, which goes with it once it moves.
    Grab,
    /// The selected part is carried and would stand before this letter.
    Carry(usize),
    /// The right one opens the menu when it is let go.
    Menu,
}

thread_local! {
    /// The key held down and when it counts again.
    static HELD: Cell<(Option<KeyCode>, f64)> = const { Cell::new((None, 0.0)) };
    /// The line a mouse button went down in, while it is down, and where the mouse was last.
    static PULL: Cell<Option<(Rect, MouseButton, Vec2, Pull)>> = const { Cell::new(None) };
    /// That button is up, which the line sees in this frame.
    static UP: Cell<bool> = const { Cell::new(false) };
    /// Where and when it went down last, for a second click.
    static LAST: Cell<(Vec2, f64)> = const { Cell::new((Vec2::ZERO, f64::MIN)) };
    /// Escape was for the line in this frame.
    static ESCAPE: Cell<bool> = const { Cell::new(false) };
    static PAST: RefCell<Past> = RefCell::new(Past::default());
}

impl Past {
    /// The line is `new` where it was `old` with `sel`.
    fn note(&mut self, old: String, sel: Sel, new: &str, one: One) {
        if one == One::Nothing || one != self.last {
            self.back.push((old, sel));
        }
        self.again.clear();
        (self.now, self.last) = (new.into(), one);
    }

    /// A step back, or `on` again.
    fn step(&mut self, text: &mut String, sel: &mut Sel, on: bool) {
        let (from, to) = if on { (&mut self.again, &mut self.back) } else { (&mut self.back, &mut self.again) };
        if let Some((t, s)) = from.pop() {
            to.push((std::mem::replace(text, t), std::mem::replace(sel, s)));
            (self.now, self.last) = (text.clone(), One::Nothing);
        }
    }
}

/// Is key `k` struck, or held so long that it counts again?
pub fn struck(k: KeyCode) -> bool {
    let now = get_time();
    let (held, next) = HELD.get();
    if is_key_pressed(k) || scripted(k) {
        HELD.set((Some(k), now + 0.5));
        true
    } else if held == Some(k) && is_key_down(k) && now >= next {
        HELD.set((held, now + 0.033));
        true
    } else {
        false
    }
}

/// Letters typed before now do not count.
pub fn forget() {
    drop_letters();
    popmenu::close();
    PAST.take();
    PULL.set(None);
}

/// Those that no line took, which must be done in every frame: macroquad keeps them.
pub fn drop_letters() {
    while get_char_pressed().is_some() {}
}

/// Was Escape for a line in this frame?
pub fn escaped() -> bool {
    ESCAPE.get()
}

/// The next frame begins.
pub fn next() {
    ESCAPE.set(false);
    let up = PULL.get().is_some_and(|p| !is_mouse_button_down(p.1));
    if UP.replace(up) && up {
        // its line is gone
        PULL.set(None);
    }
}

/// Room a line takes that is as long as `s`.
pub fn width(s: &str) -> f32 {
    wide(s).ceil() + 2.0 * IN
}

fn wide(s: &str) -> f32 {
    ui::typed_width(s, SIZE, Face::Normal)
}

/// Where letter `k` of `text` starts.
fn byte(text: &str, k: usize) -> usize {
    text.char_indices().nth(k).map_or(text.len(), |c| c.0)
}

fn blank(c: char) -> bool {
    matches!(c, '\t'..='\r' | '\x1C'..='\x1F' | ' ')
}

/// The word at letter `k`: its first letter and the first after it. At a blank
/// the first is after the second.
fn word(text: &str, k: usize) -> (usize, usize) {
    let all: Vec<char> = text.chars().collect();
    let from = (0..=k).rev().find(|&i| all.get(i).is_some_and(|&c| blank(c))).map_or(0, |i| i + 1);
    (from, (k..all.len()).find(|&i| blank(all[i])).unwrap_or(all.len()))
}

/// `new` in place of what is selected, or at the caret.
fn put(text: &mut String, sel: &mut Sel, new: &str) {
    let (a, b) = sel.ends();
    text.replace_range(byte(text, a)..byte(text, b), new);
    let k = a + new.chars().count();
    (sel.from, sel.to, sel.since) = (k, k, None);
}

/// Letter `c` typed: with Insert it takes the place of the one after the caret.
fn letter(text: &mut String, sel: &mut Sel, c: char, most: usize) {
    let len = text.chars().count();
    if sel.over && sel.from == sel.to && sel.to < len {
        sel.from += 1;
    }
    let (a, b) = sel.ends();
    if len - (b - a) < most {
        put(text, sel, c.encode_utf8(&mut [0; 4]));
    }
}

/// The selected part goes to stand before letter `to`, or a copy of it does.
fn carry(text: &mut String, sel: &mut Sel, to: usize, copy: bool, most: usize) -> bool {
    let (a, b) = sel.ends();
    if (a..=b).contains(&to) || copy && text.chars().count() + b - a > most {
        return false;
    }
    let part = text[byte(text, a)..byte(text, b)].to_string();
    let to = if copy || to < a { to } else { to - (b - a) };
    if !copy {
        text.replace_range(byte(text, a)..byte(text, b), "");
    }
    text.insert_str(byte(text, to), &part);
    sel.set(to, to + b - a);
    true
}

/// What key `k` does to a line while Ctrl, Shift and Alt are `held`: the arrows,
/// Home and End move the caret, with Shift they select; Backspace and Delete take away what is
/// selected, else a letter. In the original's table there are keys for the start
/// and end of a word and for deleting words and the line as well, but they do nothing.
fn key(text: &mut String, sel: &mut Sel, k: KeyCode, held: [bool; 3]) {
    let len = text.chars().count();
    let (a, b) = sel.ends();
    let [ctrl, shift, alt] = held;
    let to = match k {
        _ if alt => return,
        KeyCode::Home => 0,
        KeyCode::End => len,
        // the last letter is no word to go over
        KeyCode::Right if ctrl && sel.to + 1 >= len => return,
        KeyCode::Right if ctrl => {
            let end = word(text, sel.to).1;
            end + text.chars().skip(end).take_while(|&c| blank(c)).count()
        }
        KeyCode::Left if ctrl => {
            let before: Vec<char> = text.chars().take(sel.to).collect();
            word(text, before.iter().rposition(|&c| !blank(c)).unwrap_or(0)).0.min(sel.to)
        }
        KeyCode::Left | KeyCode::Up if !ctrl && a != b && !shift => a,
        KeyCode::Right | KeyCode::Down if !ctrl && a != b && !shift => b,
        KeyCode::Left | KeyCode::Up if !ctrl => sel.to.saturating_sub(1),
        KeyCode::Right | KeyCode::Down if !ctrl => (sel.to + 1).min(len),
        KeyCode::Backspace | KeyCode::Delete if !ctrl && !(shift && k == KeyCode::Delete) => {
            if a == b {
                sel.from = if k == KeyCode::Backspace { a.saturating_sub(1) } else { (a + 1).min(len) };
            }
            if sel.from != sel.to {
                put(text, sel, "");
            }
            return;
        }
        _ => return,
    };
    sel.set(if shift { sel.from } else { to }, to);
}

/// What this frame's keys do to the line `text`, `most` letters long at most. True when it is
/// another now.
pub fn typed(text: &mut String, sel: &mut Sel, most: usize) -> bool {
    use KeyCode::*;
    if caught() {
        return false;
    }
    let len = text.chars().count();
    sel.set(sel.from.min(len), sel.to.min(len));
    let (old, was) = (text.clone(), *sel);
    if PAST.with_borrow(|p| p.now != *text) {
        PAST.set(Past { now: text.clone(), ..Past::default() });
    }
    let held = held();
    let [ctrl, shift, alt] = held;
    let mut one = One::Nothing;
    for k in [Home, End, Left, Right, Up, Down, Backspace, Delete] {
        if struck(k) {
            key(text, sel, k, held);
            one = match k {
                Backspace => One::Before,
                Delete => One::After,
                _ => One::Nothing,
            };
        }
    }
    let press = |k: KeyCode| is_key_pressed(k) || scripted(k);
    if press(Escape) && !shift && (PULL.get().is_some() || sel.from != sel.to) {
        ESCAPE.set(true);
        match PULL.get() {
            Some((.., Pull::Carry(_))) => PULL.set(None),
            None => sel.set(sel.to, sel.to),
            _ => {}
        }
    }
    let script = crate::script::typed();
    if !script.is_empty() {
        sel.set(0, text.chars().count());
        script.chars().for_each(|c| letter(text, sel, c, most));
        one = One::Typed;
    }
    // Ctrl and Alt together make letters, é on some keyboards for example
    let command = ctrl && !alt;
    let struck = [(Z, 0), (Y, 1), (X, 3), (C, 4), (V, 5), (A, 8)].into_iter().find(|k| command && press(k.0)).map(|k| k.1);
    let insert = press(Insert) && !alt;
    let struck = match struck {
        Some(3) if shift => None,
        None if press(Delete) && held == [false, true, false] => Some(3),
        None if insert && shift => Some(5),
        None if insert && ctrl => Some(4),
        _ => struck,
    };
    if insert && !ctrl && !shift {
        sel.over = !sel.over;
    }
    let row = popmenu::chosen(Of::Text).map(|c| c.0).or(struck).map(|k| MENU[k]);
    let (a, b) = sel.ends();
    match row {
        Some("Undo" | "Redo") => {
            PAST.with_borrow_mut(|p| p.step(text, sel, row == Some("Redo")));
            return *text != old;
        }
        Some("Select All") => sel.set(0, text.chars().count()),
        Some("Paste") => {
            let new = monkey::clipboard_get().unwrap_or_default();
            let room = (most + b - a).saturating_sub(text.chars().count());
            let new: String = new.chars().filter(|c| !c.is_control()).take(room).collect();
            if !new.is_empty() {
                put(text, sel, &new);
            }
        }
        Some(what) if a != b => {
            if what != "Delete" {
                monkey::clipboard_set(&text[byte(text, a)..byte(text, b)]);
            }
            if what != "Copy" {
                put(text, sel, "");
            }
        }
        _ => {}
    }
    // a Mac gives letters for the arrows (from U+F700) and for Command with a key as well
    while let Some(c) = get_char_pressed() {
        if !(command && smr_game::keys::MAC || ('\u{F700}'..='\u{F8FF}').contains(&c) || c.is_control()) {
            letter(text, sel, c, most);
            one = One::Typed;
        }
    }
    if *text != old {
        let single = one == One::Typed || old.chars().count() == text.chars().count() + 1;
        let one = if row.is_none() && single { one } else { One::Nothing };
        PAST.with_borrow_mut(|p| p.note(old, was, text, one));
        return true;
    }
    // the caret went elsewhere
    if (sel.from, sel.to) != (was.from, was.to) {
        PAST.with_borrow_mut(|p| p.last = One::Nothing);
    }
    false
}

/// How far a text `all` wide is pushed to the left in a view `view` wide, that was pushed by
/// `push`, when the caret is before the letter from `left` on, `wide` wide. It
/// moves only when the caret is out of sight, and then by some letters more.
fn pushed(push: f32, view: f32, all: f32, left: f32, wide: f32) -> f32 {
    const MORE: f32 = 10.0;
    let mut to = push;
    if left < push {
        let more = wide * MORE;
        to = left - if view < wide + more { (view * 0.5).max(wide) } else { more };
    } else if left > push + view {
        let more = wide * MORE;
        to = left + wide - view + if more > view - wide { wide.min(view - wide) } else { more };
    }
    to.min(all - view).max(0.0)
}

/// Bring the caret of the line `text` in `r` into sight.
fn follow(r: Rect, text: &str, sel: &mut Sel) {
    let k = byte(text, sel.to);
    let next = text[k..].chars().next().map_or(0.0, |c| wide(c.encode_utf8(&mut [0; 4])));
    sel.push = pushed(sel.push, r.w - 2.0 * IN, wide(text), wide(&text[..k]), next);
}

/// The mouse at the line `text` in `r`, `most` letters long at most, `on` when it is the one typed
/// in: where it puts the caret, what it selects and carries elsewhere in the line.
/// True when it pressed there.
pub fn picked(r: Rect, text: &mut String, sel: &mut Sel, on: bool, most: usize) -> bool {
    let m = Vec2::from(mouse_position());
    if caught() {
        return false;
    }
    let mut x = m.x - r.x - IN + sel.push;
    let mut at = 0;
    for c in text.chars() {
        let w = wide(c.encode_utf8(&mut [0; 4]));
        if x < w * 0.5 {
            break;
        }
        (x, at) = (x - w, at + 1);
    }
    let [ctrl, shift, alt] = held();
    let (a, b) = sel.ends();
    if let Some(button) = [MouseButton::Left, MouseButton::Right].into_iter().find(|&b| mouse_struck(b) && r.contains(m)) {
        let left = button == MouseButton::Left;
        let (last, now) = (LAST.get(), get_time());
        let twice = left && now - last.1 < 0.5 && (m - last.0).abs().max_element() < 3.0;
        LAST.set((m, if twice || !left { f64::MIN } else { now }));
        let pull = if on && a != b && (a..=b).contains(&at) {
            Pull::Grab
        } else if !left {
            sel.set(at, at);
            Pull::Menu
        } else if (twice || ctrl) && !alt {
            let (from, to) = word(text, at);
            sel.set(from, to);
            Pull::Words
        } else {
            sel.set(if shift && on { sel.from } else { at }, at);
            Pull::Letters
        };
        PULL.set(Some((r, button, m, pull)));
        UP.set(false);
        return true;
    }
    let Some((_, button, last, mut pull)) = PULL.get().filter(|p| p.0 == r) else {
        return false;
    };
    let up = !is_mouse_button_down(button);
    if up || m != last {
        match pull {
            Pull::Letters => sel.set(sel.from, at),
            Pull::Words => {
                let (from, to) = word(text, at);
                sel.set(sel.from, if sel.from <= at { to } else { from });
            }
            Pull::Grab | Pull::Carry(_) if m != last => pull = Pull::Carry(at),
            _ => {}
        }
        PULL.set(Some((r, button, m, pull)));
    }
    if up {
        PULL.set(None);
        match pull {
            Pull::Grab if button == MouseButton::Left => sel.set(at, at),
            // the menu is of what is selected
            Pull::Grab | Pull::Menu => popmenu::open(Of::Text, m, &MENU),
            Pull::Carry(to) if r.contains(m) => {
                let (old, was) = (text.clone(), *sel);
                if carry(text, sel, to, ctrl, most) {
                    PAST.with_borrow_mut(|p| p.note(old, was, text, One::Nothing));
                }
            }
            _ => {}
        }
    }
    false
}

/// The line `text` in `r`, 32 px high; `on` when it is the one typed in: its frame shines and
/// the caret stands in it.
pub fn draw(tex: &mut UiTex, r: Rect, text: &str, sel: &mut Sel, on: bool) {
    monkey::spot(r);
    focus::add(r, focus::LINE);
    if let Some(t) = tex.tga("edit.tga") {
        let h = t.height() / 3.0;
        for k in [Some(0.0), on.then_some(2.0)].into_iter().flatten() {
            ui::nine(&t, Rect::new(0.0, k * h, t.width(), h), r, [7.0; 4], Fill::Stretch, WHITE);
        }
    }
    let len = text.chars().count();
    sel.set(sel.from.min(len), sel.to.min(len));
    let carried = match PULL.get() {
        Some((of, .., Pull::Carry(to))) if of == r => Some(to),
        _ => None,
    };
    let mut seen = carried.map_or(*sel, |k| Sel { from: k, to: k, ..*sel });
    follow(r, text, &mut seen);
    sel.push = seen.push;
    let (a, b) = sel.ends();
    if on && popmenu::is_open() {
        let (some, held) = (a != b, monkey::clipboard_get().is_some_and(|s| !s.is_empty()));
        let [back, again] = PAST.with_borrow(|p| [!p.back.is_empty(), !p.again.is_empty()]);
        popmenu::allow(&[back, again, false, some, some, held, some, false, !text.is_empty()]);
    }
    let x = (r.x + IN - sel.push).round();
    let y = (r.y + (r.h - HEIGHT) * 0.5).round();
    let at = |k: usize| x + wide(&text[..byte(text, k)]);
    let m = Vec2::from(mouse_position());
    // what is selected can be taken: the arrow stays over it
    if r.contains(m) && !popmenu::is_open() && !(on && a != b && (at(a)..=at(b)).contains(&m.x)) {
        pointer::want(pointer::Kind::Text);
    }
    clip(Some(Rect::new(r.x + IN - 2.0, r.y, r.w - 2.0 * IN + 4.0, r.h)));
    if on && a != b {
        draw_rectangle(at(a), y + 4.0, at(b) - at(a), 25.0, LIT);
        let part = |i: usize, j: usize| &text[byte(text, i)..byte(text, j)];
        ui::typed(part(0, a), x, y + 23.0, SIZE, Face::Normal, WHITE);
        ui::typed(part(a, b), at(a), y + 23.0, SIZE, Face::Normal, ui::CHOSEN);
        ui::typed(&text[byte(text, b)..], at(b), y + 23.0, SIZE, Face::Normal, WHITE);
    } else {
        ui::typed(text, x, y + 23.0, SIZE, Face::Normal, WHITE);
    }
    // it blinks anew after every change and move
    sel.since = on.then(|| sel.since.unwrap_or_else(get_time));
    let there = match carried {
        Some(k) => !(a..=b).contains(&k),
        None => sel.since.is_some_and(|s| (get_time() - s) % 1.0 < 0.5),
    };
    let (picture, end) = match carried {
        Some(_) => ("caret_drag.tga", 0.0),
        None if sel.over => ("caret_overwrite.tga", 0.0),
        None => ("caret_insert.tga", 2.0),
    };
    if there && let Some(t) = tex.tga(picture) {
        let to = Rect::new((at(seen.to) - 2.0).round(), y + 4.0, 3.0, 25.0);
        ui::nine(&t, Rect::new(0.0, 0.0, t.width(), t.height()), to, [0.0, end, 0.0, end], Fill::Stretch, WHITE);
    }
    clip(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(sel: Sel) -> (usize, usize) {
        (sel.from, sel.to)
    }

    const NONE: [bool; 3] = [false; 3];
    const CTRL: [bool; 3] = [true, false, false];
    const SHIFT: [bool; 3] = [false, true, false];

    #[test]
    fn a_line_takes_keys_as_a_windows_field_does() {
        let mut text = "Eloy 1870".to_string();
        let mut sel = Sel::end(&text);
        key(&mut text, &mut sel, KeyCode::Left, NONE);
        key(&mut text, &mut sel, KeyCode::Backspace, NONE);
        assert_eq!((text.as_str(), at(sel)), ("Eloy 180", (7, 7)));
        // Shift selects, and what is typed takes the place of it
        key(&mut text, &mut sel, KeyCode::Home, SHIFT);
        assert_eq!(at(sel), (7, 0));
        put(&mut text, &mut sel, "Køge 187");
        assert_eq!((text.as_str(), at(sel)), ("Køge 1870", (8, 8)));
        // an arrow leaves the selected part at its end
        sel = Sel::new(4, 0);
        key(&mut text, &mut sel, KeyCode::Right, NONE);
        assert_eq!(at(sel), (4, 4));
        key(&mut text, &mut sel, KeyCode::Delete, NONE);
        assert_eq!((text.as_str(), at(sel)), ("Køge1870", (4, 4)));
        // nothing before the start and after the end
        sel = Sel::new(0, 0);
        key(&mut text, &mut sel, KeyCode::Backspace, NONE);
        key(&mut text, &mut sel, KeyCode::End, NONE);
        key(&mut text, &mut sel, KeyCode::Delete, NONE);
        assert_eq!((text.as_str(), at(sel)), ("Køge1870", (8, 8)));
    }

    #[test]
    fn ctrl_goes_by_words() {
        let mut text = "Big  Four 1870".to_string();
        let mut sel = Sel::new(0, 0);
        let mut to = |k, held| {
            key(&mut text, &mut sel, k, held);
            at(sel)
        };
        assert_eq!([to(KeyCode::Right, CTRL), to(KeyCode::Right, CTRL), to(KeyCode::Right, CTRL)], [(5, 5), (10, 10), (14, 14)]);
        assert_eq!([to(KeyCode::Left, CTRL), to(KeyCode::Left, [true, true, false]), to(KeyCode::Left, CTRL)], [(10, 10), (10, 5), (0, 0)]);
        assert_eq!(to(KeyCode::Delete, CTRL), (0, 0));
        assert_eq!([word(&text, 1), word(&text, 5), word(&text, 14), word(&text, 3)], [(0, 3), (5, 9), (10, 14), (4, 3)]);
    }

    #[test]
    fn a_selected_part_is_carried_or_copied() {
        let go = |to, copy, most| {
            let (mut text, mut sel) = ("Big Four 1870".to_string(), Sel::new(4, 9));
            carry(&mut text, &mut sel, to, copy, most).then(|| (text, at(sel)))
        };
        assert_eq!(go(0, false, 13), Some(("Four Big 1870".to_string(), (0, 5))));
        assert_eq!(go(13, false, 13), Some(("Big 1870Four ".to_string(), (8, 13))));
        assert_eq!(go(0, true, 18), Some(("Four Big Four 1870".to_string(), (0, 5))));
        assert_eq!([go(0, true, 17), go(9, false, 99)], [None, None]);
    }

    #[test]
    fn insert_types_over_the_next_letter() {
        let (mut text, mut sel) = ("Eloy".to_string(), Sel::new(2, 2));
        sel.over = true;
        "abc".chars().for_each(|c| letter(&mut text, &mut sel, c, 5));
        assert_eq!((text.as_str(), at(sel)), ("Elabc", (5, 5)));
        letter(&mut text, &mut sel, 'd', 5);
        assert_eq!(text, "Elabc");
    }

    #[test]
    fn the_view_stands_until_the_caret_leaves_it() {
        assert_eq!([pushed(0.0, 100.0, 300.0, 100.0, 5.0), pushed(60.0, 100.0, 300.0, 70.0, 5.0)], [0.0, 60.0]);
        assert_eq!([pushed(60.0, 100.0, 300.0, 55.0, 5.0), pushed(60.0, 100.0, 300.0, 165.0, 5.0)], [5.0, 120.0]);
        // at the end of the text, and with letters too wide for ten
        assert_eq!([pushed(60.0, 100.0, 300.0, 300.0, 0.0), pushed(90.0, 100.0, 300.0, 85.0, 12.0)], [200.0, 35.0]);
    }
}
