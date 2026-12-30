//! What a player may change about a game (ours): which engines there are and for whom, what things
//! cost and bring, how the world goes, how trains run and how the rivals play. With nothing changed
//! a game is as it would be without them. They are kept with the game, and in files by themselves
//! to play by them again.

use crate::game::Game;
use crate::world::Engine;
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Rules {
    /// Engines that are not sold, by name: to the player, to the rivals (as all the pairs below).
    pub off: [BTreeSet<String>; 2],
    /// Every engine is on sale from the start.
    pub any_year: bool,
    /// Years an engine stays on sale; 0 for ever.
    pub sold_for: f32,
    pub cash: [f32; 2],
    /// Pay for passengers and mail, and for freight.
    pub fares: [f32; 2],
    pub freight: [f32; 2],
    /// Prices.
    pub track: [f32; 2],
    pub stations: [f32; 2],
    pub engines: [f32; 2],
    pub upkeep: [f32; 2],
    pub industries: [f32; 2],
    /// What an industry pays its owner.
    pub shares: [f32; 2],
    pub year: f32,
    pub production: f32,
    pub demand: f32,
    pub growth: [f32; 2],
    pub shrink: bool,
    pub news: f32,
    pub mayors: f32,
    pub patents: f32,
    pub speed: f32,
    pub power: f32,
    pub hills: f32,
    pub curves: f32,
    pub loading: f32,
    pub ageing: f32,
    pub long_passenger_cars: bool,
    /// Trains go by the original's rules.
    pub old_ways: u8,
    /// Rivals play by the original's rules.
    pub old_rivals: u8,
    pub choice: u8,
    /// How fast they act; 0: not at all.
    pub pace: f32,
    /// Years they start later.
    pub head_start: f32,
    pub clear: u8,
    pub temper: u8,
    pub trading: bool,
    pub bidding: bool,
    /// The most trains and stations of each; 0 for no limit.
    pub most_trains: f32,
    pub most_stations: f32,
}

impl Default for Rules {
    fn default() -> Self {
        let one = [1.0; 2];
        Self {
            off: Default::default(),
            any_year: false,
            sold_for: 0.0,
            cash: one,
            fares: one,
            freight: one,
            track: one,
            stations: one,
            engines: one,
            upkeep: one,
            industries: one,
            shares: one,
            year: 1.0,
            production: 1.0,
            demand: 1.0,
            growth: one,
            shrink: true,
            news: 1.0,
            mayors: 1.0,
            patents: 1.0,
            speed: 1.0,
            power: 1.0,
            hills: 1.0,
            curves: 1.0,
            loading: 1.0,
            ageing: 1.0,
            long_passenger_cars: false,
            old_ways: 0,
            old_rivals: 0,
            choice: BEST,
            pace: 1.0,
            head_start: 0.0,
            clear: 0,
            temper: 0,
            trading: true,
            bidding: true,
            most_trains: 0.0,
            most_stations: 0.0,
        }
    }
}

/// How the rivals choose their engines.
pub const BEST: u8 = 0;
pub const NEWEST: u8 = 1;
pub const FASTEST: u8 = 2;
pub const STRONGEST: u8 = 3;
pub const CHEAPEST: u8 = 4;
pub const FAVOURITES: u8 = 5;

/// The numbers to choose from for a rule, and how they are said.
#[derive(Debug)]
pub struct Scale {
    pub values: &'static [f32],
    /// What nothing is called.
    zero: &'static str,
    /// Behind the number; a factor has none.
    unit: Option<&'static str>,
}

const fn times(values: &'static [f32], zero: &'static str) -> Scale {
    Scale { values, zero, unit: None }
}

const PRICE: Scale = times(&[0.0, 0.1, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 5.0, 10.0], "Free");
const PAY: Scale = times(&[0.1, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 5.0, 10.0], "");
const CASH: Scale = times(&[0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 5.0, 10.0, 20.0, 50.0], "");
const RATE: Scale = times(&[0.0, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 5.0, 10.0], "None");
const OFTEN: Scale = times(&[0.0, 0.25, 0.5, 1.0, 2.0, 3.0, 5.0, 10.0], "Never");
const LONG: Scale = times(&[0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0], "");
const FORCE: Scale = times(&[0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 5.0], "");
const EFFECT: Scale = times(&[0.0, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0], "None");
const PACE: Scale = times(&[0.0, 0.1, 0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0], "Stopped");
const START: Scale = Scale { values: &[0.0, 1.0, 2.0, 3.0, 5.0, 10.0, 15.0, 20.0, 30.0, 50.0], zero: "None", unit: Some("years") };
const SOLD: Scale = Scale { values: &[0.0, 10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 75.0], zero: "Forever", unit: Some("years") };
const MOST: Scale =
    Scale { values: &[0.0, 1.0, 2.0, 3.0, 5.0, 10.0, 15.0, 20.0, 30.0, 40.0, 50.0, 75.0, 100.0], zero: "No Limit", unit: Some("") };

