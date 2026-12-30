//! The rules of a game (ours, `smr_game::rules`): which engines there are, and what money, the
//! world, the trains and the rivals go by. Open before a game, and in one, where it has a page more
//! for what is to happen right now (`nowui.rs`).

use crate::droplist::Boxes;
use crate::enginesui::{Filter, List};
use crate::field::{self, Sel};
use crate::nowui::Now;
use crate::ui::{self, Face, UiTex};
use crate::{Behind, enter_pressed, focus, hold, is_key_pressed, is_mouse_button_pressed, mouse_position, popmenu, reports, tips};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::lang;
use smr_game::rules::{self, Kind, Row, Rules};
use smr_game::world::{self, Difficulty};
use std::path::{Path, PathBuf};

const TITLE: &str = "Game Rules";
/// Rules that have no name.
const OWN: &str = "Custom";
const TAB_H: f32 = 27.0;
/// Ink of what only explains.
const FAINT: Color = Color::new(0.8, 0.8, 0.78, 1.0);

/// Where the rules are kept that the player gave a name.
fn folder() -> PathBuf {
    crate::save_dir().join("rules")
}

/// Rules with a name, and whether the player gave it.
type Known = (String, Rules, bool);

/// Those that come with the game, then the player's own.
fn known() -> Vec<Known> {
    let ready = rules::ready().into_iter().map(|(n, r)| (n.to_string(), r, false));
    let dir = folder();
    let own = rules::saved(&dir).into_iter().filter_map(|n| Some((n.clone(), Rules::read(&rules::file(&dir, &n)).ok()?, true)));
    ready.chain(own).collect()
}

/// Only built-in presets have translations. Keep the names players gave their rules.
pub fn setup_name(r: &Rules) -> String {
    match known().into_iter().find(|k| k.1 == *r) {
        Some((name, _, true)) => name,
        Some((name, _, false)) => lang::preset(&name).into(),
        None => lang::preset(OWN).into(),
    }
}

/// The level on Scenario Setup, with the name of the rules if it fits.
pub fn short(level: &str, rules: &Rules, name: &str, fits: impl Fn(&str) -> bool) -> String {
    if level.is_empty() || *rules == Rules::default() {
        return level.into();
    }
    let level = lang::tr(level);
    let named = format!("{name} ({level})");
    if fits(&named) {
        return named;
    }
    let custom = format!("{} ({level})", lang::preset(OWN));
    if fits(&custom) { custom } else { format!("{level} *") }
}

fn note(level: &str, name: &str, changes: usize) -> String {
    match changes {
        0 => level.into(),
        n => {
            let based = lang::filled("based on {}", lang::tr(level));
            let count = if n == 1 { lang::tr("1 change").into_owned() } else { lang::filled("{} changes", n) };
            format!("{name} ({based}), {count}")
        }
    }
}

/// What a drop-down box of the window changes.
#[derive(Clone, Copy)]
enum Slot {
    Level,
    /// All of them at once.
    Known,
    /// The number of a row, that of the player or of the rivals.
    Rule(&'static Row, usize),
}

/// What waits for OK. The level numbers are the map's, even without Train Table mode.
struct Draft {
    levels: Vec<usize>,
    difficulty: usize,
    rules: Rules,
}

impl Draft {
    fn new(levels: &[Difficulty], (difficulty, rules): (usize, &Rules), playing: bool) -> Self {
        let table = levels.get(difficulty).is_some_and(|d| d.train_table);
        let levels = (0..levels.len()).filter(|&k| !playing || k == difficulty || !table && !levels[k].train_table).collect();
        Self { levels, difficulty, rules: rules.clone() }
    }

    fn take(&mut self, slot: Slot, k: usize, all: &[Known]) {
        match slot {
            Slot::Level => {
                if let Some(&level) = self.levels.get(k) {
                    self.difficulty = level;
                }
            }
            Slot::Known => {
                if let Some(set) = all.get(k) {
                    self.rules = set.1.clone();
                }
            }
            Slot::Rule(row, side) => match row.kind {
                Kind::Two(s, f) => f(&mut self.rules)[side] = s.values[k],
                Kind::One(s, f) => *f(&mut self.rules) = s.values[k],
                Kind::Choice(_, f) => *f(&mut self.rules) = k as u8,
                Kind::Check(f) => *f(&mut self.rules) = k > 0,
            },
        }
    }

