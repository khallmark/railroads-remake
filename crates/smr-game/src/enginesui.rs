//! The list of engines (ours): mods bring hundreds. In the hall it finds one, by its name, its
//! figures and what it would do on the route that is planned; in the rules of a game
//! (`rulesui.rs`) it says which of them there are.

use crate::droplist::Boxes;
use crate::field::{self, Sel};
use crate::reports::clip;
use crate::saves::{self, ROW};
use crate::ui::{self, Face, UiTex};
use crate::{Behind, enter_pressed, focus, hold, is_key_pressed, is_mouse_button_pressed, mouse_position, popmenu, tips};
use macroquad::prelude::*;
use smr_game::players::{kilometers, money};
use smr_game::rules::Rules;
use smr_game::world::Engine;
use smr_game::worth::Fit;
use std::collections::BTreeSet;

/// What of the engines the list shows, and by what it is sorted; kept with the options.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    /// The years it came out in, its top speed at least and price at most; 0 for any.
    from: i32,
    to: i32,
    speed: i32,
    price: i64,
    /// Who it comes from (nobody in particular when empty), and what it carries.
    source: String,
    cargo: u8,
    /// On the route that is planned it leaves something, pulls the cars well, leaves more than the
    /// one the train has; and there is the money for it.
    pays: bool,
    pulls: bool,
    better: bool,
    afford: bool,
    /// The column it is sorted by, and whether the least comes first; none for what is best here.
    by: Option<Column>,
    up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Column {
    You,
    Rivals,
    Name,
    Year,
    Speed,
    Load,
    Price,
    Upkeep,
    Leaves,
}

impl Column {
    fn label(self) -> &'static str {
        match self {
            Self::You => "You",
            Self::Rivals => "Rivals",
            Self::Name => "Engine",
            Self::Year => "Year",
            Self::Speed => "Speed",
            Self::Load => "Loaded",
            Self::Price => "Price",
            Self::Upkeep => "Upkeep",
            Self::Leaves => "Profit",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::You => "Engines you can buy in this game.",
            Self::Rivals => "Engines your rivals can buy in this game.",
            Self::Name => "Sort by name.",
            Self::Year => "First year on sale.",
            Self::Speed => "Top speed.",
            Self::Load => "Speed on flat track with all cars of this route full.",
            Self::Price => "Price of the engine.",
            Self::Upkeep => "Maintenance cost.",
            Self::Leaves => "Estimated profit per year on this route, after maintenance and the price of the engine.",
        }
    }

    fn wide(self) -> f32 {
        match self {
            Self::Name => 0.0,
            Self::You => 44.0,
            Self::Rivals => 56.0,
            Self::Year => 52.0,
            Self::Speed | Self::Load => 76.0,
            Self::Upkeep => 72.0,
            Self::Price | Self::Leaves => 86.0,
        }
    }
}

const YEARS: [i32; 22] =
    [0, 1830, 1840, 1850, 1860, 1870, 1880, 1890, 1900, 1910, 1920, 1930, 1940, 1950, 1960, 1970, 1980, 1990, 2000, 2010, 2020, 2030];
const SPEEDS: [i32; 11] = [0, 30, 40, 50, 60, 70, 80, 100, 120, 150, 200];
const PRICES: [i64; 10] = [0, 30_000, 50_000, 75_000, 100_000, 125_000, 150_000, 200_000, 300_000, 500_000];
const CARGO: [&str; 3] = ["Any", "All Goods", "Passengers and Mail"];

/// One engine as the list has it.
#[derive(Clone, Debug)]
struct Line {
    engine: usize,
    id: String,
    name: String,
    year: i32,
    /// Miles an hour.
    speed: f32,
    price: i64,
    upkeep: i64,
    /// It takes passengers and mail only.
    people: bool,
    /// It takes the goods the route has.
    able: bool,
    /// The mod that brings it, 0 for the game itself.
    source: usize,
    fit: Option<Fit>,
}

/// What stands in the list, and what the player does with it.
pub struct List {
    lines: Vec<Line>,
    sources: Vec<String>,
    /// What there is to pay with, and the engine of the train to be changed.
    cash: Option<i64>,
    now: Option<usize>,
    metric: bool,
    text: String,
    sel: Sel,
    pub boxes: Boxes,
    first: usize,
    /// The engine chosen, by its number in the game.
    pub chosen: Option<usize>,
    clicked: (f64, usize),
    /// Those in sight, in their order.
    shown: Vec<usize>,
}