impl Scale {
    pub fn said(&self, v: f32) -> String {
        match self.unit {
            _ if v == 0.0 && !self.zero.is_empty() => self.zero.into(),
            None if v == 1.0 => "Normal".into(),
            None => format!("x {}", crate::lang::tr(&((v * 100.0).round() / 100.0).to_string())),
            Some("years") if v == 1.0 => "1 year".into(),
            Some("years") => crate::lang::filled("{} years", v),
            Some(unit) => format!("{v} {unit}").trim_end().into(),
        }
    }

    /// The number of the value nearest to `v`.
    pub fn at(&self, v: f32) -> usize {
        let far = |k: &usize| (self.values[*k] - v).abs();
        (0..self.values.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
    }

    /// `v` when the scale reaches that far.
    fn within(&self, v: f32, otherwise: f32) -> f32 {
        if v.is_finite() { v.clamp(self.values[0], self.values[self.values.len() - 1]) } else { otherwise }
    }
}

/// What is chosen for a rule.
#[derive(Clone, Copy)]
pub enum Kind {
    /// One number for the player and one for the rivals (or for two other things).
    Two(&'static Scale, fn(&mut Rules) -> &mut [f32; 2]),
    One(&'static Scale, fn(&mut Rules) -> &mut f32),
    Check(fn(&mut Rules) -> &mut bool),
    Choice(&'static [&'static str], fn(&mut Rules) -> &mut u8),
}

/// A rule as the window shows it.
pub struct Row {
    pub label: &'static str,
    pub about: &'static str,
    pub kind: Kind,
}

const fn row(label: &'static str, about: &'static str, kind: Kind) -> Row {
    Row { label, about, kind }
}

/// Which engines are sold: above their list.
pub const ENGINES: [Row; 2] = [
    row("All engines from the start", "If selected, every engine can be bought in any year.", Kind::Check(|r| &mut r.any_year)),
    row("Years on Sale", "How long an engine stays on sale.", Kind::One(&SOLD, |r| &mut r.sold_for)),
];

/// The other pages.
pub const PAGES: [(&str, &[Row]); 4] = [
    (
        "Money",
        &[
            row("Starting Cash", "Cash at the start of a game. Has no effect on a game in progress.", Kind::Two(&CASH, |r| &mut r.cash)),
            row("Passenger and Mail Income", "Money earned for delivering passengers and mail.", Kind::Two(&PAY, |r| &mut r.fares)),
            row("Freight Income", "Money earned for delivering all other goods.", Kind::Two(&PAY, |r| &mut r.freight)),
            row("Industry Income", "Money an industry earns for its owner.", Kind::Two(&RATE, |r| &mut r.shares)),
            row("Track Prices", "Cost of track, bridges and tunnels.", Kind::Two(&PRICE, |r| &mut r.track)),
            row("Station Prices", "Cost of stations, annexes and upgrades.", Kind::Two(&PRICE, |r| &mut r.stations)),
            row("Engine Prices", "Cost of new trains and engines.", Kind::Two(&PRICE, |r| &mut r.engines)),
            row("Train Maintenance", "Cost of keeping trains running.", Kind::Two(&PRICE, |r| &mut r.upkeep)),
            row(
                "Industry Prices",
                "Cost of new industries, and the opening bid in industry auctions.",
                Kind::Two(&PRICE, |r| &mut r.industries),
            ),
        ],
    ),
    (
        "World",
        &[
            row("Year Length", "Longer years give you more time in each era. Trains keep their speed.", Kind::One(&LONG, |r| &mut r.year)),
            row("Production", "How fast cities and industries produce and process goods.", Kind::One(&PAY, |r| &mut r.production)),
            row("Demand", "How fast prices recover after deliveries.", Kind::One(&PAY, |r| &mut r.demand)),
            row("City Growth", "How fast cities grow from deliveries.", Kind::One(&RATE, |r| &mut r.growth[0])),
            row("Industry Growth", "How fast industries grow when trains serve them.", Kind::One(&RATE, |r| &mut r.growth[1])),
            row(
                "Cities and industries can shrink",
                "If selected, places without train service get smaller.",
                Kind::Check(|r| &mut r.shrink),
            ),
            row("News Events", "How often events change the prices of goods or shares.", Kind::One(&OFTEN, |r| &mut r.news)),
            row("Mayor Offers", "How often mayors offer cash for a delivery.", Kind::One(&OFTEN, |r| &mut r.mayors)),
            row("Patents", "How often patents come up for auction.", Kind::One(&OFTEN, |r| &mut r.patents)),
        ],
    ),
    (
        "Trains",
        &[
            row("Speed", "Top speed of all engines.", Kind::One(&FORCE, |r| &mut r.speed)),
            row("Power", "How much engines can pull before they slow down.", Kind::One(&FORCE, |r| &mut r.power)),
            row("Hills", "How much hills slow trains down.", Kind::One(&EFFECT, |r| &mut r.hills)),
            row("Curves", "How much curves slow trains down.", Kind::One(&EFFECT, |r| &mut r.curves)),
            row("Loading Time", "How long it takes to load and unload cars.", Kind::One(&EFFECT, |r| &mut r.loading)),
            row(
                "Long passenger cars",
                "Use longer steel passenger and mail cars on new trains, when adding cars or changing engines.",
                Kind::Check(|r| &mut r.long_passenger_cars),
            ),
            row(
                "Engine Wear",
                "How fast engines wear out. Old engines are slower and cost more to maintain.",
                Kind::One(&EFFECT, |r| &mut r.ageing),
            ),
            row(
                "Train Routing",
                "Smart trains plan ahead and wait less. Classic trains only check the next signal.",
                Kind::Choice(&["Smart", ORIGINAL], |r| &mut r.old_ways),
            ),
        ],
    ),
    (
        "Rivals",
        &[
            row(
                "Rival AI",
                "Smart rivals work out the profit of a line or train before they buy it.",
                Kind::Choice(&["Smart", ORIGINAL], |r| &mut r.old_rivals),
            ),
            row(
                "Engine Choice",
                "How rivals pick from the engines you allow them.",
                Kind::Choice(&["Best for the Job", "Newest", "Fastest", "Strongest", "Cheapest", "Favorites"], |r| &mut r.choice),
            ),
            row("Pace", "How fast rivals build and buy.", Kind::One(&PACE, |r| &mut r.pace)),
            row("Your Head Start", "How long rivals wait before they start building.", Kind::One(&START, |r| &mut r.head_start)),
            row(
                "Avoid Your Cities",
                "When rivals stay away from cities you already serve.",
                Kind::Choice(&["Early Years", "Always", "Never"], |r| &mut r.clear),
            ),
            row(
                "Temper",
                "How aggressive rivals are with shares and at auctions.",
                Kind::Choice(&["Normal", "Careful", "Fair", "Bold", "Ruthless"], |r| &mut r.temper),
            ),
            row("Train Limit", "The most trains each rival can have.", Kind::One(&MOST, |r| &mut r.most_trains)),
            row("Station Limit", "The most stations each rival can have.", Kind::One(&MOST, |r| &mut r.most_stations)),
            row(
                "Rivals buy shares",
                "If selected, rivals buy shares in other railroads, including yours.",
                Kind::Check(|r| &mut r.trading),
            ),
            row("Rivals bid at auctions", "If selected, rivals bid for industries and patents.", Kind::Check(|r| &mut r.bidding)),
        ],
    ),
];

/// As the original has it, where that is a choice.
const ORIGINAL: &str = "Classic";

/// All the rows.
pub fn rows() -> impl Iterator<Item = &'static Row> {
    ENGINES.iter().chain(PAGES.iter().flat_map(|p| p.1))
}

impl Row {
    /// Whether `r` says something else here than a plain game.
    pub fn changed(&self, r: &Rules) -> bool {
        let (mut a, mut b) = (r.clone(), Rules::default());
        match self.kind {
            Kind::Two(_, f) => f(&mut a) != f(&mut b),
            Kind::One(_, f) => f(&mut a) != f(&mut b),
            Kind::Check(f) => f(&mut a) != f(&mut b),
            Kind::Choice(_, f) => f(&mut a) != f(&mut b),
        }
    }
}

/// Rules that come with the game, by name; the first are those of a plain one.
pub fn ready() -> Vec<(&'static str, Rules)> {
    let plain = Rules::default;
    vec![
        ("Standard", plain()),
        ("Easy Money", Rules { cash: [3.0, 1.0], fares: [1.5, 1.0], freight: [1.5, 1.0], upkeep: [0.5, 1.0], ..plain() }),
        (
            "Hard Times",
            Rules {
                cash: [0.5, 2.0],
                fares: [0.75, 1.0],
                freight: [0.75, 1.0],
                track: [1.5, 1.0],
                upkeep: [2.0, 1.0],
                demand: 0.75,
                ..plain()
            },
        ),
        ("Boom", Rules { production: 2.0, demand: 2.0, growth: [2.0; 2], shrink: false, ..plain() }),
        ("Long Eras", Rules { year: 4.0, ..plain() }),
        ("Fast Trains", Rules { speed: 1.5, power: 2.0, hills: 0.5, curves: 0.25, loading: 0.5, ..plain() }),
        ("Quiet Rivals", Rules { pace: 0.5, head_start: 5.0, clear: 1, temper: 1, trading: false, bidding: false, ..plain() }),
        ("Ruthless Rivals", Rules { cash: [1.0, 3.0], pace: 3.0, clear: 2, temper: 4, ..plain() }),
        ("Classic Rivals", Rules { old_rivals: 1, choice: NEWEST, ..plain() }),
        ("Train Museum", Rules { any_year: true, choice: FAVOURITES, ageing: 0.0, ..plain() }),
    ]
}

/// The files with rules in the folder `dir`, by name.
pub fn saved(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
    let mut all: Vec<String> =
        files.filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| Some(p.file_stem()?.to_str()?.to_string())).collect();
    all.sort_by_key(|n| n.to_lowercase());
    all
}