    fn finish(self, cancel: bool) -> Option<(usize, Rules)> {
        (!cancel).then_some((self.difficulty, self.rules))
    }
}

/// What this frame does in the window.
struct Frame<'a> {
    tex: &'a mut UiTex,
    slots: Vec<Slot>,
    /// The mouse, and where it is for all but the lists that are down.
    mouse: Vec2,
    idle: Vec2,
    press: bool,
}

impl Frame<'_> {
    fn clicked(&self, r: Rect) -> bool {
        self.press && r.contains(self.idle)
    }

    fn button(&mut self, r: Rect, label: &str, live: bool, about: &'static str) -> bool {
        ui::button_if(r, label, live, self.idle);
        tips::over(r, self.idle, tips::says(about));
        live && self.clicked(r)
    }

    /// A rule with its boxes from `x` on, its name at the left of `r`.
    fn rule(&mut self, boxes: &mut Boxes, row: &'static Row, r: Rect, x: f32, rules: &mut Rules) {
        let ink = if row.changed(rules) { ui::CHOSEN } else { WHITE };
        // what it is about, where there is room for it
        let about = x + 332.0;
        let room = r.x + r.w - about;
        // A longer translation may need a third line. Fall back to a tooltip on shorter screens.
        let lines = if room > 200. { reports::wrap(row.about, room, 14., Face::Normal) } else { Vec::new() };
        if !lines.is_empty() && lines.len() as f32 * 15. <= r.h {
            let top = r.y + 17.0 - 7.5 * lines.len().saturating_sub(1) as f32;
            for (k, line) in lines.iter().enumerate() {
                ui::soft(line, about, top + k as f32 * 15.0, Face::Normal, FAINT, ui::SHADE);
            }
        } else {
            tips::over(r, self.idle, tips::says(row.about));
        }
        if let Kind::Check(f) = row.kind {
            let b = Rect::new(r.x, r.y + 2.0, ui::said(row.label, 14.0, Face::Normal) + 44.0, 24.0);
            if self.clicked(b) {
                *f(rules) ^= true;
            }
            ui::check(self.tex, b, "", *f(rules), self.idle);
            ui::soft(row.label, b.x + 30.0, b.y + 16.0, Face::Normal, ink, ui::SHADE);
            return;
        }
        ui::soft(row.label, r.x + 6.0, r.y + 18.0, Face::Bold, ink, ui::SHADE);
        let (rows, at): (Vec<String>, Vec<usize>) = match row.kind {
            Kind::Two(s, f) => (s.values.iter().map(|v| s.said(*v)).collect(), f(rules).iter().map(|v| s.at(*v)).collect()),
            Kind::One(s, f) => (s.values.iter().map(|v| s.said(*v)).collect(), vec![s.at(*f(rules))]),
            Kind::Choice(all, f) => (all.iter().map(|s| s.to_string()).collect(), vec![usize::from(*f(rules))]),
            Kind::Check(_) => return,
        };
        // one box is as wide as the two of another row
        let wide = if at.len() > 1 { 150.0 } else { 316.0 };
        for (side, at) in at.into_iter().enumerate() {
            let b = Rect::new(x + side as f32 * 166.0, r.y, wide, ui::COMBO);
            boxes.one(self.tex, b, rows.clone(), at, true, self.mouse);
            self.slots.push(Slot::Rule(row, side));
        }
    }
}