impl List {
    /// The engines `which` of `all`; `cost` tells the price and the upkeep of each, `sources` who
    /// brings them.
    pub fn new(
        all: &[Engine],
        which: &[usize],
        cost: impl Fn(&Engine) -> (i64, i64),
        sources: &[(String, BTreeSet<String>)],
        metric: bool,
    ) -> Self {
        let line = |&k: &usize| {
            let e = &all[k];
            let (price, upkeep) = cost(e);
            Line {
                engine: k,
                id: e.name.clone(),
                name: e.model_name(),
                year: e.year,
                speed: e.max_speed * 10.0,
                price,
                upkeep,
                people: e.passengers_and_mail_only,
                able: true,
                source: sources.iter().position(|s| s.1.contains(&e.name)).map_or(0, |k| k + 1),
                fit: None,
            }
        };
        Self {
            lines: which.iter().map(line).collect(),
            sources: std::iter::once("Base Game".to_string()).chain(sources.iter().map(|s| s.0.clone())).collect(),
            cash: None,
            now: None,
            metric,
            text: String::new(),
            sel: Sel::new(0, 0),
            boxes: Boxes::default(),
            first: usize::MAX,
            chosen: None,
            clicked: (0.0, usize::MAX),
            shown: Vec::new(),
        }
    }

    /// What each would do on the route that is planned, and which are `able` to take its goods; the
    /// money there is, and the engine there now.
    pub fn planned(mut self, fits: Option<Vec<Fit>>, able: impl Fn(usize) -> bool, cash: Option<i64>, now: Option<usize>) -> Self {
        for (l, fit) in self.lines.iter_mut().zip(fits.into_iter().flatten()) {
            l.fit = Some(fit);
        }
        for l in &mut self.lines {
            l.able = able(l.engine);
            l.fit = l.fit.filter(|_| l.able);
        }
        (self.cash, self.now) = (cash, now);
        self
    }

    fn on_route(&self) -> bool {
        self.lines.iter().any(|l| l.fit.is_some())
    }