/// Where the rules called `name` are kept in `dir`.
pub fn file(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.json"))
}

impl Rules {
    pub fn read(path: &Path) -> Result<Self> {
        Self::from_text(&std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?)
    }

    pub fn from_text(text: &str) -> Result<Self> {
        Ok(serde_json::from_str::<Self>(text)?.tidy())
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Ok(std::fs::write(path, serde_json::to_string_pretty(self)?)?)
    }

    /// The same with every number one the game can go by, whatever a file says.
    pub fn tidy(mut self) -> Self {
        let mut plain = Self::default();
        for r in rows() {
            match r.kind {
                Kind::Two(s, f) => {
                    let to = *f(&mut plain);
                    f(&mut self).iter_mut().zip(to).for_each(|(v, to)| *v = s.within(*v, to));
                }
                Kind::One(s, f) => *f(&mut self) = s.within(*f(&mut self), *f(&mut plain)),
                Kind::Choice(all, f) if usize::from(*f(&mut self)) >= all.len() => *f(&mut self) = 0,
                Kind::Choice(..) | Kind::Check(_) => {}
            }
        }
        self
    }

    /// Other rules by chance, a few of them and none too far from a plain game; the engines stay as
    /// they are ticked. `dice` gives a number below the one it is asked with.
    pub fn surprise(&self, mut dice: impl FnMut(usize) -> usize) -> Self {
        let mut new = Self { off: self.off.clone(), ..Self::default() };
        let all: Vec<&Row> = rows().filter(|r| !matches!(r.kind, Kind::Choice(c, _) if c.contains(&ORIGINAL))).collect();
        for _ in 0..5 + dice(6) {
            let row = all[dice(all.len())];
            let mut near = |s: &Scale, v: f32| {
                let most = s.values.len() - 1;
                // what is counted from nothing is a good deal, or it is left alone
                s.values[if v == 0.0 { most / 2 + dice(most / 2 + 1) } else { (s.at(v) + 3).saturating_sub(dice(7)).min(most) }]
            };
            let mut plain = Self::default();
            match row.kind {
                Kind::Two(s, f) => {
                    let v = near(s, f(&mut plain)[0]);
                    *f(&mut new) = [v, if row.label.starts_with("Starting") { near(s, 1.0) } else { v }];
                }
                Kind::One(s, f) => *f(&mut new) = near(s, *f(&mut plain)),
                Kind::Check(f) => *f(&mut new) ^= true,
                Kind::Choice(all, f) => *f(&mut new) = dice(all.len()) as u8,
            }
        }
        new
    }

