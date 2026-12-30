//! New game screen: scenario (with its map thumbnail), difficulty and rivals.

use crate::{focus, is_mouse_button_pressed, mouse_position, popmenu};
use macroquad::prelude::*;

use crate::droplist::{self, DropList};
use crate::pace::next_frame;
use crate::reel::Reel;
use crate::reports;
use crate::tips;
use crate::ui::{self, Face, Fill};
use crate::updates;
use smr_game::goals::Era;
use smr_game::landscape::Layout;
use smr_game::{maps, world};
use std::path::{Path, PathBuf};

pub struct Setup {
    /// A folder of the game's scenarios, or a player's map (`maps::PREFIX`).
    pub folder: String,
    pub difficulty: usize,
    /// Routing Difficulty Level: 0 Easy, 1 Medium.
    pub routing: u8,
    pub rivals: usize,
    /// The exact layout shown in Scenario Setup, including the generation seed.
    pub layout: Layout,
    /// Start (month, year) and End Year, from the eras.
    pub start: Option<(u32, u32)>,
    pub end_year: Option<u32>,
    /// Test mode: unlimited cash (ours).
    pub unlimited: bool,
    /// What the game goes by (ours).
    pub rules: smr_game::rules::Rules,
}

struct Entry {
    folder: String,
    place: PathBuf,
    name: String,
    thumb: Option<Texture2D>,
    eras: Vec<Era>,
    /// szSubtitle of the scenario.
    subtitle: String,
    /// szDescription of the scenario.
    description: String,
    currency: String,
}

impl Entry {
    /// `install` may stand for a player's map.
    fn new(install: &Path, folder: String) -> Option<Self> {
        let files = world::ScenarioFiles::find(install, &folder).ok()?;
        let tree = world::read_xml(&files.xml).ok()?.tree;
        let name = tree.value("szMapName").filter(|n| !n.is_empty()).unwrap_or(&folder).to_string();
        let thumb = files.thumbnail().and_then(|p| std::fs::read(p).ok()).and_then(|b| smr_game::dds::decode(&b).ok()).map(|img| {
            let t = Texture2D::from_rgba8(img.width as u16, img.height as u16, &img.pixels);
            t.set_filter(FilterMode::Linear);
            t
        });
        let eras = smr_game::goals::parse_eras(&tree, &[]);
        let text = |k: &str| tree.value(k).map(str::to_string).unwrap_or_default();
        let (subtitle, description) = (text("szSubtitle"), text("szDescription").trim().to_string());
        let currency = world::currency(&tree);
        Some(Self { folder, place: install.to_path_buf(), name, thumb, eras, subtitle, description, currency })
    }
}

/// The place of a scenario on the list: by its file name,
/// RRT_Scenario_01 to 07, then the multiplayer ones, MP01 to 08.
fn order(install: &Path, folder: &str) -> String {
    let file = world::scenario_file(install, folder).ok();
    file.and_then(|f| f.file_name().and_then(|n| n.to_str()).map(str::to_string)).unwrap_or_default()
}

/// Room for a line of the description and the objectives (as the lines break in the original).
const WIDE: f32 = 410.0;

/// The end era after Start Year became that of era `first`: if it ended before that year, the
/// first that ends after it.
fn end_for(eras: &[Era], first: usize, last: usize) -> usize {
    let (Some(start), Some(end)) = (eras.get(first).map(|e| e.begin.1), eras.get(last).map(|e| e.end.1)) else { return last };
    if end >= start { last } else { eras.iter().position(|e| e.end.1 > start).unwrap_or(last) }
}

/// The start era after End Year became that of era `last`: if it began after that year, the last
/// that begins before it.
fn start_for(eras: &[Era], first: usize, last: usize) -> usize {
    let (Some(start), Some(end)) = (eras.get(first).map(|e| e.begin.1), eras.get(last).map(|e| e.end.1)) else { return first };
    if end >= start { first } else { eras.iter().rposition(|e| e.begin.1 < end).unwrap_or(first) }
}

/// One drop-down of the setup bar.
#[derive(Clone, Copy, PartialEq)]
enum Combo {
    Start,
    End,
    Difficulty,
    Routing,
    Ai,
    Size,
    Placement,
}

