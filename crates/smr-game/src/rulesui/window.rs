//! Render a cached Lua form with the same widgets as the other game windows.
//! Lua returns plain data. Only player input can dispatch a command.
use super::*;
use anyhow::{Context, Result};
use smr_game::interface::{Command, Form, Input, Item, Row, Style, Tab, Window};

pub(super) async fn pick(windows: &[Window]) -> usize {
    if windows.len() == 1 {
        return 0;
    }
    let mut start = 0;
    loop {
        let mut names: Vec<_> = windows.iter().skip(start).take(3).map(|w| w.id.as_str()).collect();
        let n = names.len();
        if windows.len() > 3 {
            names.push("More...");
        }
        names.push("Native");
        let i = crate::ask("Customize", "Choose an interface.", &names, true).await;
        if i < n {
            return start + i;
        }
        if i == names.len() - 1 {
            return windows.len();
        }
        start = (start + n) % windows.len();
    }
}

fn presets(form: &Form) -> Result<Vec<Known>> {
    let mut known = Vec::new();
    if !form.presets.is_empty() {
        for preset in &form.presets {
            known.push((preset.name.clone(), preset.rules()?, false));
        }
        known.extend(saved());
    }
    Ok(known)
}

/// Every control is as high as a list that is shut, whose pictures cannot be lower.
const HIGH: f32 = ui::COMBO;
/// Room for the name of a group of rows, for a tab's notice, and for what a slider stands at.
const HEADING: f32 = 26.0;
const NOTICE: f32 = 30.0;
const VALUE: f32 = 68.0;
/// The button that undoes a row, and the most room a row takes.
const UNDO: f32 = 58.0;
const TALL: f32 = 50.0;
/// Actions stand in this many columns.
const COLUMNS: f32 = 5.0;