    /// The lines that `f` lets through and that have the words of `text` in their name, in their order.
    fn order(&self, f: &Filter, text: &str, rules: Option<&Rules>) -> Vec<usize> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let source = self.sources.iter().position(|s| *s == f.source);
        let leaves = |l: &Line| l.fit.map_or(f32::NEG_INFINITY, |x| x.leaves);
        let now = self.lines.iter().find(|l| Some(l.engine) == self.now).map(leaves);
        let route = self.on_route();
        let wanted = |l: &Line| {
            let name = smr_game::lang::tr(&l.name).to_lowercase();
            words.iter().all(|w| name.contains(w) || l.year.to_string() == *w)
                && (f.from == 0 || l.year >= f.from)
                && (f.to == 0 || l.year <= f.to)
                && l.speed >= f.speed as f32
                && (f.price == 0 || l.price <= f.price)
                && source.is_none_or(|s| l.source == s)
                && (f.cargo == 0 || l.people == (f.cargo == 2))
                && (!route || !f.pays || leaves(l) > 0.0)
                && (!route || !f.pulls || l.fit.is_some_and(|x| pulls_well(l.speed, x.speed)))
                && (!f.better || now.is_none_or(|n| leaves(l) > n))
                && (!f.afford || self.cash.is_none_or(|c| l.price <= c))
        };
        let mut rows: Vec<usize> = (0..self.lines.len()).filter(|&k| wanted(&self.lines[k])).collect();
        let best = if route { Column::Leaves } else { Column::Year };
        let (by, up) =
            f.by.filter(|b| route || !matches!(b, Column::Load | Column::Leaves))
                .filter(|b| rules.is_some() || !matches!(b, Column::You | Column::Rivals))
                .map_or((best, false), |b| (b, f.up));
        let off = |l: &Line, side: usize| rules.is_some_and(|r| r.off[side].contains(&l.id));
        let value = |l: &Line| match by {
            Column::You => f32::from(u8::from(!off(l, 0))),
            Column::Rivals => f32::from(u8::from(!off(l, 1))),
            Column::Name => 0.0,
            Column::Year => l.year as f32,
            Column::Speed => l.speed,
            Column::Load => l.fit.map_or(0.0, |x| x.speed),
            Column::Price => l.price as f32,
            Column::Upkeep => l.upkeep as f32,
            Column::Leaves => leaves(l),
        };
        let idle = |l: &Line| matches!(by, Column::Load | Column::Leaves) && l.fit.is_none();
        rows.sort_by(|&a, &b| {
            let (a, b) = (&self.lines[a], &self.lines[b]);
            let first = if by == Column::Name {
                smr_game::lang::tr(&b.name).to_lowercase().cmp(&smr_game::lang::tr(&a.name).to_lowercase())
            } else {
                value(a).total_cmp(&value(b))
            };
            // those that do nothing on the route last either way; of those alike the newest first, then by name
            idle(a).cmp(&idle(b)).then(if up { first } else { first.reverse() }).then(b.year.cmp(&a.year)).then_with(|| a.name.cmp(&b.name))
        });
        rows
    }

    /// The engines in sight, in the order they stand there.
    pub fn in_sight(&self) -> Vec<usize> {
        self.shown.iter().map(|&k| self.lines[k].engine).collect()
    }

    pub fn count(&self) -> (usize, usize) {
        (self.shown.len(), self.lines.len())
    }

    /// The ids of the engines in sight.
    pub fn ids_in_sight(&self) -> impl Iterator<Item = &String> {
        self.shown.iter().map(|&k| &self.lines[k].id)
    }

    /// Room for the lines above the table.
    fn above(&self, rules: bool) -> f32 {
        if rules { 72.0 } else { 100.0 }
    }

    /// The filters and the table in `r`; with `rules` it has their ticks. `idle` is the mouse for
    /// all but the lists that are down. True when a row was clicked twice.
    pub fn show(&mut self, tex: &mut UiTex, r: Rect, f: &mut Filter, mut rules: Option<&mut Rules>, idle: Vec2) -> bool {
        const MOST: usize = 32;
        let press = is_mouse_button_pressed(MouseButton::Left) && !self.boxes.busy();
        let mouse = Vec2::from(mouse_position());
        // the text
        let indent = |label: &str| ui::said(label, 14., Face::Bold) + 10.;
        let find = 4. + indent("Find");
        let line = Rect::new(r.x + find, r.y + 1., 268. - find, field::HEIGHT);
        let on = focus::on(line) && !self.boxes.busy();
        let turned = [KeyCode::Up, KeyCode::Down, KeyCode::PageUp, KeyCode::PageDown].map(|k| on && field::struck(k));
        if on && !turned.contains(&true) && field::typed(&mut self.text, &mut self.sel, MOST) {
            self.first = 0;
        }
        if !self.boxes.busy() {
            field::picked(line, &mut self.text, &mut self.sel, on, MOST);
        }
        ui::bright("Find", r.x + 4.0, r.y + 21.0);
        field::draw(tex, line, &self.text, &mut self.sel, on);
        focus::first(line);
        // the boxes
        let any = |s: String| if s == "0" { "Any".to_string() } else { s };
        let speed = |v: i32| match v {
            0 => "Any".to_string(),
            v if self.metric => format!("{} km/h", kilometers(i64::from(v))),
            v => format!("{v} mph"),
        };
        let at = |x: f32, y: f32, w: f32| Rect::new(r.x + x, r.y + y, w, ui::COMBO);
        let label = |s: &str, x: f32, y: f32| ui::bright(s, r.x + x, r.y + y + 17.0);
        let end = r.w - 4.0;
        label("From", 284.0, 5.0);
        let cargo = 530.0_f32.min(end - 260.);
        label("Cargo", cargo, 5.0);
        label("Years", 4.0, 40.0);
        let from = 4. + indent("Years");
        let to = from + 94. + indent("to");
        let speed_x = to + 98. + indent("Min. Speed");
        let price_x = speed_x + 118. + indent("Max. Price");
        label("to", from + 94., 40.);
        label("Min. Speed", to + 98., 40.);
        label("Max. Price", speed_x + 118., 40.);
        let sources = ["Any", "Base Game"]
            .into_iter()
            .map(|s| smr_game::lang::tr(s).into_owned())
            .chain(self.sources.iter().skip(1).cloned())
            .collect();
        let source = self.sources.iter().position(|s| *s == f.source).map_or(0, |k| k + 1);
        let place = |all: &[i32], v: i32| all.iter().position(|&x| x == v).unwrap_or(0);
        let source_x = 284. + indent("From");
        self.boxes.names(tex, at(source_x, 5., cargo - source_x - 14.), sources, source, true, mouse);
        self.boxes.one(
            tex,
            at(cargo + indent("Cargo"), 5., end - cargo - indent("Cargo")),
            CARGO.map(String::from).to_vec(),
            usize::from(f.cargo).min(2),
            true,
            mouse,
        );
        let years: Vec<String> = YEARS.iter().map(|y| any(y.to_string())).collect();
        self.boxes.one(tex, at(from, 40.0, 84.0), years.clone(), place(&YEARS, f.from), true, mouse);
        self.boxes.one(tex, at(to, 40.0, 84.0), years, place(&YEARS, f.to), true, mouse);
        self.boxes.one(tex, at(speed_x, 40.0, 104.0), SPEEDS.map(speed).to_vec(), place(&SPEEDS, f.speed), true, mouse);
        let prices = PRICES.iter().map(|&p| if p == 0 { "Any".to_string() } else { money(p) }).collect();
        self.boxes.one(tex, at(price_x, 40.0, 116.0), prices, PRICES.iter().position(|&p| p == f.price).unwrap_or(0), true, mouse);
        // what counts on the route
        let route = self.on_route();
        if rules.is_none() {
            let ticks = [
                ("Profitable here", &mut f.pays, route, "If selected, only shows engines that should make a profit on this route."),
                (
                    "Strong enough",
                    &mut f.pulls,
                    route,
                    "If selected, only shows engines that pull the full cars of this route at half their top speed or faster.",
                ),
                (
                    "Better than current",
                    &mut f.better,
                    route && self.now.is_some(),
                    "If selected, only shows engines that should earn more here than the current one.",
                ),
                ("Affordable", &mut f.afford, self.cash.is_some(), "If selected, only shows engines you can afford."),
            ];
            let mut x = r.x;
            for (label, on, live, about) in ticks {
                let b = Rect::new(x, r.y + 71.0, ui::said(label, 14.0, Face::Normal) + 42.0, 24.0);
                x += b.w + 6.0;
                if !live {
                    ui::soft(label, b.x + 30.0, b.y + 16.0, Face::Normal, Color::from_rgba(170, 170, 170, 255), ui::SHADE);
                    tips::over(b, idle, tips::says("Choose the stations and cars first."));
                    continue;
                }
                if press && b.contains(idle) {
                    *on = !*on;
                    self.first = 0;
                }
                ui::check(tex, b, label, *on, idle);
                tips::over(b, idle, tips::says(about));
            }
        }
        // the table
        self.shown = self.order(f, &self.text, rules.as_deref());
        let up = self.above(rules.is_some());
        let table = Rect::new(r.x, r.y + up, r.w, r.h - up);
        let (area, bar, long) = saves::view(table, self.shown.len());
        let seen = (area.h / ROW) as usize;
        let of = |c: Option<usize>, shown: &[usize], lines: &[Line]| c.and_then(|c| shown.iter().position(|&k| lines[k].engine == c));
        if of(self.chosen, &self.shown, &self.lines).is_none() {
            self.chosen = self.shown.first().map(|&k| self.lines[k].engine);
        }
        let now = of(self.chosen, &self.shown, &self.lines).unwrap_or(0);
        if self.first == usize::MAX {
            self.first = now.saturating_sub(seen / 2);
        }
        let page = seen as i64;
        if let Some((_, by)) = turned.into_iter().zip([-1, 1, -page, page]).find(|s| s.0)
            && !self.shown.is_empty()
        {
            let to = (now as i64 + by).clamp(0, self.shown.len() as i64 - 1) as usize;
            self.chosen = Some(self.lines[self.shown[to]].engine);
            self.first = self.first.clamp((to + 1).saturating_sub(seen), to);
        }
        saves::ground(tex, table);
        // a press on a row is for the row, and does not move the window
        hold::control(table);
        let mut columns = Vec::new();
        if rules.is_some() {
            columns.extend([Column::You, Column::Rivals]);
        }
        columns.extend([Column::Name, Column::Year, Column::Speed]);
        if route {
            columns.push(Column::Load);
        }
        columns.extend([Column::Price, Column::Upkeep]);
        if route {
            columns.push(Column::Leaves);
        }
        let wide = |c: &Column| {
            if rules.is_some() && *c != Column::Name { c.wide().max(ui::said(c.label(), 14., Face::Bold) + 20.) } else { c.wide() }
        };
        let rest = area.w - columns.iter().map(wide).sum::<f32>();
        let mut x = area.x;
        let columns: Vec<(Column, Rect)> = columns
            .into_iter()
            .map(|c| {
                let w = if c == Column::Name { rest } else { wide(&c) };
                x += w;
                (c, Rect::new(x - w, table.y + 1.0, w, area.y - table.y - 1.0))
            })
            .collect();
        let by = f.by.unwrap_or(if route { Column::Leaves } else { Column::Year });
        for &(c, h) in &columns {
            let arrow = (by == c).then_some(f.by.is_some() && f.up);
            saves::header(tex, h, c.label(), !matches!(c, Column::Name | Column::You | Column::Rivals), arrow, idle);
            tips::over(h, idle, tips::says(c.about()));
            if press && h.contains(idle) {
                // names from A on, all else the most first; once more turns it round
                f.up = if by == c { !(f.by.is_some() && f.up) } else { false };
                f.by = Some(c);
                self.first = 0;
            }
        }
        self.first = if long { ui::scroll(tex, bar, table, self.shown.len(), seen, self.first.min(self.shown.len()), idle) } else { 0 };
        let mut open = false;
        clip(Some(area));
        for (k, &i) in self.shown.iter().enumerate().skip(self.first).take(seen + 1) {
            let l = &self.lines[i];
            let row = Rect::new(area.x, area.y + (k - self.first) as f32 * ROW, area.w, ROW);
            let over = area.contains(idle) && row.contains(idle);
            let tick =
                columns.iter().take(if rules.is_some() { 2 } else { 0 }).position(|c| over && c.1.x <= idle.x && idle.x < c.1.x + c.1.w);
            if press && over {
                if let (Some(side), Some(r)) = (tick, rules.as_deref_mut()) {
                    if !r.off[side].remove(&l.id) {
                        r.off[side].insert(l.id.clone());
                    }
                } else {
                    // twice on the same row takes it
                    open |= self.clicked.1 == l.engine && get_time() - self.clicked.0 < 0.4;
                    self.clicked = (get_time(), l.engine);
                }
                self.chosen = Some(l.engine);
            }
            let chosen = self.chosen == Some(l.engine);
            if chosen {
                ui::bar(tex, row, 0);
            }
            if !l.able && over {
                tips::over(row, idle, tips::says("Carries only passengers and mail. This route has freight."));
            }
            let ink = if chosen {
                ui::CHOSEN
            } else if l.able {
                WHITE
            } else {
                Color::from_rgba(150, 150, 150, 255)
            };
            let cell = |s: &str, x: f32, y: f32| ui::soft(s, x, y, Face::Normal, ink, ui::SHADE);
            for &(c, h) in &columns {
                let y = row.y + 16.0;
                if let Some(side) = [Column::You, Column::Rivals].iter().position(|x| *x == c) {
                    let on = rules.as_deref().is_none_or(|r| !r.off[side].contains(&l.id));
                    let b = Rect::new((h.x + h.w * 0.5 - 12.0).round(), row.y, 24.0, ROW);
                    ui::check(tex, b, "", on, if tick == Some(side) { b.center() } else { Vec2::NEG_ONE });
                    continue;
                }
                let mph = |v: f32| if self.metric { format!("{} km/h", kilometers(v as i64)) } else { format!("{} mph", v as i64) };
                let s = match c {
                    Column::Name => {
                        cell(&ui::dotted(&l.name, h.w - 14.0, 14.0, Face::Normal), h.x + 8.0, y);
                        continue;
                    }
                    Column::Year => l.year.to_string(),
                    Column::Speed => mph(l.speed),
                    Column::Load => l.fit.map_or("-".to_string(), |x| mph(x.speed)),
                    Column::Price => money(l.price),
                    Column::Upkeep => money(l.upkeep),
                    // no more exact than it is
                    _ => l.fit.map_or("-".to_string(), |x| money((x.leaves / 100.0).round() as i64 * 100)),
                };
                cell(&s, (h.x + h.w - 8.0 - ui::said(&s, 14.0, Face::Normal)).round(), y);
            }
        }
        clip(None);
        if self.shown.is_empty() {
            const NONE: &str = "No engines match these filters.";
            ui::soft(
                NONE,
                (area.x + (area.w - ui::said(NONE, 14.0, Face::Normal)) * 0.5).round(),
                area.y + 40.0,
                Face::Normal,
                WHITE,
                ui::SHADE,
            );
        }
        open
    }

    /// The drop-down list that is down goes over all the rest; what was taken in one.
    pub fn end(&mut self, tex: &mut UiTex, f: &mut Filter) -> Option<(usize, usize)> {
        let took = self.boxes.end(tex, Vec2::from(mouse_position()))?;
        match took {
            (0, k) => f.source = k.checked_sub(1).map_or(String::new(), |k| self.sources[k].clone()),
            (1, k) => f.cargo = k as u8,
            (2, k) => f.from = YEARS[k],
            (3, k) => f.to = YEARS[k],
            (4, k) => f.speed = SPEEDS[k],
            (5, k) => f.price = PRICES[k],
            other => return Some((other.0 - BOXES, other.1)),
        }
        self.first = 0;
        None
    }
}