/// Scenario Setup (live screenshot of the original, 1920×1080; unscaled, centred): on brushed
/// grey under a "Scenario Setup" plate, the scenario window (< name > with its years, the
/// description below), the objectives window, the framed map, the dark controls bar (Start Year,
/// End Year, Difficulty, Routing Difficulty Level, Number of AI Players, two Randomize
/// boxes) and Ok / Cancel. Last choices are kept like the original's Settings.ini Last*.
/// The eras chosen last are kept even with Cancel.
/// `None` = Cancel (back to the main menu).
pub async fn new_game(install: &Path, tex: &mut ui::UiTex, seed: u32) -> Option<Setup> {
    let mut preview = crate::map_preview::Preview::default();
    // the tutorial has a button of its own in the main menu
    let own = world::scenarios(install).into_iter().filter(|s| s.0 != "Tutorial");
    let mut list: Vec<Entry> = own.filter_map(|(folder, _)| Entry::new(install, folder)).collect();
    if list.is_empty() {
        return None;
    }
    list.sort_by_cached_key(|e| order(install, &e.folder));
    // the maps made by players stand behind the game's own once they are opened
    let mut theirs = maps::all();
    let mut opts = crate::options::Options::load();
    if opts.last_scenario.starts_with(maps::PREFIX) && theirs.iter().any(|m| m.id == opts.last_scenario) {
        if let Some(at) = crate::mapsui::place(install, &opts.last_scenario).await {
            list.extend(Entry::new(&at, opts.last_scenario.clone()));
        } else {
            // said once, not every time this window opens
            opts.last_scenario.clear();
            opts.save();
        }
    }
    let mut pick = list.iter().position(|e| e.folder == opts.last_scenario).unwrap_or(0);
    let mut place = list[pick].place.clone();
    let mut levels = world::load_difficulties(&place);
    let mut chosen = opts.last_difficulty;
    let mut routing = opts.last_routing.min(1);
    let mut rivals = opts.last_ai.min(smr_game::players::MAX_RIVALS);
    let mut size = (opts.last_size as usize).min(2);
    let mut enhanced_sites = opts.last_enhanced_sites;
    let mut random = [opts.last_land, opts.last_cities];
    let mut unlimited = false;
    let mut rules = opts.last_rules.clone().tidy();
    let mut rules_name = crate::rulesui::setup_name(&rules);
    // era indices of Start Year and End Year; one past the scenario's last era means the first
    let (mut first, mut last) = (opts.last_start, opts.last_end);
    let eras = list.get(pick).map_or(&[][..], |e| &e.eras);
    for era in [&mut first, &mut last] {
        *era = if *era < eras.len() { *era } else { 0 };
    }
    first = start_for(eras, first, last);
    // the box that the keys go to, and its list
    let mut held: Option<usize> = None;
    let mut down = DropList::SHUT;
    let args: Vec<String> = std::env::args().collect();
    let shot = args.iter().position(|a| a == "--menu-shot").and_then(|i| args.get(i + 1)).cloned();
    let rules_shot = shot.is_some() && args.windows(2).any(|a| a[0] == "--window" && a[1] == "rules");
    let mut frame = 0;
    // rows scrolled away of the description and the objectives
    let mut rolled = [0usize; 2];
    loop {
        let (sw, sh) = (screen_width(), screen_height());
        let (ox, oy) = (((sw - 1034.0) * 0.5).round(), ((sh - 692.0) * 0.5 + 11.0).round().max(30.0));
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(ox + x, oy + y, w, h);
        let mouse = Vec2::from(mouse_position());
        let click = is_mouse_button_pressed(MouseButton::Left);
        let clicked = |r: Rect| click && r.contains(mouse);
        // background with a shine down its middle and a riveted frame, title plate
        clear_background(Color::from_rgba(150, 152, 156, 255));
        let whole = Rect::new(0.0, 0.0, sw, sh);
        focus::window(whole, "Scenario Setup");
        reports::skin(tex, "scenariosetup/scenario_graytile.tga", whole, [3.0; 4], Fill::Tile, WHITE);
        if let Some(t) = tex.tga("panel_frame.tga") {
            ui::nine(&t, Rect::new(0.0, 0.0, t.width(), t.height()), whole, [48.0; 4], Fill::None, WHITE);
        }
        if let Some(t) = tex.tga("shine_v.tga") {
            ui::shine(&t, whole);
        }
        let wide = (ui::said("Scenario Setup", 14.0, Face::Bold) + 76.0).max(188.0).round();
        let plate = Rect::new((sw * 0.5 - wide * 0.5).round(), 0.0, wide, 32.0);
        reports::skin(tex, "scenariosetup/scenario_plate.tga", plate, [33.0, 0.0, 33.0, 0.0], Fill::Tile, WHITE);
        metal("Scenario Setup", plate.x + plate.w * 0.5, 17.0, 14.0, Face::Bold);
        let e = &list[pick];
        // A player's map can have its own levels and engines.
        if e.place != place {
            place.clone_from(&e.place);
            levels = world::load_difficulties(&place);
        }
        let mut difficulty = chosen.min(levels.len().saturating_sub(1));
        // a player's map is as large as it was made
        let own = e.folder.starts_with(maps::PREFIX);
        size = if own { 0 } else { size };
        smr_game::players::set_currency(&e.currency);
        let n = e.eras.len();
        first = first.min(n.saturating_sub(1));
        last = last.min(n.saturating_sub(1));
        // no rivals and no eras in Train Table mode; its 0 rivals stay when the level is another
        // again
        let train_table = levels.get(difficulty).is_some_and(|l| l.train_table);
        if train_table {
            rivals = 0;
        }
        // scenario window: < name / years >, description
        let win = at(2.0, 0.0, 475.0, 288.0);
        reports::skin(tex, "scenariosetup/scenario_namewin.tga", win, [28.0, 63.0, 28.0, 15.0], Fill::Tile, WHITE);
        let prev = at(26.0, 7.0, 60.0, 38.0);
        let next = at(394.0, 7.0, 60.0, 38.0);
        metal(&e.name, win.x + win.w * 0.5, win.y + 23.0, 22.0, Face::Normal);
        metal(&e.subtitle, win.x + win.w * 0.5, win.y + 41.0, 14.0, Face::Normal);
        let desc = at(12.0, 60.0, 450.0, 219.0);
        let about = reports::wrap(&e.description, WIDE, 14.0, Face::Normal);
        rolled[0] = ui::scroll(tex, at(446.0, 58.0, 16.0, 221.0), desc, about.len(), 13, rolled[0], mouse);
        for (i, line) in about.iter().skip(rolled[0]).take(13).enumerate() {
            ui::soft(line, desc.x + 9.0, desc.y + 14.0 + i as f32 * 16.0, Face::Normal, reports::INK, WHITE);
        }
        // objectives of the chosen eras
        let goals = at(2.0, 295.0, 475.0, 252.0);
        reports::skin(tex, "scenariosetup/scenario_descriptionwin.tga", goals, [21.0, 21.0, 21.0, 21.0], Fill::Tile, WHITE);
        let mut rows = Vec::new();
        for era in e.eras.iter().skip(first).take(last + 1 - first.min(last + 1)) {
            rows.push(format!("By {}:", era.end.1));
            for c in &era.conditions {
                rows.extend(reports::wrap(&format!("- {}", c.text), WIDE, 14.0, Face::Normal));
            }
            rows.push(String::new());
        }
        rows.pop();
        //
        if train_table {
            rows = vec!["No event conditions in Train Table mode.".into()];
        } else if rows.is_empty() {
            rows.push("No Event Conditions".into());
        }
        rolled[1] = ui::scroll(tex, at(444.0, 312.0, 16.0, 219.0), goals, rows.len(), 13, rolled[1], mouse);
        for (i, line) in rows.iter().skip(rolled[1]).take(13).enumerate() {
            ui::soft(line, goals.x + 21.0, goals.y + 29.0 + i as f32 * 16.0, Face::Normal, reports::INK, WHITE);
        }
        // the map
        let frame_r = at(485.0, 0.0, 549.0, 547.0);
        reports::skin(tex, "featuretrain/topwindow.tga", frame_r, [51.0; 4], Fill::Tile, WHITE);
        let map = at(501.0, 16.0, 517.0, 515.0);
        let layout = Layout { seed, land: random[0], cities: random[1], size: size as u8, ..Layout::default() }
            .with_enhanced_sites(&e.folder, enhanced_sites);
        let pointer = if down.is_down() { Vec2::NEG_ONE } else { mouse };
        let ready = if let Some(t) = crate::map_preview::artwork(layout, e.thumb.as_ref()) {
            draw_texture_ex(t, map.x, map.y, WHITE, DrawTextureParams { dest_size: Some(vec2(map.w, map.h)), ..Default::default() });
            true
        } else {
            preview.draw(&e.place, &e.folder, layout, map, pointer)
        };
        // the controls bar
        let bar = at(0.0, 550.0, 1034.0, 121.0);
        for (x, w) in [(0.0, 238.0), (238.0, 467.0), (705.0, 329.0)] {
            reports::skin(
                tex,
                "scenariosetup/scenario_darkpanel.tga",
                Rect::new(bar.x + x, bar.y, w, bar.h),
                [20.0, 15.0, 20.0, 15.0],
                Fill::Tile,
                WHITE,
            );
        }
        // Leave a gap before Map Size even with the longer Spanish routing label.
        let routing_label = "Routing Difficulty Level:";
        let column = (524.0 - 12.0 - ui::said(routing_label, 14.0, Face::Bold)).clamp(248.0, 281.0);
        for (label, x, y) in [
            ("Start Year", 76.0, 21.0),
            ("End Year", 76.0, 78.0),
            ("Difficulty:", column, 21.0),
            (routing_label, column, 78.0),
            ("Map Size:", 524.0, 78.0),
            ("Number of AI Players:", 524.0, 21.0),
        ] {
            let (x, y) = (bar.x + x, bar.y + y);
            ui::bright(label, x, y);
        }
        let start_years: Vec<String> = e.eras.iter().map(|x| x.begin.1.to_string()).collect();
        let end_years: Vec<String> = e.eras.iter().map(|x| x.end.1.to_string()).collect();
        let routes = vec!["Easy".to_string(), "Medium".to_string()];
        let ais: Vec<String> = (0..=smr_game::players::MAX_RIVALS).map(|i| i.to_string()).collect();
        let sizes: Vec<String> =
            ["Original", "Large (1.5x)", "Huge (2x)"].into_iter().take(if own { 1 } else { 3 }).map(String::from).collect();
        let enhanced = Layout::has_enhanced_sites(&e.folder);
        let fixed = !random[0] && !random[1];
        let placement = if !fixed {
            vec!["Randomized map".to_string()]
        } else if !enhanced {
            vec!["Original city placement".to_string()]
        } else {
            vec!["Original city placement".to_string(), "Enhanced city placement".to_string()]
        };
        let selected = usize::from(fixed && enhanced && enhanced_sites);
        // Custom rules show both the rule set and the difficulty in the closed box.
        let level_width = if rules == Default::default() {
            levels.iter().map(|d| ui::said(&d.name, 14., Face::Bold) + 40.).fold(162., f32::max).min(511.0 - column)
        } else {
            511.0 - column
        };
        let combos = [
            (Combo::Start, at(77.0, 579.0, 84.0, ui::COMBO), start_years, first),
            (Combo::End, at(77.0, 636.0, 84.0, ui::COMBO), end_years, last),
            (
                Combo::Difficulty,
                at(column + 1.0, 579.0, level_width, ui::COMBO),
                levels.iter().map(|d| d.name.clone()).collect(),
                difficulty,
            ),
            (Combo::Routing, at(column + 1.0, 636.0, 162.0, ui::COMBO), routes, routing),
            (Combo::Ai, at(525.0, 579.0, 137.0, ui::COMBO), ais, rivals),
            (Combo::Size, at(525.0, 636.0, 137.0, ui::COMBO), sizes, size),
            (Combo::Placement, at(738.0, 554.0, 261.0, ui::COMBO), placement, selected),
        ];
        let live = |k: usize| {
            !combos[k].2.is_empty()
                && match combos[k].0 {
                    Combo::Placement => enhanced && fixed,
                    Combo::Start | Combo::End | Combo::Ai => !train_table,
                    _ => true,
                }
        };
        if held.is_some_and(|k| !live(k)) {
            held = None;
            down = DropList::SHUT;
        }
        let was_down = held.is_some_and(|k| down.holds(combos[k].1, combos[k].2.len(), mouse));
        let idle = if was_down { Vec2::NEG_ONE } else { mouse };
        for (k, (kind, r, items, sel)) in combos.iter().enumerate() {
            let how = if !live(k) {
                ui::Combo::Off
            } else if held == Some(k) {
                down.state(*r, mouse)
            } else {
                DropList::SHUT.state(*r, idle)
            };
            let plain = items.get(*sel).map_or("", String::as_str);
            if *kind == Combo::Difficulty && how != ui::Combo::Open {
                let width = r.w - 40.0;
                let shown = crate::rulesui::short(plain, &rules, &rules_name, |s| ui::said(s, 14.0, Face::Bold) <= width);
                ui::combo(tex, *r, &ui::dotted(&shown, width, 14.0, Face::Bold), how);
            } else {
                ui::combo(tex, *r, plain, how);
            }
        }
        let boxes = [("Randomize landscape", 581.), ("Randomize city locations", 610.), ("Test mode: unlimited money", 639.)]
            .map(|(label, y)| (label, at(738., y, 261., 29.)));
        for (k, (label, r)) in boxes.iter().enumerate() {
            let on = if k == 2 { &mut unlimited } else { &mut random[k] };
            if !was_down && clicked(*r) {
                *on = !*on;
            }
            ui::check(tex, *r, label, *on, idle);
        }
        let more = at(2.0, 674.0, ui::push_width("Player Maps...").max(110.0), 19.0);
        ui::button(more, "Player Maps...", idle);
        // what the game goes by (ours)
        let change_x = column + (ui::said("Difficulty:", 14.0, Face::Bold) + 8.0).max(79.0);
        let change = at(change_x, 556.0, ui::push_width("Customize...").max(84.0), 19.0);
        ui::button(change, "Customize...", idle);
        let cancel = Rect { h: 19.0, ..ui::push_before(ox + 1032.0, oy + 674.0, "Cancel") };
        let ok = Rect { h: 19.0, ..ui::push_before(cancel.x - 7.0, cancel.y, "Ok") };
        for (b, l) in [(prev, "<"), (next, ">"), (ok, "Ok"), (cancel, "Cancel")] {
            ui::button(b, l, idle);
        }
        if !was_down {
            let level = levels.get(difficulty).map_or(tips::NOTHING, tips::difficulty);
            let told = [tips::START_YEAR, tips::END_YEAR, level, tips::ROUTING[routing].clone(), tips::RIVALS];
            for (c, tip) in combos.iter().zip(told) {
                tips::over(c.1, mouse, tip);
            }
            for (b, tip) in [
                (boxes[0].1, tips::RANDOM_LAND),
                (boxes[1].1, tips::RANDOM_CITIES),
                (prev, tips::PREVIOUS),
                (next, tips::NEXT),
                (ok, tips::LAUNCH),
                (cancel, tips::TO_MAIN_MENU),
            ] {
                tips::over(b, mouse, tip);
            }
            let placement_tip = if !enhanced {
                "This map uses its original city sites."
            } else if !fixed {
                "Turn off both random options to choose city placement."
            } else {
                "Original uses scenario coordinates. Enhanced corrects city locations and adds regional towns on larger maps where available."
            };
            tips::over(combos[6].1, mouse, tips::says(placement_tip));
            tips::over(more, mouse, tips::says("Play a map made by another player."));
            tips::over(change, mouse, tips::says("Change engines, prices, trains, rivals and other rules."));
        }
        // the drop-down lists
        if let Some(k) = held {
            let labels: Vec<&str> = combos[k].2.iter().map(String::as_str).collect();
            down.draw(tex, combos[k].1, &labels, mouse);
        }
        if !was_down {
            held = droplist::held(&combos.each_ref().map(|c| c.1)).filter(|&k| live(k));
        }
        down.focus = held.is_some();
        if let Some((k, i)) = held.and_then(|k| Some((k, down.update(combos[k].1, combos[k].2.len(), combos[k].3, mouse)?))) {
            match combos[k].0 {
                Combo::Start => first = i,
                Combo::End => last = i,
                Combo::Difficulty => (chosen, difficulty) = (i, i),
                Combo::Routing => routing = i,
                Combo::Ai => rivals = i,
                Combo::Size => size = i,
                Combo::Placement => enhanced_sites = i == 1,
            }
            match combos[k].0 {
                Combo::Start => last = end_for(&e.eras, first, last),
                Combo::End => first = start_for(&e.eras, first, last),
                _ => {}
            }
        }
        popmenu::show(tex);
        tips::show(mouse, tex);
        if !was_down {
            let len = list.len();
            let step = if clicked(prev) || is_key_pressed(KeyCode::Left) {
                len - 1
            } else if clicked(next) || is_key_pressed(KeyCode::Right) {
                1
            } else {
                0
            };
            if step > 0 {
                // another scenario: all its eras
                pick = (pick + step) % len;
                (first, last, rolled) = (0, list[pick].eras.len().saturating_sub(1), [0; 2]);
            }
            let cancelled = clicked(cancel) || is_key_pressed(KeyCode::Escape);
            if cancelled || clicked(ok) || is_key_pressed(KeyCode::Enter) {
                (opts.last_start, opts.last_end) = (first, last);
                opts.last_rules = rules.clone();
            }
            if cancelled {
                opts.save();
                return None;
            }
            if clicked(more) {
                let now = theirs.iter().position(|m| m.id == list[pick].folder);
                if let Some(k) = crate::mapsui::choose(tex, &mut theirs, now).await {
                    let id = &theirs[k].id;
                    if !list.iter().any(|e| e.folder == *id)
                        && let Some(at) = crate::mapsui::place(install, id).await
                    {
                        list.extend(Entry::new(&at, id.clone()));
                    }
                    if let Some(i) = list.iter().position(|e| e.folder == *id) {
                        (pick, first, last, rolled) = (i, 0, list[i].eras.len().saturating_sub(1), [0; 2]);
                    }
                }
                next_frame().await;
                continue;
            }
            if clicked(change) || rules_shot && frame == 5 {
                if let Some(new) = crate::rulesui::choose(tex, &place, opts.metric, &levels, (difficulty, &rules), None).await {
                    (chosen, rules) = new;
                }
                rules_name = crate::rulesui::setup_name(&rules);
                frame += 1;
                next_frame().await;
                continue;
            }
            if clicked(ok) || is_key_pressed(KeyCode::Enter) {
                let e = &list[pick];
                opts.last_scenario = e.folder.clone();
                (opts.last_difficulty, opts.last_routing, opts.last_ai) = (difficulty, routing, rivals);
                (opts.last_land, opts.last_cities) = (random[0], random[1]);
                opts.last_size = size as u8;
                opts.last_enhanced_sites = enhanced_sites;
                opts.save();
                return Some(Setup {
                    folder: e.folder.clone(),
                    difficulty,
                    routing: routing as u8,
                    rivals,
                    layout,
                    start: e.eras.get(first).map(|x| x.begin),
                    end_year: e.eras.get(last).map(|x| x.end.1),
                    unlimited,
                    rules,
                });
            }
        }
        frame += 1;
        if let Some(p) = &shot
            && frame >= crate::shown_frame(&args)
            && ready
        {
            crate::screen_picture().export_png(p);
            crate::headless::exit(0);
        }
        next_frame().await;
    }
}