/// Gives the level and rules chosen, None after Cancel. The actions on Right Now take effect at once.
pub async fn choose(
    tex: &mut UiTex,
    install: &Path,
    metric: bool,
    levels: &[Difficulty],
    start: (usize, &Rules),
    mut game: Option<&mut Game>,
) -> Option<(usize, Rules)> {
    let engines = world::engines(install).unwrap_or_default();
    let _editor = lang::editor();
    let mut draft = Draft::new(levels, start, game.is_some());
    let mut f = Filter::default();
    let mut all = known();
    let every: Vec<usize> = (0..engines.len()).collect();
    let mut list = List::new(&engines, &every, |e| (e.cost, e.maintenance), &world::brought_engines(install), metric);
    let mut boxes = Boxes::default();
    let mut now = Now::default();
    let mut tab = 0;
    let names: Vec<&str> =
        std::iter::once("Engines").chain(rules::PAGES.iter().map(|p| p.0)).chain(game.as_ref().map(|_| "Right Now")).collect();
    macroquad::rand::srand(macroquad::miniquad::date::now() as u64);
    let mut back = Behind::new();
    field::forget();
    crate::pace::next_frame().await;
    loop {
        back.draw();
        let mouse = Vec2::from(mouse_position());
        let r = ui::centred((screen_width() - 40.0).min(900.0), (screen_height() - 40.0).min(680.0));
        hold::drag(TITLE, hold::moved(TITLE, r), mouse);
        let r = hold::moved(TITLE, r);
        let c = ui::inside(r);
        ui::window_over(r, TITLE, 248);
        let list_page = tab == 0;
        let used = if list_page { &mut list.boxes } else { &mut boxes };
        let idle = used.begin(mouse);
        let busy = used.busy();
        let press = !busy && is_mouse_button_pressed(MouseButton::Left);
        let mut frame = Frame { tex: &mut *tex, slots: Vec::new(), mouse, idle, press };
        let rules = &mut draft.rules;
        // the tabs; one with rules that are not those of a plain game has a star
        let page = Rect::new(c.x, c.y + 34.0 + TAB_H - 3.0, c.w, c.h - 34.0 - TAB_H + 3.0 - 32.0);
        ui::tab_page(frame.tex, page);
        let mut x = c.x;
        let mut turned = None;
        for (k, name) in names.iter().enumerate() {
            let star = match k {
                0 => rules::ENGINES.iter().any(|r| r.changed(rules)) || rules.off.iter().any(|o| !o.is_empty()),
                k => rules::PAGES.get(k - 1).is_some_and(|p| p.1.iter().any(|r| r.changed(rules))),
            };
            let name = lang::tr(name);
            let name = if star { format!("{name} *") } else { name.into_owned() };
            let t = Rect::new(x, c.y + 34.0, ui::said(&name, 14.0, Face::Bold) + 27.0, TAB_H);
            x += t.w;
            ui::tab(frame.tex, t, &name, k == tab, idle);
            if frame.clicked(t) && k != tab {
                turned = Some(k);
            }
        }
        let p = Rect::new(page.x + 12.0, page.y + 14.0, page.w - 24.0, page.h - 26.0);
        if list_page {
            const LOW: f32 = 62.0;
            list.show(frame.tex, Rect::new(p.x, p.y, p.w, p.h - LOW), &mut f, Some(rules), idle);
            let y = p.y + p.h - LOW + 10.0;
            // for all in sight at once
            let (seen, total) = list.count();
            for (side, who) in ["You", "Rivals"].into_iter().enumerate() {
                let at = p.x + 4.0 + side as f32 * p.w / 2.;
                let on = total - engines.iter().filter(|e| rules.off[side].contains(&e.name)).count();
                ui::bright(&format!("{}: {on} {} {total}", lang::tr(who), lang::tr("of")), at, y + 14.0);
                let clear = ui::push_before(at + p.w / 2. - 14., y, "Clear All");
                let tick = ui::push_before(clear.x - 6., y, "Select All");
                if frame.button(tick, "Select All", seen > 0, "Select all engines listed above.") {
                    for id in list.ids_in_sight() {
                        rules.off[side].remove(id);
                    }
                }
                if frame.button(clear, "Clear All", seen > 0, "Clear all engines listed above.") {
                    rules.off[side].extend(list.ids_in_sight().cloned());
                }
            }
            let [every, years] = &rules::ENGINES;
            frame.rule(&mut list.boxes, every, Rect::new(p.x, y + 26.0, 290.0, 26.0), p.x + 290.0, rules);
            frame.rule(&mut list.boxes, years, Rect::new(p.x + 330.0, y + 26.0, 440.0, 26.0), p.x + 490.0, rules);
        } else if let Some((_, rows)) = rules::PAGES.get(tab - 1) {
            let x = p.x + 215.0;
            // whose number stands where
            let two = rows.iter().any(|r| matches!(r.kind, Kind::Two(..)));
            if two {
                ui::bright("You", x + 6.0, p.y + 12.0);
                ui::bright("Rivals", x + 172.0, p.y + 12.0);
            }
            let top = p.y + if two { 22.0 } else { 6.0 };
            let line = ((p.y + p.h - top) / rows.len() as f32).min(50.).floor();
            for (k, row) in rows.iter().enumerate() {
                frame.rule(&mut boxes, row, Rect::new(p.x, top + k as f32 * line, p.w, line), x, rules);
            }
        } else if let Some(g) = game.as_deref_mut() {
            now.show(frame.tex, &mut boxes, p, g, idle, mouse, press);
        }
        // all of them by a name
        let at = all.iter().position(|k| k.1 == *rules);
        let mut rows: Vec<String> = all.iter().map(|(name, _, own)| if *own { name.clone() } else { lang::preset(name).into() }).collect();
        if at.is_none() {
            rows.push(lang::preset(OWN).into());
        }
        let used = if list_page { &mut list.boxes } else { &mut boxes };
        ui::bright("Level", c.x + 6.0, c.y + 18.0);
        let level = levels.get(draft.difficulty);
        let left = c.x + 14. + ui::said("Level", 14., Face::Bold);
        let level_width = levels.iter().map(|d| ui::said(&d.name, 14., Face::Bold) + 40.).fold(150., f32::max);
        let b = Rect::new(left, c.y + 1., level_width.min(205.), ui::COMBO);
        let labels = draft.levels.iter().map(|&k| levels[k].name.clone()).collect();
        let selected = draft.levels.iter().position(|&k| k == draft.difficulty).unwrap_or(0);
        used.one(frame.tex, b, labels, selected, draft.levels.len() > 1, mouse);
        tips::over(b, idle, level.map_or(tips::NOTHING, tips::difficulty));
        frame.slots.push(Slot::Level);
        let mut right = c.x + c.w - 3.;
        let [surprise_at, reset_at, delete_at, save_at] = ["Surprise Me", "Reset", "Delete", "Save As..."].map(|label| {
            let button = ui::push_before(right, c.y + 4., label);
            right = button.x - 6.;
            button
        });
        let label = b.x + b.w + 12.;
        ui::bright("Rules", label, c.y + 18.);
        let start = label + ui::said("Rules", 14., Face::Bold) + 8.;
        let presets = Rect::new(start, b.y, right - start - 6., ui::COMBO);
        let rule_name = rows[at.unwrap_or(all.len())].clone();
        used.names(frame.tex, presets, rows, at.unwrap_or(all.len()), true, mouse);
        frame.slots.push(Slot::Known);
        let own = at.filter(|&k| all[k].2);
        let keep = frame.button(save_at, "Save As...", true, "Save these rules to use them in other games.");
        let delete = frame.button(delete_at, "Delete", own.is_some(), "Delete these saved rules.");
        let reset = frame.button(reset_at, "Reset", at != Some(0), "Go back to the standard rules.");
        let surprise = frame.button(surprise_at, "Surprise Me", true, "Pick a few random rules. Click again for new ones.");
        // what is left to say, and the way out
        let low = c.y + c.h - 21.0;
        let left = [0, 1].map(|side| engines.iter().any(|e| !rules.off[side].contains(&e.name)));
        let enough = left == [true; 2];
        let cancel = ui::push_before(c.x + c.w - 3., low, "Cancel");
        let ok = ui::push_before(cancel.x - 6., low, "OK");
        let note = if enough {
            let text = note(level.map_or("", |d| &d.name), &rule_name, rules.changes());
            ui::dotted(&text, ok.x - c.x - 15., 14.0, Face::Bold)
        } else {
            "Select at least one engine for you and one for the rivals.".to_string()
        };
        ui::soft(&note, c.x + 6.0, low + 14.0, Face::Bold, if enough { WHITE } else { ui::CHOSEN }, ui::SHADE);
        ui::button_if(ok, "OK", enough, idle);
        ui::button(cancel, "Cancel", idle);
        let (done, gone) = (enough && frame.clicked(ok), frame.clicked(cancel));
        let slots = frame.slots;
        let took = if list_page { list.end(tex, &mut f) } else { boxes.end(tex, mouse) };
        // the page of a running game has its boxes before Level and Rules
        let took = took.and_then(|(k, v)| match game.as_deref_mut().filter(|_| tab > rules::PAGES.len()) {
            Some(g) => now.took(k, v, g),
            None => Some((k, v)),
        });
        if let Some((slot, k)) = took
            && let Some(&slot) = slots.get(slot)
        {
            draft.take(slot, k, &all);
        }
        popmenu::show(tex);
        tips::show(mouse, tex);
        if reset {
            draft.rules = Rules::default();
        }
        if surprise {
            draft.rules = draft.rules.surprise(|n| crate::monkey::draw().unwrap_or_else(|| macroquad::rand::rand() as usize) % n.max(1));
        }
        if let Some(k) = turned {
            (tab, boxes, list.boxes) = (k, Boxes::default(), Boxes::default());
        }
        if keep {
            let start = own.map_or(String::new(), |k| all[k].0.clone());
            if let Some(name) = name(tex, &start, &all).await {
                if let Err(e) = draft.rules.write(&rules::file(&folder(), &name)) {
                    crate::ask(TITLE, &format!("{}\n{e}", lang::tr("The rules could not be saved.")), &["OK"], true).await;
                }
                all = known();
            }
        }
        if let Some(k) = own.filter(|_| delete)
            && crate::ask_yes(TITLE, &lang::filled("Do you want to delete the rules \"{}\"?", &all[k].0)).await
        {
            let _ = std::fs::remove_file(rules::file(&folder(), &all[k].0));
            all = known();
        }
        if keep || delete {
            // the key that closed the other window is not for this one
            back.next().await;
            continue;
        }
        let cancel = gone || !busy && is_key_pressed(KeyCode::Escape) && !field::escaped();
        if cancel || done || enough && !busy && enter_pressed() {
            back.draw();
            return draft.finish(cancel);
        }
        back.next().await;
    }
}