    /// How many rules are other than in a plain game, the engines left out as one.
    pub fn changes(&self) -> usize {
        rows().filter(|r| r.changed(self)).count() + usize::from(self.off != Self::default().off)
    }
}

impl Game {
    /// The place of railroad `p` in the pairs of the rules.
    pub(crate) fn side(&self, p: usize) -> usize {
        usize::from(self.players[p].ai)
    }

    /// In a running game, keep the cash and shares each railroad has.
    pub fn change_rules(&mut self, difficulty: usize, rules: Rules) {
        if !self.level().train_table && self.world.difficulties.get(difficulty).is_some_and(|d| !d.train_table) {
            self.difficulty = difficulty;
        }
        if rules != self.rules {
            self.set_rules(rules);
        }
    }

    /// Go by `rules` from now on.
    pub fn set_rules(&mut self, rules: Rules) {
        let old = std::mem::replace(&mut self.rules, rules.tidy());
        let r = &self.rules;
        for (e, &(top, speed, power)) in self.world.engines.iter_mut().zip(&self.plain) {
            (e.max_speed, e.speed0, e.power, e.wear) = (top * r.speed, speed * r.speed, power * r.power, r.ageing);
        }
        for t in &mut self.trains {
            if let Some(e) = self.world.engines.iter().find(|e| e.name == t.engine.name) {
                (t.engine.max_speed, t.engine.speed0, t.engine.power, t.engine.wear) = (e.max_speed, e.speed0, e.power, e.wear);
            }
        }
        if r.year != old.year {
            let turns = (self.world.turns_per_month as f32 * r.year).round().max(1.0) as u32;
            let c = &mut self.calendar;
            let was = std::mem::replace(&mut c.turns, turns);
            c.subtick = c.subtick.min(turns - 1);
            c.cycle = c.cycle / was * turns + c.subtick;
            // patents are held for so many months
            for h in &mut self.events.held {
                h.left = (i64::from(h.left) * i64::from(turns) / i64::from(was)) as i32;
            }
        }
        // a new draw of what comes more or less often now
        if r.news != old.news {
            self.events.event_in = 0;
        }
        if r.patents != old.patents {
            self.events.patent_in = 0;
        }
        if r.mayors != old.mayors {
            self.events.mayor_in = None;
        }
        if r.old_rivals != old.old_rivals {
            // what one kind of rival has in hand the other cannot finish
            for p in self.players.iter_mut().filter(|p| p.ai) {
                let s = &mut p.ai_state;
                (s.job, s.pending, s.wanted, s.line_to) = (None, None, None, None);
                (s.rescore, s.look) = (true, true);
            }
        }
        self.liked.clear();
        crate::ways::by_original(self.rules.old_ways == 1);
    }