/// Dark on the metal, centred at `x`, with the theme's light edge under it.
fn metal(s: &str, x: f32, y: f32, size: f32, face: Face) {
    let x = ui::middle(s, size, face, x, 0.0);
    if face == Face::Bold { ui::soft(s, x, y, face, reports::INK, WHITE) } else { ui::dropped(s, x, y, size, face, reports::INK, WHITE) }
}

/// What the main menu leads to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    Tutorial,
    SinglePlayer,
    LoadGame,
    Exit,
}

/// Main menu items (titles and help lines from the original, but for the mods, which are ours), and whether
/// this game has them.
const ITEMS: [(&str, &str, bool); 9] = [
    ("Tutorial", "Start the tutorial, which gives you a brief overview of how to play Railroads!", true),
    ("Single Player", "Start a single-player game of Railroads!", true),
    ("Load Game", "Load a previously saved game.", true),
    ("Multiplayer", "Start a multiplayer game of Railroads!", false),
    ("Options", "Change your gameplay settings, controls, sound, and video options.", true),
    ("Mods & Maps", "Add engines, skins and maps made by other players.", true),
    ("Hall of Fame", "View your high scores.", true),
    ("Credits", "See the people who created this fine piece of computer gaming.", true),
    ("Exit", "Exit to Windows.", true),
];

