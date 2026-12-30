//! What the original writes over the map while you build: the lines at the top telling what a
//! click does, the price at the end of a planned track, the depot's
//! price at the mouse, and the alerts at the top left.

use crate::Tool;
use crate::is_mouse_button_down;
use crate::reports;
use crate::ui::{self, Face, UiTex, said, say};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::keys::{self, Chord};
use smr_game::lang::tr;
use smr_game::players::money;
use std::f32::consts::PI;

const YELLOW: Color = Color::new(1.0, 1.0, 0.5, 1.0);
const GREY: Color = Color::new(0.753, 0.753, 0.753, 1.0);
const PALE: Color = Color::new(0.784, 0.784, 0.784, 1.0);

/// Copperplate with its 1 px shadow, centred on `x`, standing on `y`.
pub fn city(s: &str, x: f32, y: f32, size: f32, color: Color) {
    let x = (x - said(s, size, Face::City) * 0.5).round();
    let y = y.round();
    say(s, x + 1.0, y + 1.0, size, Face::City, Color::new(0.0, 0.0, 0.0, 0.8 * color.a));
    say(s, x, y, size, Face::City, color);
}

/// How far the building of a track has got.
#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Click,
    Drag,
    Disk,
}

/// The tool's name, what the click does and the keys,
/// from 80 px down in the middle.
pub fn hint(tool: Tool, step: Step) {
    let (name, what, heights) = match (tool, step) {
        (Tool::Look, _) => return,
        (Tool::Station, _) => ("Build Depot", "Left click near a city or industry", false),
        (Tool::Signal, _) => ("Drop Signal", "Left click on your track", false),
        (Tool::Track(None), _) => ("Lay Track", "Left click on existing track", true),
        (Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..), Step::Drag) => {
            ("Lay Track", "Release left mouse button to place track", true)
        }
        (Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..), Step::Disk) => {
            ("Lay Track", "Move around disk and release left mouse button to confirm", false)
        }
        (Tool::Track(_) | Tool::TrackFree(_) | Tool::TrackCut(..), Step::Click) => ("Lay Track", "Left click to lay track", true),
        (Tool::Parallel(None), _) => ("Lay Double Track", "Left click to start laying double track", false),
        (Tool::Parallel(_), Step::Drag) => ("Lay Double Track", "Release left mouse button to place track", false),
        (Tool::Parallel(_), _) => ("Lay Double Track", "Left click to lay double track", false),
    };
    let x = screen_width() * 0.5;
    city(name, x, 89.0, 12.0, YELLOW);
    city(what, x, 109.0, 22.0, YELLOW);
    city("Right click to cancel", x, 125.0, 12.0, GREY);
    if heights {
        let key = |k| match keys::bound(k, false) {
            Some(Chord { key: KeyCode::KpAdd | KeyCode::Equal, held: [false, false, false] }) => "+".to_string(),
            Some(Chord { key: KeyCode::KpSubtract | KeyCode::Minus, held: [false, false, false] }) => "-".to_string(),
            _ => keys::label(k, false),
        };
        city(&format!("\"{}\" Increase Elevation", key(KeyCode::KpAdd)), x, 137.0, 12.0, GREY);
        city(&format!("\"{}\" Decrease Elevation", key(KeyCode::KpSubtract)), x, 149.0, 12.0, GREY);
        city(&format!("\"{}\" Reset Elevation", key(keys::LEVEL[0])), x, 161.0, 12.0, GREY);
    }
}

/// The labels' field (a flat piece of Int_Main_Game.tga).
fn field(x: f32, y: f32, w: f32, h: f32) -> Rect {
    let r = Rect::new(x.round(), y.round(), w, h);
    draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(54, 54, 54, 51));
    r
}

/// What stands at the end of a planned track: its price and four lines about it, or why not.
pub enum Price {
    Track { total: i64, short: bool, lines: Vec<String> },
    No(String),
}

/// `end` = the track's end on the screen, `heading` = its way there on the map; the
/// label lies back along the track, a quarter of the circle at a time.
pub fn track_price(price: &Price, end: Vec2, heading: f32) {
    let (w, h) = (260.0, 70.0);
    let (x, y) = match heading.rem_euclid(2.0 * PI) {
        a if a < PI * 0.5 => (end.x - 10.0 - w, end.y + 10.0),
        a if a < PI => (end.x + 10.0, end.y + 10.0),
        a if a < PI * 1.5 => (end.x + 10.0, end.y - 10.0 - h),
        _ => (end.x - w, end.y - h),
    };
    let r = field(x, y, w, h);
    match price {
        Price::Track { total, short, lines } => {
            let mid = r.x + w * 0.5;
            if *total > 0 {
                city(&money(*total), mid, r.y + 16.0, 16.0, if *short { RED_TEXT } else { WHITE });
            }
            for (k, l) in lines.iter().enumerate() {
                city(l, mid, r.y + 29.0 + 12.0 * k as f32, 12.0, PALE);
            }
        }
        // in a field of its own, 195 × 65 from (5, 5)
        Price::No(why) => {
            let lines = reports::wrap(why, 195.0, 16.0, Face::City);
            let top = r.y + 5.0 + (65.0 - 18.0 * lines.len() as f32) * 0.5;
            for (k, l) in lines.iter().enumerate() {
                city(l, r.x + 102.5, top + 14.0 + 18.0 * k as f32, 16.0, RED_TEXT);
            }
        }
    }
}

const RED_TEXT: Color = Color::new(1.0, 0.0, 0.0, 1.0);

