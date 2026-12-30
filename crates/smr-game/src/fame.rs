//! Hall of Fame and Credits, the screens of the main menu.

use crate::ui;
use crate::ui::Face;
use crate::{is_mouse_button_pressed, mouse_position, reports};
use macroquad::prelude::*;

use crate::pace::{get_frame_time, next_frame};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Places on the list.
const PLACES: usize = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    /// Retirement title ("Hobo").
    pub career: String,
    pub score: i64,
}

fn path() -> PathBuf {
    crate::save_dir().join("HallOfFame.json")
}

pub fn load() -> Vec<Entry> {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// A score goes above the first one that is not higher; ten are kept.
fn place(list: &mut Vec<Entry>, e: Entry) {
    let at = list.iter().position(|x| x.score <= e.score).unwrap_or(list.len());
    list.insert(at, e);
    list.truncate(PLACES);
}

pub fn add(e: Entry) {
    let mut list = load();
    place(&mut list, e);
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = serde_json::to_vec_pretty(&list) {
        let _ = std::fs::write(path(), b);
    }
}

/// The picture over the whole window (its top 1024×768); returns the scale each way.
pub fn backdrop(tex: &mut ui::UiTex, picture: &str) -> Vec2 {
    clear_background(Color::from_rgba(120, 125, 135, 255));
    if let Some(t) = tex.get(picture) {
        let source = Some(Rect::new(0.0, 0.0, t.width(), t.width() * 0.75));
        draw_texture_ex(
            &t,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams { source, dest_size: Some(vec2(screen_width(), screen_height())), ..Default::default() },
        );
    }
    vec2(screen_width() / 1024.0, screen_height() / 768.0)
}

/// `--main-menu-shot <png>`: saves the fifth frame, or the `--frames`-th one; true when done.
pub fn shot(frame: u32) -> bool {
    let args: Vec<String> = std::env::args().collect();
    let after = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let last = after("--frames").and_then(|n| n.parse().ok()).unwrap_or(5);
    if let Some(p) = after("--main-menu-shot").filter(|_| frame == last) {
        crate::screen_picture().export_png(p);
        crate::headless::finish();
        return true;
    }
    false
}

/// The ten best scores, until Back or Esc: the title and ten plates in the middle of the picture's
/// dark part (46 from its sides, 196 from the top, 122 from the bottom), as wide as the longest
/// entry. Only their place goes with the size of the window.
pub async fn hall(tex: &mut ui::UiTex) {
    const TITLE: f32 = 36.0;
    const ROW: f32 = 41.0;
    let list = load();
    let rows: Vec<String> = (0..PLACES)
        .map(|i| match list.get(i) {
            Some(e) => format!("{}. {} - {}({})", i + 1, e.name, e.career, smr_game::players::grouped(e.score)),
            None => format!("{}. Empty", i + 1),
        })
        .collect();
    let title = ui::said("Hall of Fame", 32.0, Face::Normal);
    let wide = rows.iter().map(|s| ui::said(s, 22.0, Face::Bold) + 32.0).fold(title.max(200.0), f32::max).ceil();
    let mut frame = 0;
    loop {
        let k = backdrop(tex, "HallOfFame_1024x768.dds");
        let mouse = Vec2::from(mouse_position());
        let x = ((screen_width() - wide) * 0.5).floor();
        let top = (421.0 * k.y - (TITLE + ROW * PLACES as f32) * 0.5).floor();
        ui::dropped("Hall of Fame", (x + (wide - title) * 0.5).floor(), top + 29.0, 32.0, Face::Normal, WHITE, ui::SHADE);
        for (i, s) in rows.iter().enumerate() {
            let r = Rect::new(x, top + TITLE + ROW * i as f32, wide, ROW);
            if i == 0 && !list.is_empty() {
                reports::skin(tex, "panel_bevel_highlighted.tga", r, [12.0, 11.0, 12.0, 11.0], ui::Fill::Stretch, WHITE);
            } else {
                reports::bevel(tex, r);
            }
            ui::dropped(s, r.x + 16.0, r.y + 28.0, 22.0, Face::Bold, reports::INK, WHITE);
        }
        let back = Rect::new((327.0 * k.x).floor(), (680.0 * k.y).floor(), (373.0 * k.x).floor(), (34.0 * k.y).floor());
        ui::push(back, "Back", 22.0, Face::Normal, true, mouse);
        frame += 1;
        if shot(frame) || is_key_pressed(KeyCode::Escape) || (is_mouse_button_pressed(MouseButton::Left) && back.contains(mouse)) {
            next_frame().await;
            return;
        }
        next_frame().await;
    }
}

/// A line of the credits: its text, colour and whether it is underlined.
fn credit_line(raw: &str) -> (String, Color, bool) {
    let (mut text, mut color, mut line) = (String::new(), WHITE, false);
    let mut rest = raw;
    while let Some((before, after)) = rest.split_once('<') {
        text.push_str(before);
        let Some((tag, after)) = after.split_once('>') else { break };
        if let Some(rgb) = tag.strip_prefix("color=") {
            let c: Vec<u8> = rgb.split(',').filter_map(|v| v.trim().parse().ok()).collect();
            if let [r, g, b] = c[..] {
                color = Color::from_rgba(r, g, b, 255);
            }
        }
        line |= tag.eq_ignore_ascii_case("u");
        rest = after;
    }
    text.push_str(rest);
    (text, color, line)
}

/// The installed game's own credits, one pixel up every 1/20 s, until they are
/// over or a key or button is pressed. Empty lines go before them, so they come from below.
pub async fn credits(install: &Path, tex: &mut ui::UiTex) {
    const LINE: f32 = 18.0;
    let bytes = std::fs::read(smr_game::files::file(install, &format!("Assets/Localization/Credits_{}.txt", smr_game::lang::code())))
        .unwrap_or_default();
    let text: String = bytes.iter().map(|&b| smr_game::lang::letter(b)).collect();
    let empty = (21.0 * screen_height() / 768.0) as usize;
    let lines: Vec<_> = std::iter::repeat_n("", empty).chain(text.lines()).map(credit_line).collect();
    lines.iter().for_each(|l| smr_game::lang::done(&l.0));
    let (mut up, mut frame) = (0.0, 0);
    // the click that opened the screen is over
    next_frame().await;
    loop {
        let k = backdrop(tex, "Load_SidCredits.dds");
        up += get_frame_time().min(0.05) * 20.0;
        let gone = (up / LINE) as usize;
        // a column 440 wide, 520 from the left and 220 from the top
        let (mid, top) = ((740.0 * k.x).floor(), (220.0 * k.y).floor() - (up % LINE).floor());
        for (i, (text, color, under)) in lines.iter().skip(gone).take((22.0 * k.y) as usize).enumerate() {
            let wide = ui::said(text, 14.0, Face::Normal);
            let (x, y) = ((mid - wide * 0.5).floor(), top + i as f32 * LINE + 13.0);
            ui::soft(text, x, y, Face::Normal, *color, Color::from_rgba(64, 64, 64, 255));
            if *under {
                draw_rectangle(x, y + 1.0, wide, 1.0, *color);
            }
        }
        frame += 1;
        if shot(frame) || gone >= lines.len() || get_last_key_pressed().is_some() || is_mouse_button_pressed(MouseButton::Left) {
            next_frame().await;
            return;
        }
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_score_goes_above_equal_ones_and_ten_stay() {
        let e = |name: &str, score| Entry { name: name.into(), career: String::new(), score };
        let mut list = Vec::new();
        for i in 0..10 {
            place(&mut list, e("old", i * 10));
        }
        place(&mut list, e("new", 50));
        assert_eq!(list.len(), 10);
        assert_eq!((list[4].name.as_str(), list[4].score, list[5].score, list[9].score), ("new", 50, 50, 10));
        place(&mut list, e("low", 5));
        assert!(list.iter().all(|x| x.name != "low"), "too low for the list");
    }

    #[test]
    fn credit_lines_lose_their_tags() {
        assert_eq!(credit_line("<color=255,235,7><u>Design</u></color>"), ("Design".into(), Color::from_rgba(255, 235, 7, 255), true));
        assert_eq!(credit_line("Sid Meier").0, "Sid Meier");
    }
}
