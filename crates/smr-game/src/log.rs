//! The "Game Alert Log" (key Q): the alerts so far, the oldest first, and which kinds
//! of them it shows. The game goes on behind it.

use crate::controls;
use crate::droplist::DropList;
use crate::focus;
use crate::ui::{self, Face, UiTex};
use crate::{hold, reports, tips, toolui, windows};
use macroquad::prelude::*;
use smr_game::game::Game;

/// Most alerts it keeps.
const KEPT: usize = 100;
/// Height of a row whose text needs no more.
const ROW: f32 = 60.0;
const FILTERS: [&str; 4] = ["No Filter", "Only Chat Messages", "No Chat Messages", "Only Game Events"];

struct Row {
    message: usize,
    icon: usize,
    lines: [Vec<String>; 2],
    /// From the top of the list.
    y: f32,
    h: f32,
}

#[derive(Default)]
pub struct Log {
    pub open: bool,
    filter: usize,
    /// The filter's list.
    pub list: DropList,
    /// Pixels rolled away; none = to the end.
    at: Option<usize>,
    /// What the rows were made for: messages in the game, those taken away, and the filter.
    made: Option<[usize; 3]>,
    rows: Vec<Row>,
}

fn frame() -> Rect {
    hold::moved(windows::LOG, Rect::new(((screen_width() - 650.0) * 0.5).floor() + 3.0, 101.0, 644.0, 445.0))
}

/// The list, the box of its filter and Close, one under the other.
fn places() -> (Rect, Rect, Rect) {
    let c = ui::inside(frame());
    let end = c.y + c.h;
    let [close] = controls::foot(c, ["Close"]);
    let box_ = FILTERS.iter().map(|f| ui::said(f, 14.0, Face::Bold)).fold(0.0, f32::max) + 56.0;
    (
        Rect::new(c.x, c.y, c.w, c.h - 71.0),
        Rect::new(c.x + ui::said("Filter:", 14.0, Face::Bold).ceil() + 13.0, end - 60.0, box_ - 6.0, ui::COMBO),
        close,
    )
}

/// Where the rows stand: the whole list, or beside the scroll bar when they do not fit.
fn field(rows: &[Row]) -> Rect {
    let list = places().0;
    Rect { w: if high(rows) > list.h { list.w - 16.0 } else { list.w }, ..list }
}

/// How high they are together.
fn high(rows: &[Row]) -> f32 {
    rows.last().map_or(0.0, |r| r.y + r.h)
}

impl Log {
    pub fn toggle(&mut self) {
        *self = Self { open: !self.open, ..Self::default() };
    }

    pub fn covers(&self, m: Vec2) -> bool {
        self.open && (frame().contains(m) || self.list.covers(places().1, FILTERS.len(), m))
    }

    fn fill(&mut self, game: &Game) {
        // one that has left the log is empty
        let gone = game.news.iter().filter(|n| n.is_empty()).count();
        let key = [game.news.len(), gone, self.filter];
        if self.made.replace(key) == Some(key) {
            return;
        }
        // chat; new engines, newspapers, grown cities and industries
        let mut shown: Vec<(usize, usize)> =
            (0..game.news.len()).filter(|&k| !game.news[k].is_empty()).map(|k| (k, crate::alert_icon(&game.news[k]))).collect();
        shown.retain(|&(_, icon)| match self.filter {
            1 => icon == 11,
            2 => icon != 11,
            3 => matches!(icon, 3 | 5 | 6 | 7),
            _ => true,
        });
        shown.drain(..shown.len().saturating_sub(KEPT));
        let lay = |wide: f32| {
            let mut y = 0.0;
            let row = |&(message, icon): &(usize, usize)| {
                let (head, under) = toolui::alert_text(&game.news[message], icon);
                let lines = [head, under].map(|s| reports::wrap(&s, wide - 73.0, 14.0, Face::Bold));
                let h = (18.0 + lines.iter().map(|l| l.len().max(1) as f32 * 18.0).sum::<f32>()).max(ROW);
                y += h;
                Row { message, icon, lines, y: y - h, h }
            };
            shown.iter().map(row).collect::<Vec<_>>()
        };
        let list = places().0;
        self.rows = lay(list.w);
        // the scroll bar takes a part of their width
        if high(&self.rows) > list.h {
            self.rows = lay(field(&self.rows).w);
        }
    }

