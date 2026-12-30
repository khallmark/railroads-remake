//! The controls that all our windows share, those of Lua among them, over the theme's own ([`ui`]):
//! one height, one row of buttons at the foot, and what the theme has no picture for.

use crate::focus;
use crate::ui::{self, CHOSEN, Face, SHADE, UiTex};
use macroquad::prelude::*;

/// Every control is as high as a list that is shut, whose pictures cannot be lower.
pub const HIGH: f32 = ui::COMBO;
/// Ink of what only explains.
pub const FAINT: Color = Color::new(0.8, 0.8, 0.78, 1.0);
/// Room for the name of a group of rows, for a notice, and for what a slider stands at.
pub const HEADING: f32 = 26.0;
pub const NOTICE: f32 = 30.0;
const VALUE: f32 = 68.0;

/// `r` as high as a control is, its middle where it was: the original's buttons were 18 px.
pub fn tall(r: Rect) -> Rect {
    Rect { y: r.y + ((r.h - HIGH) * 0.5).floor(), h: HIGH, ..r }
}

/// The buttons that end a window, from its lower right corner on; `c` is the room in it.
pub fn foot<const N: usize>(c: Rect, labels: [&str; N]) -> [Rect; N] {
    let wide = labels.map(|l| ui::push_width(l).ceil());
    let mut x = c.x + c.w - wide.iter().sum::<f32>();
    wide.map(|w| {
        x += w;
        Rect::new(x - w + 3.0, c.y + c.h - HIGH + 1.0, w - 6.0, HIGH)
    })
}

/// The name of a group of rows with a line under it.
pub fn heading(text: &str, x: f32, y: f32, w: f32) {
    ui::caps(text, x, y + 15.0, 15.0, FAINT);
    draw_rectangle(x - 2.0, y + 20.0, w + 4.0, 1.0, Color::new(1.0, 1.0, 1.0, 0.22));
}

/// What is to be known before anything is changed, on a ground of its own.
pub fn notice(text: &str, r: Rect) {
    const AMBER: Color = Color::new(1.0, 0.72, 0.2, 1.0);
    draw_rectangle(r.x, r.y, r.w, r.h, Color { a: 0.16, ..AMBER });
    draw_rectangle(r.x, r.y, 3.0, r.h, AMBER);
    ui::soft(&ui::dotted(text, r.w - 20.0, 14.0, Face::Bold), r.x + 12.0, (r.y + r.h * 0.5 + 4.0).round(), Face::Bold, WHITE, SHADE);
}

/// The parts of a slider in `r`: where the mouse and the keys take it, and the way of its grip.
/// What it stands at is said beside them.
pub fn slider_parts(r: Rect) -> (Rect, Rect) {
    let bar = Rect::new(r.x, r.y, r.w - VALUE, r.h);
    (bar, Rect::new(bar.x + 10.0, bar.y, bar.w - 20.0, bar.h))
}

/// A slider at `v`, with a mark at the `normal` place and a line from there to where it stands.
pub fn slider(tex: &mut UiTex, r: Rect, v: f32, normal: Option<f32>, said: &str, enabled: bool, mouse: Vec2) {
    let (bar, way) = slider_parts(r);
    let place = |v: f32| (way.x + way.w * v).round();
    let y = (r.y + r.h * 0.5).round();
    if let Some(n) = normal {
        draw_rectangle(place(n) - 1.0, y + 7.0, 2.0, 6.0, FAINT);
    }
    ui::slider(tex, bar, way, v, if enabled { mouse } else { Vec2::NEG_ONE });
    let other = normal.filter(|n| (n - v).abs() > 0.004);
    if let Some(n) = other {
        let (a, b) = (place(v), place(n));
        // the grip stays on top of it
        let (a, b) = if a < b { (a + 9.0, b) } else { (b, a - 9.0) };
        draw_rectangle(a, y - 1.0, (b - a).max(0.0), 3.0, CHOSEN);
    }
    let ink = if !enabled {
        FAINT
    } else if other.is_some() {
        CHOSEN
    } else {
        WHITE
    };
    ui::soft(&ui::dotted(said, VALUE - 6.0, 14.0, Face::Bold), bar.x + bar.w + 6.0, y + 4.0, Face::Bold, ink, SHADE);
    if enabled && focus::on(bar) {
        // the shine of the other controls, which the theme's slider has not
        draw_rectangle_lines(bar.x - 2.0, bar.y - 1.0, bar.w + 4.0, bar.h + 2.0, 2.0, Color::from_rgba(96, 150, 235, 255));
    }
}

/// Button `k` of `n` side by side in `r`.
pub fn segment(r: Rect, n: usize, k: usize) -> Rect {
    let w = (r.w / n as f32).floor();
    Rect::new(r.x + k as f32 * w, r.y, w - 6.0, r.h)
}

/// Buttons side by side of which one is chosen; the other one that the mouse is on.
pub fn segments<S: AsRef<str>>(r: Rect, labels: &[S], at: usize, enabled: bool, mouse: Vec2) -> Option<usize> {
    let mut over = None;
    for (k, label) in labels.iter().enumerate() {
        let b = segment(r, labels.len(), k);
        if enabled {
            ui::toggle(b, label.as_ref(), k == at, mouse);
        } else {
            ui::button_if(b, label.as_ref(), false, mouse);
        }
        if k == at {
            draw_rectangle(b.x + 2.0, b.y + b.h + 1.0, b.w - 4.0, 2.0, CHOSEN);
        } else if enabled && b.contains(mouse) {
            over = Some(k);
        }
    }
    over
}

/// Are there so few and so short `labels` that all of them stand side by side in `w`?
pub fn few<S: AsRef<str>>(labels: &[S], w: f32) -> bool {
    (2..=4).contains(&labels.len()) && labels.iter().all(|l| ui::push_width(l.as_ref()) <= (w / labels.len() as f32).floor())
}

/// How far a slider of the options stands, for the player.
pub fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_keeps_its_middle() {
        let r = tall(Rect::new(10.0, 100.0, 58.0, 18.0));
        assert_eq!((r.x, r.y, r.w, r.h), (10.0, 96.0, 58.0, HIGH));
        assert_eq!(tall(r), r);
    }

    #[test]
    fn segments_stay_in_their_room() {
        let r = Rect::new(20.0, 0.0, 301.0, HIGH);
        let all: Vec<Rect> = (0..4).map(|k| segment(r, 4, k)).collect();
        assert!(all.windows(2).all(|p| p[0].right() < p[1].x));
        assert!(all[3].right() <= r.right());
    }
}
