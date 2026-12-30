//! Maps made by players in the new game screen (ours): the list of them, and the window that
//! waits while one is unpacked.

use crate::field::{self, Sel};
use crate::options::{NO_FOLDER, OPEN_FOLDER, open_folder};
use crate::reports::clip;
use crate::saves::{self, ROW};
use crate::ui::{self, CHOSEN, UiTex};
use crate::{Behind, ask, enter_pressed, focus, hold, is_key_pressed, is_mouse_button_pressed, mouse_position, popmenu};
use macroquad::prelude::*;
use smr_game::{installers, lang, maps};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The window that says what is being unpacked, with a bar for how much of it is done.
fn unpacking(title: &str, what: &str, done: f32) {
    let r = ui::centred(384.0, 112.0);
    let c = ui::inside(r);
    ui::window(r, title);
    ui::bright(what, c.x + 4.0, c.y + 14.0);
    let bar = Rect::new(c.x + 4.0, c.y + 28.0, c.w - 8.0, 16.0);
    draw_rectangle(bar.x, bar.y, bar.w, bar.h, Color::from_rgba(20, 20, 20, 255));
    draw_rectangle(bar.x + 1.0, bar.y + 1.0, (bar.w - 2.0) * done, bar.h - 2.0, CHOSEN);
    crate::pointer::want(crate::pointer::Kind::Watch);
}

/// Waits while installers among the mods are unpacked, and says which of them cannot be.
pub async fn installers(install: &Path) {
    let _plain = smr_game::lang::plain();
    if installers::begin(install) {
        let back = Behind::new();
        while let Some((name, done)) = installers::working() {
            back.draw();
            unpacking("Mods", &format!("Unpacking {}", ui::dotted(&name, 270.0, 14.0, ui::Face::Bold)), done);
            crate::pace::next_frame().await;
        }
        back.draw();
    }
    for why in installers::trouble() {
        eprintln!("mods: {why}");
        ask("Mods", &why, &["OK"], false).await;
    }
}

/// The path that stands for the install on the map `id` ([`maps::open`]). An archive is unpacked
/// first; None when that fails, which a window has told.
pub async fn place(install: &Path, id: &str) -> Option<PathBuf> {
    let _editor = lang::editor();
    if !id.starts_with(maps::PREFIX) {
        return Some(smr_game::files::base(install));
    }
    let done = Arc::new(AtomicU32::new(0));
    let job = {
        let (install, id, done) = (install.to_path_buf(), id.to_string(), done.clone());
        std::thread::spawn(move || maps::open(&install, &id, &done))
    };
    // a map that was unpacked before is there at once
    std::thread::sleep(std::time::Duration::from_millis(30));
    if !job.is_finished() {
        let back = Behind::new();
        while !job.is_finished() {
            back.draw();
            unpacking("Player Map", "Unpacking the map...", done.load(Ordering::Relaxed) as f32 / 1000.0);
            crate::pace::next_frame().await;
        }
        back.draw();
    }
    match job.join() {
        Ok(Ok(at)) => Some(at),
        other => {
            let why = other
                .map_or_else(|_| "The archive cannot be read.".to_string(), |r| r.map_or_else(|e| format!("{e:#}"), |_| String::new()));
            eprintln!("map {id}: {why}");
            ask("File Error", &format!("{} {}", lang::tr("Failed to open the map."), lang::tr(&why)), &["OK"], false).await;
            None
        }
    }
}