/// What a depot or annex here would cost, or why there can be none: 140 × 70 with
/// its corner at the mouse.
pub fn depot_price(what: &Result<(&str, i64), String>, mouse: Vec2) {
    let r = field(mouse.x, mouse.y, 140.0, 70.0);
    let mid = r.x + 70.0;
    match what {
        Ok((name, cost)) => {
            city(name, mid, r.y + 29.0, 12.0, WHITE);
            if *cost > 0 {
                city(&money(*cost), mid, r.y + 46.0, 16.0, WHITE);
            }
        }
        Err(why) => {
            let lines = reports::wrap(why, 136.0, 12.0, Face::City);
            let top = r.y + 2.0 + (70.0 - 12.0 * lines.len() as f32) * 0.5;
            for (k, l) in lines.iter().enumerate() {
                city(l, mid, top + 9.0 + 12.0 * k as f32, 12.0, RED_TEXT);
            }
        }
    }
}

pub const PAUSED: &str = crate::windows::PAUSED;

/// The little window of a stopped game (1.1: its keys named, lower than in 1.0): its
/// place and its text. It is of the same make as the questions, so it can be moved.
pub fn paused_at() -> (Rect, String) {
    let key = |k| keys::label(k, false);
    let line = format!("Press pause button to resume play ({}/{})", key(KeyCode::P), key(KeyCode::Pause));
    let w = said(&line, 14.0, Face::Bold) + 62.0;
    let (x, y) = (((512.0 - (w * 0.5).floor()) * screen_width() / 1024.0).floor(), (50.0 * screen_height() / 768.0).floor());
    (crate::hold::moved(PAUSED, Rect::new(x + 3.0, y + 1.0, w - 6.0, 75.0)), line)
}

pub fn paused() {
    let (r, line) = paused_at();
    ui::window(r, PAUSED);
    ui::bright(&line, r.x + 12.0, r.y + 54.0);
}

/// An alert's row: its icon (a column of Int_Alert_Icons.tga) at (21, `y`), the headline and the
/// line under it. The names of railroads in the headline are in their colours. Returns the row.
pub fn alert(game: &Game, tex: &mut UiTex, icon: Option<usize>, line: &str, y: f32, mouse: Vec2) -> Rect {
    let kind = icon.unwrap_or(5);
    let (head, sub) = if icon.is_some() {
        alert_text(line, kind)
    } else {
        line.split_once('\n').map_or((line.into(), String::new()), |l| (l.0.into(), l.1.into()))
    };
    if icon.is_some() {
        alert_icon(tex, kind, vec2(21.0, y), mouse);
    }
    let end = headline(game, kind, &head, 54.0, y + 14.0);
    ui::bright(&sub, 54.0, y + 32.0);
    Rect::new(21.0, y, (end - 21.0).max(33.0 + said(&sub, 14.0, Face::Bold)), 36.0)
}

/// An alert's headline, a newspaper's in capitals, and the line under it.
pub fn alert_text(line: &str, icon: usize) -> (String, String) {
    let line = tr(line);
    let (head, under) = line.split_once('\n').unwrap_or((&line, ""));
    (if icon == 5 { head.to_uppercase() } else { head.to_string() }, under.to_string())
}

/// The button with the picture of the alert's kind.
pub fn alert_icon(tex: &mut UiTex, icon: usize, at: Vec2, mouse: Vec2) {
    let r = Rect::new(at.x, at.y, 32.0, 32.0);
    if let Some(t) = tex.tga("mainingame/alerts/Int_Alert_Icons.tga") {
        let state = if !r.contains(mouse) {
            0.0
        } else if is_mouse_button_down(MouseButton::Left) {
            2.0
        } else {
            1.0
        };
        draw_texture_ex(
            &t,
            r.x,
            r.y,
            WHITE,
            DrawTextureParams { source: Some(Rect::new(icon as f32 * 32.0, state * 32.0, 32.0, 32.0)), ..Default::default() },
        );
    }
}

/// `s` standing on `y` with the names of railroads in their colours where the original has them;
/// returns where it ends.
pub fn headline(game: &Game, icon: usize, s: &str, mut x: f32, y: f32) -> f32 {
    let mut bold = |s: &str, c: Color| {
        ui::soft(s, x, y, Face::Bold, c, ui::SHADE);
        x += said(s, 14.0, Face::Bold);
        x
    };
    let mut rest = s;
    loop {
        let next = game
            .players
            .iter()
            .enumerate()
            .filter_map(|(p, q)| rest.find(q.name.as_str()).map(|i| (i, p, q.name.len())))
            .filter(|_| matches!(icon, 0 | 1 | 9 | 10))
            .min();
        let Some((i, p, n)) = next.filter(|n| n.2 > 0) else { return bold(rest, WHITE) };
        bold(&rest[..i], WHITE);
        bold(&rest[i..i + n], ui::owner_color(p));
        rest = &rest[i + n..];
    }
}

/// Seconds a text over the map lasts.
pub const RISE: f64 = 2.0;

/// Money earned (green) or spent (red), or why something cannot be, over its place on the map: it goes up 30 px while it fades.
pub fn rising(text: &str, at: Vec2, gain: bool, age: f64) {
    let left = (1.0 - age / RISE).clamp(0.0, 1.0) as f32;
    let color = if gain { Color::new(0.0, 1.0, 0.0, left) } else { Color::new(1.0, 0.0, 0.0, left) };
    city(text, at.x, at.y - (30.0 * (1.0 - left)).floor(), 16.0, color);
}
