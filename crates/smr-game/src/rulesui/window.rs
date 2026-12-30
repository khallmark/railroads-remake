//! Render a cached Lua form with the same widgets as the other game windows.
//! Lua returns plain data. Only player input can dispatch a command.
use super::*;
use anyhow::{Context, Result};
use smr_game::interface::{Command, Form, Input, Item, Window};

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

#[derive(Clone, Copy)]
enum Target<'a> {
    Level,
    Preset,
    Control(&'a Item),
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

    fn row(&mut self, row: &'a smr_game::interface::Row, area: Rect) {
        let x = area.x + if row.label.is_empty() { 0.0 } else { (area.w * 0.26).min(214.0) };
        let color = if row.changed { ui::CHOSEN } else { WHITE };
        ui::soft(
            &ui::dotted(&row.label, (x - area.x - 4.0).max(0.0), 14.0, Face::Bold),
            area.x,
            area.y + 18.0,
            Face::Bold,
            color,
            ui::SHADE,
        );
        let count = row.items.len().max(1) as f32;
        let available = area.x + area.w - x;
        let width = (available / count).min(if count == 1.0 { 320.0 } else { 168.0 });
        let label_only = row.items.is_empty();
        let about = if label_only { x } else { x + width * count + 6.0 };
        let room = area.x + area.w - about;
        if !row.tip.is_empty() {
            if room > 180.0 {
                let lines = reports::wrap(&row.tip, room, 14.0, Face::Normal);
                for (i, line) in lines.iter().take(2).enumerate() {
                    ui::soft(
                        line,
                        about,
                        area.y + if lines.len() > 1 { 10.0 } else { 17.0 } + 15.0 * i as f32,
                        Face::Normal,
                        FAINT,
                        ui::SHADE,
                    );
                }
            }
            tips::over(area, self.idle, tips::owned(&row.tip));
        }
        for (i, item) in row.items.iter().enumerate() {
            let r = Rect::new(x + i as f32 * width, area.y, width - 7.0, if item.options.is_empty() { 22.0 } else { ui::COMBO });
            self.item(item, r, true);
        }
    }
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
    let _plain = smr_game::lang::plain();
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
            let label = if t.changed { format!("{} *", t.label) } else { t.label.clone() };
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
            let h = p.h - 34.0 - LINE * page.rows.len() as f32;
            let before = draft.rules.off.clone();
            list.show(tex, Rect::new(p.x, p.y, p.w, h), &mut f, Some(&mut draft.rules), idle);
            y = p.y + h + 6.0;
            for (side, who) in picker.sides.iter().enumerate() {
                let off = &mut draft.rules.off[side];
                let on = engines.iter().filter(|e| !off.contains(&e.name)).count();
                let x = p.x + side as f32 * p.w / 2.0;
                ui::bright(&format!("{who}: {on} of {}", engines.len()), x, y + 15.0);
                for (k, label) in [&picker.select, &picker.clear].iter().enumerate() {
                    let b = Rect::new(x + 137.0 + k as f32 * 109.0, y, 103.0, 20.0);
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
            y += 27.0;
        }
        let used = if page.engines.is_some() { &mut list.boxes } else { &mut boxes };
        let mut controls = Controls { tex, boxes: used, mouse, idle, press, slots: Vec::new(), hit: None };
        if let Some(columns) = &page.columns {
            let x = p.x + (p.w * 0.26).min(214.0);
            for (k, who) in columns.iter().enumerate() {
                ui::bright(who, x + 168.0 * k as f32, y + 10.0);
            }
            y += 18.0;
        }
        let dy = LINE.min((p.y + p.h - y) / page.rows.len().max(1) as f32);
        for row in &page.rows {
            controls.row(row, Rect::new(p.x, y, p.w, dy));
            y += dy;
        }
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
        let at = all.iter().position(|a| a.1 == draft.rules);
        let own = at.filter(|&k| all[k].2);
        if !all.is_empty() {
            ui::bright("Rules", x, c.y + 18.0);
            let mut labels: Vec<_> = all.iter().map(|a| a.0.clone()).collect();
            if at.is_none() {
                labels.push(OWN.into());
            }
            controls.boxes.one(
                controls.tex,
                Rect::new(x + 48.0, c.y + 1.0, 193.0, ui::COMBO),
                labels,
                at.unwrap_or(all.len()),
                true,
                mouse,
            );
            controls.slots.push(Target::Preset);
            x += 251.0;
        }
        let width = ((c.x + c.w - x) / form.toolbar.len().max(1) as f32).min(110.0);
        for item in &form.toolbar {
            controls.item(
                item,
                Rect::new(x, c.y + 4.0, width - 4.0, 20.0),
                !matches!(item.command, Some(Command::DeletePreset)) || own.is_some(),
            );
            x += width;
        }
        let enough = engines.is_empty() || draft.rules.off.iter().all(|side| engines.iter().any(|e| !side.contains(&e.name)));
        let low = c.y + c.h - 21.0;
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
            low + 14.0,
            Face::Bold,
            if enough { WHITE } else { ui::CHOSEN },
            ui::SHADE,
        );
        let [ok, cancel] = [125.0, 61.0].map(|x| Rect::new(c.x + c.w - x, low, 58.0, 19.0));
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
