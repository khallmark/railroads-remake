//! The list a drop-down box ([`ui::combo`]) lets down, the same in every window: its size, the mouse and the keys (in the list).

use crate::ui::{self, Combo, UiTex};
use crate::{caught, enter_pressed, is_key_pressed, is_mouse_button_pressed, mouse_position, typing};
use crate::{field, focus, pace};
use macroquad::prelude::*;

const KEYS: [KeyCode; 6] = [KeyCode::Up, KeyCode::Down, KeyCode::PageUp, KeyCode::PageDown, KeyCode::Home, KeyCode::End];

/// Is the key itself struck, wherever the player has put its command?
fn struck(k: KeyCode) -> bool {
    !typing() && !caught() && field::struck(k)
}

#[derive(Clone, Copy, Default)]
pub struct DropList {
    /// The keys go to the box: it was clicked last.
    pub focus: bool,
    /// The marked row while the list is down.
    mark: Option<usize>,
    /// The first row in sight, kept for the next time.
    top: usize,
    /// Where the mouse was: it marks a row when it moves.
    mouse: Vec2,
}

impl DropList {
    pub const SHUT: Self = Self { focus: false, mark: None, top: 0, mouse: Vec2::ZERO };

    pub fn is_down(&self) -> bool {
        self.mark.is_some()
    }

    /// Has the open list of the box at `r` this frame's click and keys? A click beside both shuts it
    /// and goes on to what stands there.
    pub fn holds(&mut self, r: Rect, all: usize, mouse: Vec2) -> bool {
        if is_mouse_button_pressed(MouseButton::Left) && !r.contains(mouse) && !self.covers(r, all, mouse) {
            self.mark = None;
        }
        self.is_down()
    }

    /// Let the list of `all` rows down from the box at `r`, with the `chosen` one marked.
    pub fn let_down(&mut self, r: Rect, all: usize, chosen: usize, mouse: Vec2) {
        (self.mark, self.mouse) = (Some(chosen), mouse);
        self.show_mark(ui::combo_seen(r, all));
    }

    /// Rolls the marked row in sight.
    fn show_mark(&mut self, seen: usize) {
        if let Some(k) = self.mark {
            self.top = self.top.min(k).max((k + 1).saturating_sub(seen));
        }
    }

    /// Key `k` in a list of `all` rows with `seen` in sight; it does not go round at the ends.
    fn key(&mut self, k: KeyCode, all: usize, seen: usize) {
        let Some(at) = self.mark else { return };
        let to = match k {
            KeyCode::Up => at.saturating_sub(1),
            KeyCode::Down => at + 1,
            KeyCode::PageUp => at.saturating_sub(seen),
            KeyCode::PageDown => at + seen,
            KeyCode::Home => 0,
            _ => all,
        };
        self.mark = Some(to.min(all.saturating_sub(1)));
        self.show_mark(seen);
    }

    /// This frame's click and keys for the box at `r` with `all` rows. Gives the row that was taken.
    pub fn update(&mut self, r: Rect, all: usize, chosen: usize, mouse: Vec2) -> Option<usize> {
        let click = is_mouse_button_pressed(MouseButton::Left);
        let seen = ui::combo_seen(r, all);
        if !self.is_down() {
            if click {
                self.focus = r.contains(mouse);
            }
            if self.focus && all > 0 && (click || struck(KeyCode::Up) || struck(KeyCode::Down)) {
                self.let_down(r, all, chosen, mouse);
                return None;
            }
            //
            let turn = if self.focus && all > 0 && focus::has_wheel() { pace::wheel_steps(1) } else { 0 };
            return Some((chosen as i32 - turn).clamp(0, all as i32 - 1) as usize).filter(|&k| turn != 0 && k != chosen);
        }
        let over = ui::combo_hit(r, seen, mouse).map(|k| self.top + k);
        if mouse != self.mouse && !caught() {
            (self.mouse, self.mark) = (mouse, over.or(self.mark));
        }
        for k in KEYS {
            if struck(k) {
                self.key(k, all, seen);
            }
        }
        if click && !(all > seen && bar(r, seen).contains(mouse)) {
            self.mark = None;
            return over;
        }
        if enter_pressed() {
            return self.mark.take();
        }
        if is_key_pressed(KeyCode::Escape) {
            self.mark = None;
        }
        None
    }

    /// Is `m` on the list let down from `r`?
    pub fn covers(&self, r: Rect, all: usize, m: Vec2) -> bool {
        self.is_down() && ui::combo_down(r, ui::combo_seen(r, all)).contains(m)
    }

    /// How the box at `r` stands.
    pub fn state(&self, r: Rect, mouse: Vec2) -> Combo {
        match (self.is_down(), r.contains(mouse)) {
            (true, _) => Combo::Open,
            (_, over) if self.focus => Combo::Focus { over },
            (_, true) => Combo::Over,
            _ => Combo::Shut,
        }
    }

    /// The list, if it is down; over all that stands around it.
    pub fn draw(&mut self, tex: &mut UiTex, r: Rect, labels: &[&str], mouse: Vec2) {
        let Some(mark) = self.mark else { return };
        let seen = ui::combo_seen(r, labels.len());
        let most = labels.len() - seen;
        self.top = self.top.min(most);
        ui::combo_list(tex, r, &labels[self.top..self.top + seen], mark.checked_sub(self.top));
        if most > 0 {
            // while it is down it has the wheel wherever the mouse is
            let all = Rect::new(-1.0, -1.0, screen_width() + 2.0, screen_height() + 2.0);
            let top = ui::scroll(tex, bar(r, seen), all, labels.len(), seen, self.top, mouse);
            if top != self.top {
                self.top = top;
                self.mark = ui::combo_hit(r, seen, mouse).map(|k| top + k).or(self.mark);
            }
        }
    }
}