/// Boxes of the list itself: those a window adds come after them.
pub const BOXES: usize = 6;

/// Whether an engine of that top speed pulls its cars well when it goes so fast with them.
fn pulls_well(top: f32, loaded: f32) -> bool {
    loaded >= 0.5 * top
}

/// The window with the engines to choose from, over the hall; `about` says what route it is about.
/// Gives the one chosen and all that were in sight, in their order; None after Cancel.
pub async fn choose(tex: &mut UiTex, list: &mut List, f: &mut Filter, about: &str) -> Option<(usize, Vec<usize>)> {
    let _plain = smr_game::lang::plain();
    const TITLE: &str = "Engines";
    let mut back = Behind::new();
    field::forget();
    crate::pace::next_frame().await;
    loop {
        back.draw();
        let mouse = Vec2::from(mouse_position());
        let r = ui::centred((screen_width() - 40.0).min(860.0), (screen_height() - 40.0).min(680.0));
        hold::drag(TITLE, hold::moved(TITLE, r), mouse);
        let r = hold::moved(TITLE, r);
        let c = ui::inside(r);
        ui::window_over(r, TITLE, 248);
        let idle = list.boxes.begin(mouse);
        let busy = list.boxes.busy();
        let double = list.show(tex, Rect::new(c.x, c.y + 2.0, c.w, c.h - 52.0), f, None, idle);
        let (shown, all) = list.count();
        let low = c.y + c.h - 21.0;
        ui::soft(&ui::dotted(about, c.w - 8.0, 14.0, Face::Normal), c.x + 4.0, low - 13.0, Face::Normal, WHITE, ui::SHADE);
        let clear = Rect::new(c.x + c.w - 235.0, low, 104.0, 19.0);
        let [ok, cancel] = [125.0, 61.0].map(|x| Rect::new(c.x + c.w - x, low, 58.0, 19.0));
        ui::bright(&format!("{shown} of {all}"), c.x + 4.0, low + 14.0);
        ui::button_if(clear, "Clear Filters", *f != Filter::default() || !list.text.is_empty(), idle);
        ui::button_if(ok, "OK", list.chosen.is_some(), idle);
        ui::button(cancel, "Cancel", idle);
        tips::over(clear, idle, tips::says("Shows all engines again, best first."));
        list.end(tex, f);
        popmenu::show(tex);
        tips::show(mouse, tex);
        let clicked = |b: Rect| !busy && is_mouse_button_pressed(MouseButton::Left) && b.contains(mouse);
        if clicked(clear) {
            *f = Filter::default();
            (list.text, list.sel, list.first) = (String::new(), Sel::new(0, 0), 0);
        }
        if !busy && is_key_pressed(KeyCode::Escape) || clicked(cancel) {
            back.draw();
            return None;
        }
        if (double || clicked(ok) || !busy && enter_pressed())
            && let Some(e) = list.chosen
        {
            back.draw();
            return Some((e, list.in_sight()));
        }
        back.next().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Name, year, top speed, price, whether it takes passengers and mail only, what it leaves.
    fn list(engines: &[(&str, i32, f32, i64, bool, Option<f32>)], now: Option<usize>, cash: i64) -> List {
        let line = |(engine, &(name, year, speed, price, people, leaves)): (usize, &(&str, i32, f32, i64, bool, Option<f32>))| Line {
            engine,
            id: name.to_string(),
            name: name.to_string(),
            year,
            speed,
            price,
            upkeep: price / 20,
            people,
            able: leaves.is_some(),
            source: usize::from(name.starts_with("Mod")),
            fit: leaves.map(|leaves| Fit { speed: speed * 0.8, leaves, ..Fit::default() }),
        };
        let mut l = List::new(&[], &[], |_| (0, 0), &[("Mod One".to_string(), BTreeSet::new())], false);
        l.lines = engines.iter().enumerate().map(line).collect();
        (l.now, l.cash) = (now, Some(cash));
        l
    }

    fn some() -> List {
        list(
            &[
                ("Slow", 1840, 40.0, 30_000, false, Some(5_000.0)),
                ("Fast", 1900, 120.0, 150_000, false, Some(40_000.0)),
                ("Mod Express", 1935, 150.0, 260_000, true, None),
                ("Mod Freight", 1930, 80.0, 90_000, false, Some(60_000.0)),
                ("Loser", 1950, 200.0, 400_000, false, Some(-20_000.0)),
            ],
            Some(1),
            200_000,
        )
    }

    #[test]
    fn several_filters_hold_at_once() {
        let l = some();
        let all = Filter::default();
        // on a route the most profitable first, those that do not take its goods at the end
        assert_eq!(l.order(&all, "", None), [3, 1, 0, 4, 2]);
        assert_eq!(l.order(&Filter { pays: true, ..all.clone() }, "", None), [3, 1, 0]);
        assert_eq!(l.order(&Filter { pays: true, from: 1890, speed: 100, ..all.clone() }, "", None), [1]);
        assert_eq!(l.order(&Filter { better: true, afford: true, ..all.clone() }, "", None), [3]);
        assert_eq!(l.order(&Filter { cargo: 2, ..all.clone() }, "", None), [2]);
        assert_eq!(l.order(&Filter { cargo: 1, price: 100_000, to: 1930, ..all.clone() }, "", None), [3, 0]);
        assert_eq!(l.order(&Filter { source: "Mod One".to_string(), ..all.clone() }, "", None), [3, 2]);
        // words of the name in any order, or the year
        assert_eq!(l.order(&all, "EXP mod", None), [2]);
        assert_eq!(l.order(&all, "1900", None), [1]);
        assert_eq!(l.order(&Filter { from: 1960, ..all }, "", None), [0; 0]);
    }

    #[test]
    fn what_does_not_serve_the_route_stands_last_either_way() {
        let l = some();
        let by = |by, up| l.order(&Filter { by: Some(by), up, ..Filter::default() }, "", None);
        assert_eq!(by(Column::Leaves, false), [3, 1, 0, 4, 2]);
        assert_eq!(by(Column::Leaves, true), [4, 0, 1, 3, 2]);
        assert_eq!(by(Column::Load, true), [0, 3, 1, 4, 2]);
        assert_eq!(by(Column::Load, false), [4, 1, 3, 0, 2]);
        assert_eq!(by(Column::Speed, false), [4, 2, 1, 3, 0]);
        assert_eq!(by(Column::Price, true), [0, 3, 1, 2, 4]);
        assert_eq!(by(Column::Year, true), [0, 1, 3, 2, 4]);
        assert_eq!(by(Column::Name, true), [0, 3, 2, 4, 1]);
        // without a route those two columns are not there: the newest first
        let mut l = some();
        l.lines.iter_mut().for_each(|x| x.fit = None);
        assert_eq!(l.order(&Filter { by: Some(Column::Leaves), up: true, ..Filter::default() }, "", None), [4, 2, 3, 1, 0]);
    }
}