    /// The rivals reckon for themselves (`worth.rs`), or else go by the original's rules.
    pub(crate) fn clever(&self) -> bool {
        crate::ways::clever() && self.rules.old_rivals == 0
    }

    /// The same for rival `p` alone.
    pub(crate) fn clever_for(&self, p: usize) -> bool {
        self.clever() && self.players.get(p).is_none_or(|x| x.brain & crate::ai::BY_ORIGINAL == 0)
    }

    /// How much of a robber baron rival `p` is.
    pub(crate) fn robber(&self, p: usize) -> u32 {
        match self.rules.temper {
            0 => self.players[p].robber,
            n => u32::from(n) - 1 + u32::from(n == 4),
        }
    }

    /// The price of a station for railroad `p` that costs `cost` in a plain game.
    pub fn station_cost(&self, p: usize, cost: i64) -> i64 {
        (cost as f64 * f64::from(self.rules.stations[self.side(p)])) as i64
    }

    /// The same for an industry to be built.
    pub fn industry_cost(&self, p: usize, cost: i64) -> i64 {
        (cost as f64 * f64::from(self.rules.industries[self.side(p)])) as i64
    }

    /// What engine `e` costs railroad `p` by the way.
    pub fn upkeep_of(&self, p: usize, e: &Engine) -> i64 {
        (e.maintenance as f64 * f64::from(self.rules.upkeep[self.side(p)])) as i64
    }

    /// Steps a car takes to be loaded where a plain game has `turn`, beside the two it takes anyway.
    pub(crate) fn turn_time(&self, turn: u32) -> u32 {
        ((turn + 2) as f32 * self.rules.loading).round().max(2.0) as u32 - 2
    }

    /// Whether another train is one too many for rival `p`.
    pub(crate) fn enough_trains(&self, p: usize) -> bool {
        let most = self.rules.most_trains as usize;
        self.players[p].ai && most > 0 && self.trains.iter().filter(|t| t.owner == p).count() >= most
    }

    pub(crate) fn enough_stations(&self, p: usize) -> bool {
        let most = self.rules.most_stations as usize;
        self.players[p].ai && most > 0 && self.net.stations.iter().filter(|s| s.owner == p).count() >= most
    }

    /// The engines railroad `p` can buy this year, the oldest first: on every map all the game has
    /// whose year has come, our own choice (the original sells the map's own list; 1.1 all of
    /// them in Train Table with "Use All Trains"). Train Table asks for no year. Of those left in
    /// the list the oldest are sold when none has its year yet, and the newest when all are gone.
    pub fn engines_for(&self, p: usize) -> Vec<usize> {
        let (r, now) = (&self.rules, self.calendar.year as i32);
        let off = &r.off[self.side(p)];
        let all: Vec<&Engine> = self.world.engines.iter().collect();
        let mut sale: Vec<usize> = (0..all.len()).filter(|&e| !off.contains(&all[e].name)).collect();
        if sale.is_empty() {
            sale = (0..all.len()).collect();
        }
        sale.sort_by_key(|&e| all[e].year);
        if self.level().train_table || r.any_year {
            return sale;
        }
        let mut open: Vec<usize> = sale.iter().copied().filter(|&e| all[e].year <= now).collect();
        if open.is_empty() && !off.is_empty() {
            let first = sale.first().map(|&e| all[e].year);
            open = sale.iter().copied().filter(|&e| Some(all[e].year) == first).collect();
        }
        if r.sold_for > 0.0
            && let Some(last) = open.last().map(|&e| all[e].year)
        {
            let since = (now - r.sold_for as i32).min(last);
            open.retain(|&e| all[e].year >= since);
        }
        open
    }