const VERSION: &str = concat!("Version ", env!("CARGO_PKG_VERSION"), " (railroads-re experimental)");

/// The main menu over its film: the logo a third of the screen high from 40/768, a
/// column of buttons (the original's eight and ours) at (60/1024, 300/768), 41 px apart and all as wide as
/// the longest label asks for, the version at the bottom left.
/// Tells whether the film can be seen yet and which button `mouse` is on.
pub fn page(film: &mut Reel, tex: &mut ui::UiTex, mouse: Vec2) -> (bool, Option<usize>) {
    let mut seen = film.draw();
    let still = !seen && film.ended();
    if still {
        // no such film here: the Hall of Fame's train instead
        crate::fame::backdrop(tex, "HallOfFame_1024x768.dds");
        seen = true;
    }
    let (sw, sh) = (screen_width(), screen_height());
    focus::window(Rect::new(0.0, 0.0, sw, sh), "Railroads!");
    // (the picture has the logo in it)
    if let Some(t) = tex.get("Logo_MainScreen.dds").filter(|_| !still) {
        draw_texture_ex(
            &t,
            0.0,
            (sh * 40.0 / 768.0).round(),
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(sw, sh / 3.0)), ..Default::default() },
        );
    }
    let wide = ITEMS.iter().map(|i| ui::said(i.0, 22.0, Face::Normal)).fold(0.0, f32::max) + 11.0;
    let top = (sh * 300.0 / 768.0).round();
    // closer together where the window is too low for one more, above the version
    let step = ((sh - top - 53.0) / ITEMS.len() as f32).floor().clamp(29.0, 41.0);
    let frame = Rect::new((sw * 60.0 / 1024.0).round(), top, wide + 50.0, 33.0 + ITEMS.len() as f32 * step);
    reports::skin(tex, "featuretrain/topwindow.tga", frame, [51.0; 4], Fill::Tile, WHITE);
    let mut over = None;
    for (i, &(title, _, on)) in ITEMS.iter().enumerate() {
        let r = Rect::new(frame.x + 25.0, frame.y + 24.0 + i as f32 * step, wide, 28.0);
        ui::push(r, title, 22.0, Face::Normal, on, mouse);
        tips::over(r, mouse, tips::says(ITEMS[i].1));
        if r.contains(mouse) {
            over = Some(i);
        }
    }
    ui::bright(VERSION, 20.0, sh - 6.0);
    (seen, over)
}