/// Names that Windows keeps for itself.
const TAKEN: [&str; 6] = ["con", "prn", "aux", "nul", "com1", "lpt1"];

/// A name to keep the rules under, beginning with `start`; None after Cancel.
async fn name(tex: &mut UiTex, start: &str, all: &[Known]) -> Option<String> {
    const MOST: usize = 32;
    let mut back = Behind::new();
    let mut text = start.to_string();
    let mut sel = Sel::new(0, text.chars().count());
    field::forget();
    crate::pace::next_frame().await;
    loop {
        back.draw();
        let mouse = Vec2::from(mouse_position());
        let r = hold::moved("Save Rules", ui::centred(420.0, 150.0));
        hold::drag("Save Rules", r, mouse);
        let c = ui::inside(r);
        let indent = ui::said("Name", 14., Face::Bold) + 14.;
        let line = Rect::new(c.x + indent, c.y + 4., c.w - indent - 2., field::HEIGHT);
        let on = focus::on(line);
        if on {
            field::typed(&mut text, &mut sel, MOST);
        }
        field::picked(line, &mut text, &mut sel, on, MOST);
        ui::window_over(r, "Save Rules", 248);
        ui::bright("Name", c.x + 6.0, c.y + 25.0);
        field::draw(tex, line, &text, &mut sel, on);
        focus::first(line);
        let name: String = text.chars().filter(|c| c.is_alphanumeric() || " -_()'".contains(*c)).collect();
        let name = name.trim().to_string();
        let lower = name.to_lowercase();
        let same = all.iter().find(|k| k.0.to_lowercase() == lower);
        // Switching languages must not lock the player out of an existing file.
        let reserved = |key: &str| lang::preset(key).to_lowercase() == lower;
        let taken = same.is_some_and(|k| !k.2)
            || name == OWN
            || TAKEN.contains(&lower.as_str())
            || same.is_none() && (reserved(OWN) || all.iter().any(|(key, _, own)| !own && reserved(key)));
        let note = if taken {
            "This name is taken. Choose another one."
        } else if same.is_some() {
            "This will overwrite your saved rules with the same name."
        } else {
            ""
        };
        for (k, text) in reports::wrap(note, c.w - 12., 14., Face::Normal).iter().enumerate() {
            ui::soft(text, c.x + 6., c.y + 54. + 16. * k as f32, Face::Normal, WHITE, ui::SHADE);
        }
        let cancel = ui::push_before(c.x + c.w - 3., c.y + c.h - 21., "Cancel");
        let ok = ui::push_before(cancel.x - 6., cancel.y, "OK");
        let live = !name.is_empty() && !taken;
        ui::button_if(ok, "OK", live, mouse);
        ui::button(cancel, "Cancel", mouse);
        popmenu::show(tex);
        let press = |b: Rect| is_mouse_button_pressed(MouseButton::Left) && b.contains(mouse);
        if is_key_pressed(KeyCode::Escape) || press(cancel) {
            back.draw();
            return None;
        }
        if live && (press(ok) || enter_pressed()) {
            back.draw();
            // as it was written before, or there would be two files where capitals count
            return Some(same.map_or(name, |k| k.0.clone()));
        }
        back.next().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_and_rules_wait_for_ok() {
        let levels = [Difficulty::investor(), Difficulty { train_table: true, ..Difficulty::investor() }];
        let plain = Rules::default();
        let sets = [("My rules".into(), Rules { any_year: true, ..plain.clone() }, true)];
        let edit = |cancel| {
            let mut draft = Draft::new(&levels, (0, &plain), false);
            draft.take(Slot::Known, 0, &sets);
            draft.take(Slot::Level, 1, &sets);
            draft.finish(cancel)
        };
        assert_eq!(edit(true), None);
        assert_eq!(edit(false), Some((1, sets[0].1.clone())));
        assert_eq!(plain, Rules::default());
    }

    #[test]
    fn another_level_keeps_the_rules_and_reset_keeps_the_level() {
        let levels = [Difficulty::investor(), Difficulty { name: "Mogul".into(), ..Difficulty::investor() }];
        let changed = Rules { any_year: true, speed: 2.0, ..Rules::default() };
        let mut draft = Draft::new(&levels, (0, &changed), false);
        draft.take(Slot::Level, 1, &[]);
        assert_eq!((draft.difficulty, draft.rules.clone()), (1, changed));
        // Reset, as the window does it
        draft.rules = Rules::default();
        assert_eq!(draft.finish(false), Some((1, Rules::default())));
    }

    #[test]
    fn map_levels_keep_their_order_in_play() {
        let levels = [
            Difficulty::investor(),
            Difficulty { train_table: true, ..Difficulty::investor() },
            Difficulty { name: "Test".into(), ..Difficulty::investor() },
        ];
        let rules = Rules::default();
        assert_eq!(Draft::new(&levels, (1, &rules), false).levels, [0, 1, 2]);
        assert_eq!(Draft::new(&levels, (1, &rules), true).levels, [1]);
        let mut draft = Draft::new(&levels, (0, &rules), true);
        assert_eq!(draft.levels, [0, 2]);
        draft.take(Slot::Level, 1, &[]);
        draft.take(Slot::Rule(&rules::ENGINES[1], 0), 1, &[]);
        assert_eq!(draft.finish(false), Some((2, Rules { sold_for: 10.0, ..rules })));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn setup_translates_the_level_and_preset_before_measuring() {
        lang::speak(&smr_game::world::install_dir(), "DEU");
        let (_, rules) = &rules::ready()[1];
        let label = short("Financier", rules, &setup_name(rules), |s| s == "Leichtes Geld (Finanzier)");
        assert_eq!(label, "Leichtes Geld (Finanzier)");
        assert_eq!(short("Financier", rules, "My rules", |_| true), "My rules (Finanzier)");
        assert_eq!(short("Financier", rules, "My rules", |s| s.starts_with("Individuell")), "Individuell (Finanzier)");
    }

    #[test]
    fn the_closed_list_and_the_foot_of_the_window() {
        let plain = Rules::default();
        assert_eq!(short("Mogul", &plain, "Standard", |_| true), "Mogul");
        assert_eq!(note("Mogul", "Standard", plain.changes()), "Mogul");
        let mut changed = Rules { any_year: true, ..plain };
        assert_eq!(note("Mogul", OWN, changed.changes()), "Custom (based on Mogul), 1 change");
        changed.speed = 2.0;
        changed.off[0].insert("A".into());
        assert_eq!(short("Mogul", &changed, OWN, |_| true), "Custom (Mogul)");
        assert_eq!(note("Mogul", OWN, changed.changes()), "Custom (based on Mogul), 3 changes");
        assert_eq!(short("Mogul", &changed, "Mine", |_| true), "Mine (Mogul)");
        assert_eq!(short("Mogul", &changed, "A long name", |s| s.len() <= 14), "Custom (Mogul)");
        assert_eq!(short("Mogul", &changed, "A long name", |_| false), "Mogul *");
        assert_eq!(note("Mogul", "Mine", changed.changes()), "Mine (based on Mogul), 3 changes");
        let (name, preset) = &rules::ready()[1];
        assert_eq!(note("Mogul", name, preset.changes()), "Easy Money (based on Mogul), 4 changes");
    }
}