    /// Whether railroad `p` can buy engine `e` now, or why not.
    pub(crate) fn check_engine(&self, p: usize, e: usize) -> Result<()> {
        if self.engines_for(p).contains(&e) {
            return Ok(());
        }
        let e = &self.world.engines[e];
        anyhow::ensure!(e.year <= self.calendar.year as i32, "{} is not available before {}", e.model_name(), e.year);
        anyhow::bail!("{} is not on sale", e.model_name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Difficulty, World, install_dir};

    fn game() -> Option<Game> {
        let install = install_dir();
        install.exists().then(|| Game::new(World::load_us_east(&install).unwrap()))
    }

    #[test]
    fn changing_level_in_play_keeps_cash_shares_and_train_table_mode() {
        let difficulties = vec![
            Difficulty { train_table: true, ..Difficulty::investor() },
            Difficulty::investor(),
            Difficulty { track_cost: 2.0, ..Difficulty::investor() },
        ];
        let mut g = Game::new(World { difficulties, ..Default::default() });
        g.players[0].cash = 123;
        g.companies[0].held[0] = 2;
        g.change_rules(2, Rules::default());
        assert_eq!((g.difficulty, g.level_of(0).track_cost), (2, 2.0));
        g.change_rules(0, Rules { track: [1.5, 1.0], ..Default::default() });
        assert_eq!((g.difficulty, g.level_of(0).track_cost), (2, 3.0));
        assert_eq!((g.players[0].cash, g.companies[0].held[0]), (123, 2));
        g.difficulty = 0;
        g.change_rules(1, Rules::default());
        assert_eq!((g.difficulty, g.rules), (0, Rules::default()));
    }

    #[test]
    fn a_surprise_is_a_few_rules_the_game_can_go_by() {
        let mut seed = 1_u32;
        let mut dice = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % n
        };
        let start = Rules { off: [["A".to_string()].into(), BTreeSet::new()], old_ways: 1, ..Rules::default() };
        let all: Vec<Rules> = (0..300).map(|_| start.surprise(&mut dice)).collect();
        for r in &all {
            assert_eq!(r.clone().tidy(), *r);
            assert!(r.changes() <= 11 && r.off == start.off && r.pace > 0.0 && r.production > 0.0);
            assert_eq!((r.old_ways, r.old_rivals), (0, 0));
        }
        assert!(all.iter().filter(|r| r.changes() > 2).count() > 250);
        for row in rows().filter(|r| !matches!(r.kind, Kind::Choice(c, _) if c.contains(&ORIGINAL))) {
            assert!(all.iter().any(|r| row.changed(r)), "{} never comes up", row.label);
        }
    }