/// The players' maps in a window over the screen behind it, to find one in; `now` is the one chosen
/// before. A button opens the folder they go to, and `all` is looked for again when the player comes
/// back from there. None after Cancel.
pub async fn choose(tex: &mut UiTex, all: &mut Vec<maps::Found>, now: Option<usize>) -> Option<usize> {
    let _editor = lang::editor();
    const MOST: usize = 32;
    const TITLE: &str = "Player Maps";
    let mut away = false;
    let mut back = Behind::new();
    let (mut text, mut sel) = (String::new(), Sel::new(0, 0));
    let mut chosen = now;
    let mut first = usize::MAX;
    let mut clicked = (0.0, usize::MAX);
    field::forget();
    crate::pace::next_frame().await;
    loop {
        back.draw();
        let mouse = Vec2::from(mouse_position());
        let front = crate::screen::in_front();
        if front && away {
            let was = chosen.and_then(|c| Some(all.get(c)?.id.clone()));
            *all = maps::all();
            chosen = was.and_then(|id| all.iter().position(|m| m.id == id));
        }
        away = !front;
        let r = ui::centred(500.0, (screen_height() - 80.0).min(620.0));
        hold::drag(TITLE, hold::moved(TITLE, r), mouse);
        let r = hold::moved(TITLE, r);
        let c = ui::inside(r);
        let indent = ui::said("Find:", 14., ui::Face::Bold) + 12.;
        let line = Rect::new(c.x + indent, c.y + 4.0, c.w - indent, field::HEIGHT);
        let on = focus::on(line);
        // these keys go through the list, all others to the line
        let turned = [KeyCode::Up, KeyCode::Down, KeyCode::PageUp, KeyCode::PageDown].map(field::struck);
        if on && !turned.contains(&true) && field::typed(&mut text, &mut sel, MOST) {
            first = 0;
        }
        field::picked(line, &mut text, &mut sel, on, MOST);
        let wanted = text.trim().to_lowercase();
        let rows: Vec<usize> = (0..all.len()).filter(|&i| all[i].title.to_lowercase().contains(&wanted)).collect();
        if !chosen.is_some_and(|c| rows.contains(&c)) {
            chosen = rows.first().copied();
        }
        ui::window(r, TITLE);
        ui::bright("Find:", c.x + 4.0, c.y + 18.0);
        field::draw(tex, line, &text, &mut sel, on);
        focus::first(line);
        let table = Rect::new(c.x, line.y + line.h + 6.0, c.w, c.h - line.h - 40.0);
        let (area, bar, long) = saves::view(table, rows.len());
        let shown = (area.h / ROW) as usize;
        let at = chosen.and_then(|c| rows.iter().position(|&i| i == c)).unwrap_or(0);
        if first == usize::MAX {
            first = at.saturating_sub(shown / 2);
        }
        let page = shown as i64;
        if let Some((_, by)) = turned.into_iter().zip([-1, 1, -page, page]).find(|s| s.0)
            && !rows.is_empty()
        {
            let to = (at as i64 + by).clamp(0, rows.len() as i64 - 1) as usize;
            chosen = Some(rows[to]);
            first = first.clamp((to + 1).saturating_sub(shown), to);
        }
        saves::ground(tex, table);
        // a press on a row is for the row, and does not move the window
        hold::control(table);
        saves::header(tex, Rect::new(area.x, table.y + 1.0, area.w, area.y - table.y - 1.0), "Map", false, None, vec2(-1.0, -1.0));
        first = if long { ui::scroll(tex, bar, table, rows.len(), shown, first, mouse) } else { 0 };
        let press = is_mouse_button_pressed(MouseButton::Left);
        let mut open = enter_pressed();
        clip(Some(area));
        for (k, &i) in rows.iter().enumerate().skip(first).take(shown + 1) {
            let row = Rect::new(area.x, area.y + (k - first) as f32 * ROW, area.w, ROW);
            if press && area.contains(mouse) && row.contains(mouse) {
                // twice on the same row opens it
                open |= clicked.1 == i && get_time() - clicked.0 < 0.4;
                (clicked, chosen) = ((get_time(), i), Some(i));
            }
            if chosen == Some(i) {
                ui::bar(tex, row, 0);
            }
            // A player can call their map "World" or "Money".
            let _plain = lang::plain();
            saves::cell(&all[i].title, row.x + 8.0, row.y + 16.0, chosen == Some(i));
        }
        if all.is_empty() {
            let help = "Download maps made by players (.7z files) and put them in the mods folder.";
            let lines = crate::reports::wrap(help, area.w - 16., 14., ui::Face::Normal);
            for (k, line) in std::iter::once("You have no player maps yet.").chain(lines.iter().map(String::as_str)).enumerate() {
                saves::cell(line, area.x + 8.0, area.y + 16.0 + k as f32 * ROW, false);
            }
        }
        clip(None);
        let cancel = ui::push_before(c.x + c.w - 3., c.y + c.h - 21., "Cancel");
        let ok = ui::push_before(cancel.x - 6., cancel.y, "OK");
        let folder = ui::push_before(ok.x - 10., ok.y, OPEN_FOLDER);
        let count = format!("{} {} {}", rows.len(), lang::tr("of"), all.len());
        ui::bright(&count, c.x + 4., ok.y + 14.);
        ui::button(folder, OPEN_FOLDER, mouse);
        ui::button_if(ok, "OK", chosen.is_some(), mouse);
        ui::button(cancel, "Cancel", mouse);
        open |= press && ok.contains(mouse);
        if is_key_pressed(KeyCode::Escape) || press && cancel.contains(mouse) {
            back.draw();
            return None;
        }
        if open && chosen.is_some() {
            back.draw();
            return chosen;
        }
        if press && folder.contains(mouse) && !open_folder() {
            ask("File Error", NO_FOLDER, &["OK"], false).await;
        }
        popmenu::show(tex);
        back.next().await;
    }
}