fn link_rect(sw: f32, sh: f32, version: f32, width: f32) -> Rect {
    let x = 20.0 + version + 16.0;
    if x + width <= sw - 20.0 { Rect::new(x, sh - 21.0, width, 20.0) } else { Rect::new(sw - 20.0 - width, sh - 41.0, width, 20.0) }
}

fn version_link(text: &str, mouse: Vec2, click: bool) {
    let text = ui::dotted(text, screen_width() - 40.0, 14.0, Face::Bold);
    let r = link_rect(screen_width(), screen_height(), ui::measure(VERSION, 14.0), ui::measure(&text, 14.0));
    let over = r.contains(mouse);
    ui::soft(&text, r.x, r.y + 15.0, Face::Bold, if over { GOLD } else { LIGHTGRAY }, ui::SHADE);
    if over {
        tips::over(r, mouse, tips::says("Open the releases page on GitHub."));
        if click {
            updates::open_releases();
        }
    }
}

/// The main menu until something is chosen. Its film, a train at a station, goes on under the
/// windows opened over it and ends with the Hall of Fame, the credits and a game.
/// `--main-menu-shot <png>` saves it and quits; with `--opening`, `--hall` or `--credits` that screen.
/// `SMR_LATEST=9.9.9` shows a test release without asking GitHub or changing the daily cache.
pub async fn main_menu(install: &Path, tex: &mut ui::UiTex, song: Option<&crate::sound::MenuSong>, film: &mut Option<Reel>) -> Choice {
    let args: Vec<String> = std::env::args().collect();
    let asked = |name: &str| *crate::pace::UNWATCHED && args.iter().any(|a| a == name);
    let mut opts = crate::options::Options::load();
    let mut options_open: Option<crate::options::Options> = None;
    let mut frame = 0;
    // the click that led here does nothing else
    let mut fresh = true;
    if asked("--opening") {
        crate::reel::opening(install, &opts).await;
        return Choice::Exit;
    }
    if asked("--hall") {
        crate::fame::hall(tex).await;
        return Choice::Exit;
    }
    if asked("--credits") {
        crate::fame::credits(install, tex).await;
        return Choice::Exit;
    }
    let mut check = None;
    loop {
        // Drop the check before the window closes, even on Alt+F4.
        if check.is_some() && crate::quit::take() {
            return Choice::Exit;
        }
        crate::screen::fill(opts.full_screen && !crate::monkey::on(), opts.window);
        let mouse = Vec2::from(mouse_position());
        let reel = film.get_or_insert_with(|| {
            let film = Reel::new(install, "RR_Menu", true, &opts);
            film.begin();
            film
        });
        let (seen, over) = page(reel, tex, if options_open.is_none() { mouse } else { vec2(-1.0, -1.0) });
        let click = !fresh && is_mouse_button_pressed(MouseButton::Left);
        let picked = over.filter(|&i| ITEMS[i].2 && click);
        if options_open.is_none()
            && opts.check_updates
            && !crate::monkey::on()
            && !crate::headless::on()
            && let Some(text) = check.get_or_insert_with(updates::Check::start).notice()
        {
            version_link(&text, mouse, click && picked.is_none());
        }
        fresh = false;
        if let Some(snap) = &options_open {
            if let crate::options::Outcome::Close(keep) = crate::options::update(&mut opts, mouse) {
                if keep {
                    opts.save();
                    if !opts.check_updates {
                        check = None;
                    }
                } else {
                    opts.restore(snap.clone());
                }
                options_open = None;
            } else {
                crate::options::draw(&opts, tex, mouse);
            }
            if let Some(s) = song {
                s.set_volume(opts.gains()[crate::sound::MUSIC]);
            }
            reel.hear(&opts);
        }
        popmenu::show(tex);
        tips::show(mouse, tex);
        match picked {
            Some(0) => return Choice::Tutorial,
            Some(1) => return Choice::SinglePlayer,
            Some(2) => return Choice::LoadGame,
            Some(4) => options_open = Some(opts.open()),
            Some(5) => {
                check = None;
                *film = None;
                crate::fame::hall(tex).await;
                fresh = true;
                continue;
            }
            Some(6) => {
                check = None;
                *film = None;
                crate::fame::credits(install, tex).await;
                fresh = true;
                continue;
            }
            Some(8) => return Choice::Exit,
            _ => {}
        }
        frame += u32::from(seen);
        if crate::fame::shot(frame) {
            return Choice::Exit;
        }
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_release_notice_fits_above_the_version() {
        let short = link_rect(800.0, 600.0, 280.0, 220.0);
        assert!(short.x > 300.0 && short.y == 579.0);
        for width in [490.0, 760.0] {
            let long = link_rect(800.0, 600.0, 280.0, width);
            assert!(long.x >= 20.0 && long.x + long.w <= 780.0);
            assert!(long.y + long.h <= short.y);
        }
    }

    #[test]
    fn a_start_after_the_end_moves_the_other_year() {
        let eras: Vec<Era> = [(1830, 1860), (1855, 1890), (1890, 1930), (1930, 1970)]
            .map(|(a, b)| Era { name: String::new(), description: String::new(), begin: (1, a), end: (1, b), conditions: Vec::new() })
            .into();
        // eras 1 and 2 meet in 1890, that is no reason to move
        assert_eq!((end_for(&eras, 2, 1), end_for(&eras, 2, 0), end_for(&eras, 1, 3)), (1, 2, 3));
        assert_eq!((start_for(&eras, 2, 1), start_for(&eras, 3, 1), start_for(&eras, 0, 2)), (2, 1, 0));
        // the Tutorial has no eras
        assert_eq!((end_for(&[], 0, 0), start_for(&[], 0, 0)), (0, 0));
    }
}