    /// A game with rivals goes on by any rules the window may draw, also when others come on the
    /// way, and a saved one goes on as the one in memory.
    #[test]
    #[ignore = "needs the original game"]
    fn games_go_on_by_any_rules() {
        let _smart = crate::ways::Smart::on();
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let land = World::load_us_east(&install).unwrap();
        let games: u32 = std::env::var("SMR_RULES").ok().and_then(|n| n.parse().ok()).unwrap_or(4);
        for game in 1..=games {
            let mut seed = game.wrapping_mul(2_654_435_761);
            let mut dice = |n: usize| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 16) as usize % n
            };
            let mut draw = || {
                let mut r = Rules::default().surprise(&mut dice);
                (r.old_ways, r.old_rivals) = (u8::from(dice(6) == 0), u8::from(dice(6) == 0));
                r
            };
            let mut g = Game::new(land.clone());
            g.set_rules(draw());
            g.rng = game;
            g.add_ai(3);
            g.start_cities(None);
            for k in 1..=5_000 {
                g.step();
                if k % 100 == 0 {
                    let bad = crate::health::check(&g);
                    assert!(bad.is_empty(), "game {game}, step {k}: {}\n{:?}", bad[0].what, g.rules);
                }
                if k % 2_000 == 0 {
                    g.set_rules(draw());
                }
            }
            let path = std::env::temp_dir().join(format!("smr-rules-{}-{game}.json", std::process::id()));
            g.save_game(&path).unwrap();
            let mut h = Game::load_game(land.clone(), &path).unwrap();
            std::fs::remove_file(&path).ok();
            assert_eq!(h.rules, g.rules);
            g.world.shore.clone_from(&h.world.shore);
            g.begin_as_loaded();
            for k in 0..800 {
                let at = |g: &Game| {
                    (g.players.iter().map(|p| p.cash).collect::<Vec<_>>(), g.trains.iter().map(|t| t.dist.to_bits()).collect::<Vec<_>>())
                };
                assert_eq!(at(&g), at(&h), "game {game}, {k} steps on: {:?}", g.rules);
                g.step();
                h.step();
            }
        }
    }

    #[test]
    fn every_rule_is_kept_and_nonsense_put_right() {
        let mut all = Rules::default();
        assert_eq!((all.changes(), all.clone().tidy()), (0, Rules::default()));
        for (n, r) in rows().enumerate() {
            match r.kind {
                Kind::Two(s, f) => f(&mut all)[n % 2] = *s.values.last().unwrap(),
                Kind::One(s, f) => *f(&mut all) = *s.values.last().unwrap(),
                Kind::Check(f) => *f(&mut all) = !*f(&mut Rules::default()),
                Kind::Choice(names, f) => *f(&mut all) = names.len() as u8 - 1,
            }
            assert!(r.changed(&all), "{}", r.label);
            assert_eq!(all.changes(), n + 1, "{} changes a rule of its own", r.label);
        }
        all.off[1].insert("Big Boy".into());
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(Rules::from_text(&text).unwrap(), all);
        // a file of an older version, and one somebody has written in
        assert_eq!(Rules::from_text("{}").unwrap(), Rules::default());
        let odd = Rules::from_text(r#"{"cash":[-3.0,1e30],"choice":200,"year":0.0,"unheard":1}"#).unwrap();
        assert_eq!((odd.cash, odd.choice, odd.year), ([0.25, 50.0], 0, 0.5));
        assert!(ready().iter().skip(1).all(|(_, r)| r.changes() > 0 && r.clone().tidy() == *r));
        let said = |s: &Scale| s.values.iter().map(|&v| s.said(v)).collect::<Vec<_>>().join(", ");
        assert_eq!(said(&RATE), "None, x 0.25, x 0.5, x 0.75, Normal, x 1.5, x 2, x 3, x 5, x 10");
        assert_eq!(said(&START), "None, 1 year, 2 years, 3 years, 5 years, 10 years, 15 years, 20 years, 30 years, 50 years");
        assert!(said(&MOST).starts_with("No Limit, 1, 2, 3, 5"));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn engines_are_sold_by_the_list_of_each_side() {
        let Some(mut g) = game() else { return };
        g.add_ai(1);
        let year = |g: &Game, e: usize| g.world.engines[e].year;
        let now = g.calendar.year as i32;
        let plain = g.engines_for(0);
        assert!(!plain.is_empty() && plain.iter().all(|&e| year(&g, e) <= now));
        assert_eq!(plain, g.engines_for(1));
        // one off the player's list only
        let name = g.world.engines[plain[0]].name.clone();
        let mut r = Rules::default();
        r.off[0].insert(name);
        g.set_rules(r.clone());
        assert_eq!((g.engines_for(0), g.engines_for(1).len()), (plain[1..].to_vec(), plain.len()));
        assert!(g.check_engine(0, plain[0]).is_err() && g.check_engine(1, plain[0]).is_ok());
        // only late ones left: the first of them is there all the same
        let late = (0..g.world.engines.len()).filter(|&e| year(&g, e) > now + 50).min_by_key(|&e| year(&g, e)).unwrap();
        let first = year(&g, late);
        r.off[0] = g.world.engines.iter().filter(|e| e.year < first).map(|e| e.name.clone()).collect();
        g.set_rules(r.clone());
        assert!(g.engines_for(0).contains(&late) && g.engines_for(0).iter().all(|&e| year(&g, e) == first));
        assert!(g.usual_engine().is_some());
        // none ticked counts for all
        r.off[0] = g.world.engines.iter().map(|e| e.name.clone()).collect();
        g.set_rules(r.clone());
        assert_eq!(g.engines_for(0), plain);
        g.set_rules(Rules { any_year: true, ..Default::default() });
        assert_eq!(g.engines_for(1).len(), g.world.engines.len());
        g.set_rules(Rules { sold_for: 10.0, ..Default::default() });
        g.calendar.year = 1950;
        assert!(g.engines_for(0).iter().all(|&e| (1940..=1950).contains(&year(&g, e))));
        // when the last of them is long gone it is still sold
        g.calendar.year = 2300;
        assert!(!g.engines_for(0).is_empty());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn rivals_choose_among_engines_none_of_which_is_the_worse_in_every_way() {
        let Some(mut g) = game() else { return };
        g.add_ai(3);
        g.calendar.year = 1960;
        let sale = g.engines_for(1);
        let best = g.engines_to_choose(1);
        assert!(best.len() >= 3 && best.len() < sale.len(), "{} of {}", best.len(), sale.len());
        let e = |k: usize| &g.world.engines[k];
        for &a in &best {
            let worse = |b: &&usize| {
                let (a, b) = (e(a), e(**b));
                (b.passengers_and_mail_only <= a.passengers_and_mail_only)
                    && [b.max_speed / a.max_speed, b.speed0 / a.speed0].iter().all(|x| *x > 1.05)
                    && b.power > a.power
                    && [a.cost as f32 / b.cost as f32, a.maintenance as f32 / b.maintenance as f32].iter().all(|x| *x > 1.25)
            };
            assert!(sale.iter().find(worse).is_none(), "{} is worse than {:?}", e(a).name, sale.iter().find(worse).map(|&b| &e(b).name));
        }
        assert_eq!(best, g.engines_to_choose(1), "it knows its own mind");
        g.know_engines(1);
        assert_eq!(best, g.engines_to_choose(1));
        let choose = |g: &mut Game, choice: u8| {
            g.set_rules(Rules { choice, ..Default::default() });
            g.engines_to_choose(2)
        };
        let of = |g: &Game, all: &[usize], v: fn(&Engine) -> f32| all.iter().map(|&k| v(&g.world.engines[k])).fold(f32::MIN, f32::max);
        let one = choose(&mut g, NEWEST);
        assert!(one.len() == 1 && !g.world.engines[one[0]].passengers_and_mail_only);
        let fast = choose(&mut g, FASTEST);
        assert_eq!(of(&g, &fast, |e| e.max_speed), of(&g, &sale, |e| e.max_speed));
        let strong = choose(&mut g, STRONGEST);
        assert_eq!(of(&g, &strong, |e| e.power), of(&g, &sale, |e| e.power));
        let cheap = choose(&mut g, CHEAPEST);
        assert!(cheap.len() <= 2 && of(&g, &cheap, |e| -(e.cost as f32)) == of(&g, &sale, |e| -(e.cost as f32)));
        let own = choose(&mut g, FAVOURITES);
        assert!(!own.is_empty() && own.iter().any(|&k| !g.world.engines[k].passengers_and_mail_only));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn prices_pay_and_trains_go_by_the_rules() {
        let Some(mut g) = game() else { return };
        g.add_ai(1);
        let goods: Vec<usize> = [1, 3].map(|c| g.world.goods.iter().position(|x| x.class == c).unwrap()).to_vec();
        let prices = |g: &Game, p: usize| goods.iter().map(|&x| g.price_for(p, x) as f64).collect::<Vec<_>>();
        let (you, them) = (prices(&g, 0), prices(&g, 1));
        let engine = g.world.engines[0].clone();
        let dear = g.train_price(&engine);
        let turns = g.calendar.turns;
        (g.calendar.subtick, g.calendar.cycle) = (turns - 1, 24 * turns - 1);
        g.set_rules(Rules {
            fares: [2.0, 1.0],
            freight: [1.0, 3.0],
            engines: [0.5, 1.0],
            stations: [0.0, 2.0],
            year: 0.5,
            speed: 2.0,
            power: 3.0,
            loading: 0.0,
            cash: [2.0, 1.0],
            ..Default::default()
        });
        let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a / b - 1.0).abs() < 0.01);
        assert!(near(&prices(&g, 0), &[2.0 * you[0], you[1]]) && near(&prices(&g, 1), &[them[0], 3.0 * them[1]]));
        assert!((g.train_price(&engine) - dear / 2).abs() <= 1);
        assert_eq!((g.station_cost(0, 50_000), g.station_cost(1, 50_000)), (0, 100_000));
        assert_eq!((g.calendar.turns, g.calendar.subtick, g.calendar.cycle), (turns / 2, turns / 2 - 1, 12 * turns - 1));
        let fast = &g.world.engines[0];
        assert_eq!((fast.max_speed, fast.power, g.turn_time(4)), (2.0 * engine.max_speed, 3.0 * engine.power, 0));
        g.set_difficulty(1);
        assert_eq!(g.players[0].cash, 2 * g.level().starting_cash);
        // and back
        g.set_rules(Rules::default());
        let back = &g.world.engines[0];
        assert_eq!((back.max_speed, back.power, g.calendar.turns, g.turn_time(4)), (engine.max_speed, engine.power, turns, 4));
        assert_eq!((prices(&g, 0), prices(&g, 1)), (you, them));
    }
}