/// The scroll bar of a list with more rows than the `seen` ones.
fn bar(r: Rect, seen: usize) -> Rect {
    let d = ui::combo_down(r, seen);
    Rect::new(d.x + d.w - 15.0, d.y + 8.0, 8.0, d.h - 16.0)
}

/// Which of the `boxes` the keys go to, with this frame's click.
pub fn held(boxes: &[Rect]) -> Option<usize> {
    let mouse = Vec2::from(mouse_position());
    if is_mouse_button_pressed(MouseButton::Left)
        && let Some(&r) = boxes.iter().find(|r| r.contains(mouse))
    {
        focus::to(r);
    }
    boxes.iter().position(|&r| focus::on(r))
}

/// The drop-down boxes of a window that has many of them (ours): one at a time has the keys, and
/// its list may be down over all the rest.
#[derive(Default)]
pub struct Boxes {
    held: Option<usize>,
    down: DropList,
    /// Where the one with the keys stood in the last frame, and how many rows it has.
    stood: Option<(Rect, usize)>,
    /// The list was down when this frame began: its click is not for what lies under it.
    busy: bool,
    all: Vec<(Rect, Vec<String>, usize, bool)>,
    /// The open list has player names or already translated labels.
    literal: bool,
}

impl Boxes {
    /// A frame begins. Gives where the mouse is for everything else in the window: nowhere while a
    /// list is down.
    pub fn begin(&mut self, mouse: Vec2) -> Vec2 {
        self.all.clear();
        self.literal = false;
        let Self { down, stood, .. } = self;
        self.busy = stood.is_some_and(|(r, all)| down.holds(r, all, mouse));
        if self.busy { Vec2::NEG_ONE } else { mouse }
    }

    /// Has a list the click and the keys of this frame?
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// Draw names verbatim, both in the box and later when the open list is drawn.
    pub fn names(&mut self, tex: &mut UiTex, r: Rect, rows: Vec<String>, chosen: usize, live: bool, mouse: Vec2) {
        let _plain = smr_game::lang::plain();
        self.literal |= self.held == Some(self.all.len());
        self.one(tex, r, rows, chosen, live, mouse);
    }

    /// The next box, with row `chosen` of `rows` in it.
    pub fn one(&mut self, tex: &mut UiTex, r: Rect, rows: Vec<String>, chosen: usize, live: bool, mouse: Vec2) {
        let how = if !live {
            Combo::Off
        } else if self.held == Some(self.all.len()) {
            self.down.state(r, mouse)
        } else {
            DropList::SHUT.state(r, if self.busy { Vec2::NEG_ONE } else { mouse })
        };
        let label = rows.get(chosen).map_or(String::new(), |s| ui::dotted(s, r.w - 40.0, 14.0, ui::Face::Bold));
        ui::combo(tex, r, &label, how);
        self.all.push((r, rows, chosen, live));
    }

    /// All else is drawn: the list that is down, and the box in which another row was taken.
    pub fn end(&mut self, tex: &mut UiTex, mouse: Vec2) -> Option<(usize, usize)> {
        if let Some((r, rows, ..)) = self.held.and_then(|k| self.all.get(k)) {
            let _plain = self.literal.then(smr_game::lang::plain);
            let labels: Vec<&str> = rows.iter().map(String::as_str).collect();
            self.down.draw(tex, *r, &labels, mouse);
        }
        if !self.busy {
            let places: Vec<Rect> = self.all.iter().map(|b| b.0).collect();
            self.held = held(&places).filter(|&k| self.all[k].3);
        }
        self.down.focus = self.held.is_some();
        self.stood = self.held.and_then(|k| self.all.get(k)).map(|b| (b.0, b.1.len()));
        let k = self.held?;
        let (r, rows, chosen, _) = self.all.get(k)?;
        self.down.update(*r, rows.len(), *chosen, mouse).map(|row| (k, row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_of_the_screen_is_seen_but_six_rows_at_least() {
        let seen = |high: f32, all| ui::rows_seen(Rect::new(0.0, high * 0.5, 100.0, ui::COMBO), all, high);
        assert_eq!([768.0, 1080.0, 1440.0, 300.0].map(|high| seen(high, 40)), [9, 13, 18, 6]);
        assert_eq!(seen(768.0, 4), 4);
    }

    #[test]
    fn the_marked_row_stays_in_sight_and_does_not_go_round() {
        let mut list = DropList { mark: Some(0), ..DropList::SHUT };
        let mut then = |k| {
            list.key(k, 20, 9);
            (list.mark, list.top)
        };
        assert_eq!(then(KeyCode::Up), (Some(0), 0));
        assert_eq!(then(KeyCode::PageDown), (Some(9), 1));
        assert_eq!(then(KeyCode::Down), (Some(10), 2));
        assert_eq!(then(KeyCode::End), (Some(19), 11));
        assert_eq!(then(KeyCode::Down), (Some(19), 11));
        assert_eq!(then(KeyCode::PageUp), (Some(10), 10));
        assert_eq!(then(KeyCode::Home), (Some(0), 0));
    }
}