#[derive(Clone, Copy)]
enum Target<'a> {
    Level,
    Preset,
    Control(&'a Item),
    Undo(&'a str),
}

/// The option a slider goes to from number `at` of `most` when its grip is put at `to`. One that is
/// dragged takes the nearest; a key, which moves the grip by hundredths, always gets to the next.
fn stop(at: usize, most: usize, to: f32, dragged: bool) -> usize {
    let near = (to * most as f32).round() as usize;
    let by = to - at as f32 / most.max(1) as f32;
    if near != at || dragged || by.abs() < 0.002 {
        near.min(most)
    } else if by > 0.0 {
        (at + 1).min(most)
    } else {
        at.saturating_sub(1)
    }
}

/// Where the rows of a tab have their controls: from `x` on, `cell` for a button and two for others.
struct Grid {
    x: f32,
    room: f32,
    cell: f32,
}

impl Grid {
    fn new(tab: &Tab, p: Rect) -> Self {
        let x = p.x + (p.w * f32::from(tab.split) / 100.0).floor();
        let undo = tab.rows.iter().any(|r| !r.reset.is_empty());
        let room = p.x + p.w - x - if undo { UNDO + 8.0 } else { 0.0 };
        let actions = tab.rows.iter().flat_map(|r| &r.items).any(|i| i.options.is_empty() && i.checked.is_none());
        Self { x, room, cell: if actions { room / COLUMNS } else { 160.0 } }
    }

    fn cells(item: &Item) -> f32 {
        if item.options.is_empty() && item.checked.is_none() { 1.0 } else { 2.0 }
    }

    /// A cell of a row with these `items`: smaller when they would not all fit.
    fn cell(&self, items: &[Item], room: f32) -> f32 {
        self.cell.min(room / items.iter().map(Self::cells).sum::<f32>().max(1.0))
    }
}

struct Controls<'a, 'b> {
    tex: &'b mut UiTex,
    boxes: &'b mut Boxes,
    mouse: Vec2,
    idle: Vec2,
    press: bool,
    slots: Vec<Target<'a>>,
    hit: Option<(Target<'a>, usize)>,
}

impl<'a> Controls<'a, '_> {
    fn item(&mut self, item: &'a Item, r: Rect, active: bool) {
        let enabled = active && !item.disabled;
        let target = Target::Control(item);
        if !item.tip.is_empty() {
            tips::over(r, self.idle, tips::owned(&item.tip));
        }
        match item.style {
            Style::Slider => return self.slider(item, r, enabled),
            Style::Segments => return self.segments(item, r, enabled),
            Style::List => (),
        }
        if !item.options.is_empty() {
            self.boxes.one(self.tex, r, item.options.clone(), item.selected - 1, enabled, self.mouse);
            self.slots.push(target);
        } else {
            if let Some(value) = item.checked {
                ui::check(self.tex, r, &item.label, value, if enabled { self.idle } else { Vec2::NEG_ONE });
            } else {
                ui::button_if(r, &item.label, enabled, self.idle);
            }
            if enabled && self.press && r.contains(self.idle) {
                self.hit = Some((target, 0));
            }
        }
    }

    /// Its options from the least to the most, with a mark at the standard one and a line from there
    /// to where it stands; that is said beside it.
    fn slider(&mut self, item: &'a Item, r: Rect, enabled: bool) {
        let (at, most) = (item.selected - 1, item.options.len() - 1);
        let bar = Rect::new(r.x, r.y, r.w - VALUE, r.h);
        let way = Rect::new(bar.x + 10.0, bar.y, bar.w - 20.0, bar.h);
        let place = |k: usize| (way.x + way.w * k as f32 / most as f32).round();
        let y = (r.y + r.h * 0.5).round();
        let other = item.normal > 0 && item.normal != item.selected;
        if item.normal > 0 {
            draw_rectangle(place(item.normal - 1) - 1.0, y + 7.0, 2.0, 6.0, FAINT);
        }
        let v = at as f32 / most as f32;
        ui::slider(self.tex, bar, way, v, if enabled { self.idle } else { Vec2::NEG_ONE });
        if other {
            let (a, b) = (place(at), place(item.normal - 1));
            // the grip stays on top of it
            let (a, b) = if a < b { (a + 9.0, b) } else { (b, a - 9.0) };
            draw_rectangle(a, y - 1.0, (b - a).max(0.0), 3.0, ui::CHOSEN);
        }
        let ink = if !enabled {
            FAINT
        } else if other {
            ui::CHOSEN
        } else {
            WHITE
        };
        ui::soft(&ui::dotted(&item.options[at], VALUE - 6.0, 14.0, Face::Bold), bar.x + bar.w + 6.0, y + 4.0, Face::Bold, ink, ui::SHADE);
        if enabled && focus::on(bar) {
            // the shine of the other controls, which the theme's slider has not
            draw_rectangle_lines(bar.x - 2.0, bar.y - 1.0, bar.w + 4.0, bar.h + 2.0, 2.0, Color::from_rgba(96, 150, 235, 255));
        }
        if enabled {
            let to = hold::slide(bar, way, v, self.idle);
            let k = stop(at, most, to, hold::slides(bar));
            if k != at {
                self.hit = Some((Target::Control(item), k));
            }
        }
    }

    fn segments(&mut self, item: &'a Item, r: Rect, enabled: bool) {
        let w = (r.w / item.options.len() as f32).floor();
        for (k, label) in item.options.iter().enumerate() {
            let b = Rect::new(r.x + k as f32 * w, r.y, w - 6.0, r.h);
            let on = k + 1 == item.selected;
            if enabled {
                ui::toggle(b, label, on, self.idle);
            } else {
                ui::button_if(b, label, false, self.idle);
            }
            if on {
                draw_rectangle(b.x + 2.0, b.y + b.h + 1.0, b.w - 4.0, 2.0, ui::CHOSEN);
            } else if enabled && self.press && b.contains(self.idle) {
                self.hit = Some((Target::Control(item), k));
            }
        }
    }

    /// A row in `area`: its name with what it is about below, then its controls.
    fn row(&mut self, row: &'a Row, area: Rect, grid: &Grid) {
        let bare = row.label.is_empty();
        let (x, room) = if bare { (area.x, grid.x + grid.room - area.x) } else { (grid.x, grid.room) };
        let line = Rect::new(area.x - 6.0, area.y, area.w + 12.0, area.h - 2.0);
        if line.contains(self.idle) {
            draw_rectangle(line.x, line.y, line.w, line.h, Color::new(1.0, 1.0, 1.0, 0.06));
        }
        if row.changed {
            draw_rectangle(line.x, line.y + 3.0, 3.0, line.h - 6.0, ui::CHOSEN);
        }
        if !bare {
            let wide = x - area.x - 14.0;
            let lines = reports::wrap(&row.tip, wide, 14.0, Face::Normal);
            let fit = (((area.h - 17.0) / 15.0).max(0.0) as usize).min(2).min(lines.len());
            let top = area.y + ((area.h - 2.0 - 15.0 * (fit + 1) as f32) * 0.5).floor().max(0.0) + 12.0;
            let ink = if row.changed { ui::CHOSEN } else { WHITE };
            ui::soft(&ui::dotted(&row.label, wide, 14.0, Face::Bold), area.x + 4.0, top, Face::Bold, ink, ui::SHADE);
            for (k, line) in lines.iter().take(fit).enumerate() {
                // what does not fit is in the tooltip
                let cut = k + 1 == fit && lines.len() > fit;
                let line = if cut { ui::dotted(&format!("{line} {}", lines[fit]), wide, 14.0, Face::Normal) } else { line.clone() };
                ui::soft(&line, area.x + 4.0, top + 15.0 * (k + 1) as f32, Face::Normal, FAINT, ui::SHADE);
            }
            if fit < lines.len() {
                tips::over(area, self.idle, tips::owned(&row.tip));
            }
        } else if !row.tip.is_empty() {
            tips::over(area, self.idle, tips::owned(&row.tip));
        }
        let cell = grid.cell(&row.items, room);
        let top = area.y + ((area.h - 2.0 - HIGH) * 0.5).floor();
        let mut x = x;
        for item in &row.items {
            let w = cell * Grid::cells(item);
            self.item(item, Rect::new(x, top, (w - 7.0).floor(), HIGH), true);
            x += w;
        }
        if !row.reset.is_empty() {
            let b = Rect::new(area.x + area.w - UNDO, top, UNDO, HIGH);
            if !row.changed {
                // it keeps its number among the controls, or the keys would go to another one
                focus::add(b, focus::Kind::Off);
                return;
            }
            ui::button(b, "Reset", self.idle);
            tips::over(b, self.idle, tips::says("Go back to the standard setting."));
            if self.press && b.contains(self.idle) {
                self.hit = Some((Target::Undo(&row.reset), 0));
            }
        }
    }

    /// All rows of `tab` from `y` on, in their groups.
    fn rows(&mut self, tab: &'a Tab, p: Rect, mut y: f32, tall: f32) {
        let grid = Grid::new(tab, p);
        let grouped = tab.rows.first().is_some_and(|r| !r.heading.is_empty());
        if let Some(columns) = &tab.columns {
            // over the first line of a group, or on one of their own
            for (k, who) in columns.iter().enumerate() {
                let cell = tab.rows.first().map_or(grid.cell, |r| grid.cell(&r.items, grid.room));
                ui::bright(who, grid.x + 10.0 + 2.0 * cell * k as f32, y + 14.0);
            }
            if !grouped {
                y += 18.0;
            }
        }
        let groups = tab.rows.iter().filter(|r| !r.heading.is_empty()).count() as f32;
        let dy = tall.min((p.y + p.h - y - groups * HEADING) / tab.rows.len().max(1) as f32).floor();
        for row in &tab.rows {
            if !row.heading.is_empty() {
                ui::caps(&row.heading, p.x, y + 15.0, 15.0, FAINT);
                draw_rectangle(p.x - 2.0, y + 20.0, p.w + 4.0, 1.0, Color::new(1.0, 1.0, 1.0, 0.22));
                y += HEADING;
            }
            self.row(row, Rect::new(p.x, y, p.w, dy), &grid);
            y += dy;
        }
    }
}

/// How high what stands around the rows of `tab` is: its notice and the names of its groups.
fn around(tab: &Tab) -> f32 {
    let groups = tab.rows.iter().filter(|r| !r.heading.is_empty()).count() as f32;
    groups * HEADING + if tab.notice.is_empty() { 0.0 } else { NOTICE - 4.0 }
}

/// What stands above the rows of a tab, on a ground of its own.
fn notice(text: &str, r: Rect) {
    const AMBER: Color = Color::new(1.0, 0.72, 0.2, 1.0);
    draw_rectangle(r.x, r.y, r.w, r.h, Color { a: 0.16, ..AMBER });
    draw_rectangle(r.x, r.y, 3.0, r.h, AMBER);
    ui::soft(&ui::dotted(text, r.w - 20.0, 14.0, Face::Bold), r.x + 12.0, (r.y + r.h * 0.5 + 4.0).round(), Face::Bold, WHITE, ui::SHADE);
}

/// What preset number `at` is for: the form's own stand first in the list.
fn about(form: &Form, at: Option<usize>) -> Option<&str> {
    form.presets.get(at?).map(|p| p.about.as_str()).filter(|s| !s.is_empty())
}

/// The names of the settings that are not the standard ones, the engines left out as one.
fn changed(form: &Form, rules: &Rules) -> String {
    let engines = form.tabs.iter().filter(|t| t.engines.is_some() && rules.off.iter().any(|o| !o.is_empty())).map(|t| &t.label);
    let rows = form.tabs.iter().flat_map(|t| &t.rows).filter(|r| r.changed).map(|r| &r.label);
    engines.chain(rows).map(String::as_str).collect::<Vec<_>>().join("\n")
}

pub(super) async fn show(
    w: &Window,
    tex: &mut UiTex,
    install: &Path,
    metric: bool,
    levels: &[Difficulty],
    start: (usize, &Rules),
    mut game: Option<&mut Game>,
) -> Result<Option<(usize, Rules)>> {
    let engines = world::engines(install).unwrap_or_default();
    let (_plain, _sharp) = (smr_game::lang::plain(), ui::sharp());
    let mut draft = Draft::new(levels, start, game.is_some());
    let mut input = Input { seed: macroquad::miniquad::date::now() as u32, ..Default::default() };
    let mut form = w.render(&mut draft.rules, game.as_deref(), &input)?;
    let mut all = presets(&form)?;
    let mut f = Filter::default();
    let every: Vec<_> = (0..engines.len()).collect();
    let mut list = List::new(&engines, &every, |e| (e.cost, e.maintenance), &world::brought_engines(install), metric);
    let mut boxes = Boxes::default();
    let mut now = Now::default();
    let mut tab = 0;
    let mut back = Behind::new();
    field::forget();
    crate::pace::next_frame().await;
    loop {
        if now.skip.0 > 0
            && let Some(g) = game.as_deref_mut()
        {
            now.go_on(g);
            if now.skip.0 == 0 {
                form = w.render(&mut draft.rules, Some(g), &input)?;
            }
        }
        let skipping = now.skip.0 > 0;
        back.draw();
        let mouse = if skipping { Vec2::NEG_ONE } else { Vec2::from(mouse_position()) };
        let (width, height) = if form.compact { (660.0, 360.0) } else { (900.0, 680.0) };
        let r = ui::centred((screen_width() - 40.0).min(width), (screen_height() - 40.0).min(height));
        hold::drag("Lua window", hold::moved("Lua window", r), mouse);
        let r = hold::moved("Lua window", r);
        let c = ui::inside(r);
        ui::window_over(r, &form.title, 248);
        tab = tab.min(form.tabs.len() - 1);
        let page = &form.tabs[tab];
        let used = if page.engines.is_some() { &mut list.boxes } else { &mut boxes };
        let idle = used.begin(mouse);
        let busy = used.busy() || skipping;
        let press = !busy && is_mouse_button_pressed(MouseButton::Left);
        let clicked = |r: Rect| press && r.contains(idle);
        let top = if form.compact { 4.0 } else { 34.0 };
        let pane = Rect::new(c.x, c.y + top + TAB_H - 3.0, c.w, c.h - top - TAB_H + 3.0 - 32.0);
        ui::tab_page(tex, pane);
        let mut x = c.x;
        let mut turn = None;
        for (k, t) in form.tabs.iter().enumerate() {
            let label = if t.changes > 0 { format!("{} ({})", t.label, t.changes) } else { t.label.clone() };
            let r = Rect::new(x, c.y + top, ui::said(&label, 14.0, Face::Bold) + 27.0, TAB_H);
            ui::tab(tex, r, &label, k == tab, idle);
            if clicked(r) {
                turn = Some(k);
            }
            x += r.w;
        }
        let p = Rect::new(pane.x + 12.0, pane.y + 14.0, pane.w - 24.0, pane.h - 26.0);
        let mut y = p.y + 6.0;
        let mut refresh = false;
        if let Some(picker) = &page.engines {
            let h = p.h - 39.0 - LINE * page.rows.len() as f32 - around(page);
            let before = draft.rules.off.clone();
            list.show(tex, Rect::new(p.x, p.y, p.w, h), &mut f, Some(&mut draft.rules), idle);
            y = p.y + h + 6.0;
            for (side, who) in picker.sides.iter().enumerate() {
                let off = &mut draft.rules.off[side];
                let on = engines.iter().filter(|e| !off.contains(&e.name)).count();
                let x = p.x + side as f32 * p.w / 2.0;
                ui::bright(&format!("{who}: {on} of {}", engines.len()), x, y + 17.0);
                for (k, label) in [&picker.select, &picker.clear].iter().enumerate() {
                    let b = Rect::new(x + 137.0 + k as f32 * 109.0, y, 103.0, HIGH);
                    ui::button_if(b, label, list.count().0 > 0, idle);
                    if clicked(b) {
                        for id in list.ids_in_sight() {
                            if k == 0 {
                                off.remove(id);
                            } else {
                                off.insert(id.clone());
                            }
                        }
                    }
                }
            }
            refresh = before != draft.rules.off;
            y += 32.0;
        }
        let used = if page.engines.is_some() { &mut list.boxes } else { &mut boxes };
        let mut controls = Controls { tex, boxes: used, mouse, idle, press, slots: Vec::new(), hit: None };
        if !page.notice.is_empty() {
            notice(&page.notice, Rect::new(p.x - 6.0, y - 6.0, p.w + 12.0, NOTICE - 6.0));
            y += NOTICE - 4.0;
        }
        controls.rows(page, p, y, if form.compact || page.engines.is_some() { LINE } else { TALL });
        let mut x = c.x + 6.0;
        let level = levels.get(draft.difficulty);
        if form.level {
            ui::bright("Level", x, c.y + 18.0);
            let b = Rect::new(x + 48.0, c.y + 1.0, 150.0, ui::COMBO);
            let labels = draft.levels.iter().map(|&i| levels[i].name.clone()).collect();
            let selected = draft.levels.iter().position(|i| *i == draft.difficulty).unwrap_or(0);
            controls.boxes.one(controls.tex, b, labels, selected, draft.levels.len() > 1, mouse);
            controls.slots.push(Target::Level);
            tips::over(b, idle, level.map_or(tips::NOTHING, tips::difficulty));
            x += 211.0;
        }
        let buttons: f32 = form.toolbar.iter().map(|b| ui::push_width(&b.label)).sum();
        let at = all.iter().position(|a| a.1 == draft.rules);
        let own = at.filter(|&k| all[k].2);
        if !all.is_empty() {
            ui::bright("Rules", x, c.y + 18.0);
            // on a small screen the buttons beside it need their room
            let wide = (c.x + c.w - x - 58.0 - buttons).clamp(100.0, 193.0);
            let mut labels: Vec<_> = all.iter().map(|a| a.0.clone()).collect();
            if at.is_none() {
                labels.push(OWN.into());
            }
            controls.boxes.one(controls.tex, Rect::new(x + 48.0, c.y + 1.0, wide, ui::COMBO), labels, at.unwrap_or(all.len()), true, mouse);
            controls.slots.push(Target::Preset);
            if let Some(about) = about(&form, at) {
                tips::over(Rect::new(x + 48.0, c.y + 1.0, wide, ui::COMBO), idle, tips::owned(about));
            }
            x += wide + 58.0;
        }
        let width = ((c.x + c.w - x) / form.toolbar.len().max(1) as f32).min(110.0);
        let even = form.toolbar.iter().all(|b| ui::push_width(&b.label) <= width);
        for item in &form.toolbar {
            let width = if even { width } else { ui::push_width(&item.label) };
            controls.item(
                item,
                Rect::new(x, c.y + 1.0, width - 6.0, HIGH),
                !matches!(item.command, Some(Command::DeletePreset)) || own.is_some(),
            );
            x += width;
        }
        let enough = engines.is_empty() || draft.rules.off.iter().all(|side| engines.iter().any(|e| !side.contains(&e.name)));
        let low = c.y + c.h - 24.0;
        let info = if skipping {
            format!("Skipping time... {}%", 100 - 100 * u64::from(now.skip.0) / u64::from(now.skip.1))
        } else if !enough {
            "Select at least one engine for you and one for the rivals.".to_string()
        } else if !now.said.is_empty() {
            now.said.clone()
        } else {
            note(level.map_or("", |d| &d.name), at.map_or(OWN, |i| &all[i].0), draft.rules.changes())
        };
        ui::soft(
            &ui::dotted(&info, c.w - 140.0, 14.0, Face::Bold),
            c.x + 6.0,
            low + 16.0,
            Face::Bold,
            if enough { WHITE } else { ui::CHOSEN },
            ui::SHADE,
        );
        if enough && !skipping && now.said.is_empty() && !form.presets.is_empty() {
            let end = c.x + 6.0 + ui::said(&info, 14.0, Face::Bold);
            let room = c.x + c.w - 140.0 - end - 14.0;
            if let Some(about) = about(&form, at).filter(|s| ui::said(s, 14.0, Face::Normal) <= room) {
                ui::soft(about, end + 14.0, low + 16.0, Face::Normal, FAINT, ui::SHADE);
            }
            let list = changed(&form, &draft.rules);
            if !list.is_empty() {
                tips::over(Rect::new(c.x, low - 3.0, end - c.x, 24.0), idle, tips::owned(&list));
            }
        }
        let [ok, cancel] = [125.0, 61.0].map(|x| Rect::new(c.x + c.w - x, low, 58.0, HIGH));
        ui::button_if(ok, "OK", enough && !skipping, idle);
        ui::button_if(cancel, "Cancel", !skipping, idle);
        let Controls { hit, slots, .. } = controls;
        let selected = if page.engines.is_some() { list.end(tex, &mut f) } else { boxes.end(tex, mouse) };
        let action = selected.and_then(|(i, k)| slots.get(i).map(|slot| (*slot, k))).or(hit).filter(|_| !skipping);
        popmenu::show(tex);
        tips::show(mouse, tex);
        if let Some(k) = turn {
            tab = k;
            boxes = Boxes::default();
            list.boxes = Boxes::default();
        }
        if let Some((target, k)) = action {
            refresh = true;
            now.said.clear();
            match target {
                Target::Level => draft.take(Slot::Level, k, &all),
                Target::Preset => draft.take(Slot::Known, k, &all),
                Target::Undo(id) => {
                    input.id = id.to_string();
                    input.index = 1;
                    w.render(&mut draft.rules, game.as_deref(), &input)?;
                    input.id.clear();
                    input.index = 0;
                }
                Target::Control(item) => match &item.command {
                    Some(Command::SavePreset) => {
                        if let Some(title) = name(tex, own.map_or("", |k| all[k].0.as_str()), &all).await {
                            draft.rules.write(&rules::file(&folder(), &title))?;
                            all = presets(&form)?;
                        }
                    }
                    Some(Command::DeletePreset) => {
                        if let Some(i) = own
                            && crate::ask_yes("Delete", &format!("Delete the saved rules \"{}\"?", all[i].0)).await
                        {
                            std::fs::remove_file(rules::file(&folder(), &all[i].0))?;
                            all = presets(&form)?;
                        }
                    }
                    Some(command) => {
                        let outcome = command.apply(game.as_deref_mut().context("No active game")?, k + 1)?;
                        now.said = outcome.message;
                        now.skip = (outcome.ticks, outcome.ticks);
                        if matches!(command, Command::Remove { .. } | Command::TakeOver { .. } | Command::Skip { .. }) {
                            // The indices of entities in the snapshot may change.
                            input.choices.clear();
                        }
                    }
                    None => {
                        input.id = item.id.clone();
                        input.index = k + 1;
                        input.seed = input.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        if !item.options.is_empty() {
                            anyhow::ensure!(
                                input.choices.len() < 128 || input.choices.contains_key(&item.id),
                                "Too many window selections"
                            );
                            input.choices.insert(item.id.clone(), k + 1);
                        }
                        w.render(&mut draft.rules, game.as_deref(), &input)?;
                        input.id.clear();
                        input.index = 0;
                    }
                },
            }
        } else {
            let cancel = clicked(cancel) || !busy && is_key_pressed(KeyCode::Escape) && !field::escaped();
            if cancel || enough && (clicked(ok) || !busy && enter_pressed()) {
                back.draw();
                return Ok(draft.finish(cancel));
            }
        }
        if refresh {
            form = w.render(&mut draft.rules, game.as_deref(), &input)?;
        }
        back.next().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_moves_a_slider_by_one_option_on_any_scale() {
        for most in 1..=12 {
            for at in 0..=most {
                let v = at as f32 / most as f32;
                assert_eq!(stop(at, most, hold::slid(v, 1.0), false), (at + 1).min(most), "{at} of {most}");
                assert_eq!(stop(at, most, hold::slid(v, -1.0), false), at.saturating_sub(1), "{at} of {most}");
                assert_eq!(stop(at, most, v, false), at);
                assert_eq!([-100.0, 100.0].map(|n| stop(at, most, hold::slid(v, n), false)), [0, most]);
            }
        }
    }

    #[test]
    fn a_dragged_slider_takes_the_nearest_option() {
        assert_eq!([0.0, 0.05, 0.08, 0.5, 0.97, 1.0].map(|to| stop(5, 7, to, true)), [0, 0, 1, 4, 7, 7]);
        assert_eq!(stop(3, 7, 0.45, true), 3);
    }
}