    /// Pixels that can be rolled away, and those that are.
    fn rolled(&self) -> (usize, usize) {
        let most = (high(&self.rows).ceil() as usize).saturating_sub(places().0.h as usize);
        (most, self.at.map_or(most, |at| at.min(most)))
    }

    fn row_at(&self, m: Vec2) -> Option<usize> {
        let f = field(&self.rows);
        let y = m.y - f.y + self.rolled().1 as f32;
        self.rows.iter().position(|r| f.contains(m) && !self.list.is_down() && y >= r.y && y < r.y + r.h)
    }

    /// This frame's click and keys for the filter; true: they were its list's.
    pub fn choose(&mut self, m: Vec2) -> bool {
        if self.open {
            hold::drag(windows::LOG, frame(), m);
        }
        let was_down = self.list.holds(places().1, FILTERS.len(), m);
        self.list.focus = focus::on(places().1);
        if self.open
            && let Some(k) = self.list.update(places().1, FILTERS.len(), self.filter, m)
        {
            (self.filter, self.at) = (k, None);
        }
        was_down
    }

    /// A click on the window, with the left button or the right one; the message whose row it hit,
    /// if any.
    pub fn click(&mut self, game: &Game, m: Vec2, left: bool) -> Option<usize> {
        self.fill(game);
        if left && places().2.contains(m) {
            self.open = false;
        }
        self.row_at(m).map(|k| self.rows[k].message)
    }

    pub fn draw(&mut self, game: &Game, tex: &mut UiTex, m: Vec2) {
        self.fill(game);
        if self.covers(m) {
            tips::none();
        }
        ui::window(frame(), windows::LOG);
        // a press on a row is for the row, and does not move the window
        hold::control(places().0);
        let (list, filter, close) = places();
        let (most, before) = self.rolled();
        let (at, f) = ui::rolling(tex, list, high(&self.rows), false, before, if self.list.is_down() { Vec2::NEG_ONE } else { m });
        if at != before {
            self.at = Some(at).filter(|&at| at < most);
        }
        let over = self.row_at(m);
        reports::clip(Some(f));
        for (k, r) in self.rows.iter().enumerate() {
            let y = f.y + r.y - at as f32;
            if y + r.h <= f.y || y >= f.y + f.h {
                continue;
            }
            // (what is cut off lies under the title)
            Rect::new(f.x, y, f.w, r.h).intersect(f).into_iter().for_each(crate::monkey::spot);
            if let Some(t) = tex.tga("mainingame/Int_Main_TrainGoods_Default.tga") {
                let h = t.height() / 3.0;
                let state = if over == Some(k) { h } else { 0.0 };
                ui::nine(
                    &t,
                    Rect::new(0.0, state, t.width(), h),
                    Rect::new(f.x, y, f.w, r.h),
                    [5.0, 2.0, 5.0, 2.0],
                    ui::Fill::Stretch,
                    WHITE,
                );
            }
            toolui::alert_icon(tex, r.icon, vec2(f.x + 5.0, y + ((r.h - 32.0) * 0.5).floor()), m);
            let mut base = y + 18.0;
            for (part, lines) in r.lines.iter().enumerate() {
                for l in lines {
                    if part == 0 {
                        toolui::headline(game, r.icon, l, f.x + 63.0, base);
                    } else {
                        ui::bright(l, f.x + 63.0, base);
                    }
                    base += 18.0;
                }
                base += 8.0;
            }
        }
        reports::clip(None);
        ui::bright("Filter:", ui::inside(frame()).x, filter.y + 17.0);
        ui::combo(tex, filter, FILTERS[self.filter], self.list.state(filter, m));
        ui::button(close, "Close", m);
        focus::shy();
        self.list.draw(tex, filter, &FILTERS, m);
    }
}
