//! Scenario eras, victory conditions and the retirement score.

use crate::events::{Page, Paper};
use crate::game::Game;
use crate::network::Serves;
use crate::world::{City, city_tagged};
use smr_data::XmlElement;

/// One `<Condition>` of an era, its words in any letter case. Cities are numbers in [`crate::world::World::cities`]; `None`
/// is any of them: `ANY_CITY`, and every name the map does not have.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    ConnectCities(Vec<usize>),
    /// Station size (3 = Terminal) in a city.
    BuildDepot(Vec<(u32, Option<usize>)>),
    /// Carloads of a good (`None` = any) from a city to a city.
    ShipGoods(Vec<(Option<String>, f32, Option<usize>, Option<usize>)>),
    NetWorth(i64),
    /// Percent of stock: 0 MY_STOCK, 1 ANY_STOCK_BUT_SELF, 2 ALL_STOCK_BUT_SELF.
    OwnStock(u8, u32),
    /// Industry type name in a city.
    OwnIndustry(Vec<(String, Option<usize>)>),
    /// (target level, city, initial level, iGrowQuantity); levels Village 0 .. Metropolis 3.
    GrowCity(Vec<(u32, Option<usize>, u32, u32)>),
    /// Checked when a train of ours sets a personal best.
    SpeedRecord {
        engine: Option<String>,
        stops: [Option<usize>; 2],
        good: Option<String>,
        speed: f32,
    },
    /// A type no map of the game has (StockPrice, StockOwnership, Time).
    Other(String),
}

/// What the Victory report says under a goal that is won or lost.
fn goal_end(g: &Goal, won: bool) -> String {
    let worth = |x: &i64| crate::players::money(*x);
    match (g, won) {
        (Goal::ConnectCities(_), true) => "Success! You connected all the cities!".into(),
        (Goal::ConnectCities(_), false) => "Failure! You failed to connect the cities to your line.".into(),
        (Goal::BuildDepot(_), true) => "Success!".into(),
        (Goal::BuildDepot(_), false) => "Failure.".into(),
        (Goal::ShipGoods(_), true) => "Success! You shipped all the goods.".into(),
        (Goal::ShipGoods(_), false) => "Failure! You failed to ship all the goods.".into(),
        (Goal::NetWorth(x), true) => format!("Success! You amassed {} in net worth.", worth(x)),
        (Goal::NetWorth(x), false) => format!("Failure. You failed to create {} in net worth.", worth(x)),
        (Goal::OwnStock(0, n), true) => format!("Success! You bought {n}% of your own stock."),
        (Goal::OwnStock(0, n), false) => format!("Failure. You failed to acquire {n}% of your own stock."),
        (Goal::OwnStock(1, n), true) => format!("Success! You bought {n}% of an opponent's stock."),
        (Goal::OwnStock(1, n), false) => format!("Failure. You failed to acquire {n}% of an opponent's stock."),
        (Goal::OwnStock(_, 100), true) => "Success! You bought out all your opponents!.".into(),
        (Goal::OwnStock(_, 100), false) => "Failure. You failed to buy out all your opponents.".into(),
        (Goal::OwnIndustry(_), true) => "Success! You gained ownership of the required industries.".into(),
        (Goal::OwnIndustry(_), false) => "Failure! You failed to gain ownership of the required industries.".into(),
        (Goal::GrowCity(_), true) => "Success! You expanded the city".into(),
        (Goal::GrowCity(_), false) => "Failure. You failed to expand the city".into(),
        (Goal::SpeedRecord { .. }, true) => "Success! You attained a speed record".into(),
        (Goal::SpeedRecord { .. }, false) => "Failure. You failed to achieve a speed record".into(),
        (Goal::OwnStock(..) | Goal::Other(_), true) => "Success!".into(),
        (Goal::OwnStock(..) | Goal::Other(_), false) => "Failure!".into(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub goal: Goal,
    pub required: bool,
    pub text: String,
    pub headline: String,
    /// Success newspaper: masthead, text, picture.
    pub paper: (String, String, String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Era {
    pub name: String,
    /// szEraDescription: the era introduction text.
    pub description: String,
    pub begin: (u32, u32),
    /// Last (month, year) of the era.
    pub end: (u32, u32),
    pub conditions: Vec<Condition>,
}

/// What a goal names, unless that is the word for any.
fn unless<'a>(any: &str, name: Option<&'a str>) -> Option<&'a str> {
    name.filter(|n| !n.eq_ignore_ascii_case(any))
}

fn num<T: std::str::FromStr>(e: &XmlElement, f: &str) -> Option<T> {
    e.value(f).and_then(|v| v.trim().parse().ok())
}

/// `<Eras>` of a scenario file with those cities.
pub fn parse_eras(scenario: &XmlElement, cities: &[City]) -> Vec<Era> {
    let Some(eras) = scenario.child("Eras") else { return Vec::new() };
    eras.named("Era")
        .map(|e| Era {
            name: e.value("szEraName").unwrap_or("").to_string(),
            description: e.value("szEraDescription").unwrap_or("").trim().to_string(),
            begin: (num(e, "iEraBeginMonth").unwrap_or(1), num(e, "iEraBeginYear").unwrap_or(0)),
            end: (num(e, "iEraEndMonth").unwrap_or(12), num(e, "iEraEndYear").unwrap_or(9999)),
            conditions: e
                .child("VictoryConditions")
                .map(|v| v.named("Condition").map(|c| parse_condition(c, cities)).collect())
                .unwrap_or_default(),
        })
        .collect()
}

fn parse_condition(c: &XmlElement, cities: &[City]) -> Condition {
    let city = |tag: Option<&str>| city_tagged(cities, tag?);
    let word = |e: &XmlElement, f: &str| e.value(f).unwrap_or("").to_ascii_lowercase();
    let goal = match word(c, "szType").as_str() {
        "connectcities" => Goal::ConnectCities(
            c.child("ConnectionList").map(|l| l.named("szCity").filter_map(|x| city(Some(x.text.trim()))).collect()).unwrap_or_default(),
        ),
        "buildstuff" => Goal::BuildDepot(
            c.child("BuildList")
                .map(|l| {
                    l.named("BuildListItem")
                        .filter(|i| word(i, "szObjectType") == "depot")
                        .map(|i| {
                            let size = match word(i, "szObjectName").as_str() {
                                "terminal" => 3,
                                "station" => 2,
                                _ => 1,
                            };
                            (size, city(i.value("szCityLocation")))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        ),
        "shipgoods" => Goal::ShipGoods(
            c.child("GoodsList")
                .map(|l| {
                    l.named("GoodsListItem")
                        .map(|i| {
                            let good = unless("ANY_GOOD", i.value("szGood")).map(str::to_string);
                            (good, num(i, "iCarloads").unwrap_or(0.0), city(i.value("szCityFrom")), city(i.value("szCityTo")))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        ),
        "networth" => Goal::NetWorth(num(c, "iThreshold").unwrap_or(0)),
        "ownstock" => Goal::OwnStock(
            match word(c, "szStockTarget").as_str() {
                "my_stock" => 0,
                "any_stock_but_self" => 1,
                _ => 2,
            },
            num(c, "iPercentage").unwrap_or(50),
        ),
        "speedrecord" => Goal::SpeedRecord {
            engine: unless("ANY_TRAIN", c.value("szTrainTagName")).map(crate::world::engine_id),
            stops: [city(c.value("szStop1")), city(c.value("szStop2"))],
            good: unless("ANY_GOOD", c.value("szGood")).map(str::to_string),
            speed: num(c, "fSpeed").unwrap_or(0.0),
        },
        "ownstuff" => Goal::OwnIndustry(
            c.child("OwnList")
                .map(|l| {
                    l.named("OwnListItem")
                        .filter(|i| word(i, "szObjectType") == "industry")
                        .map(|i| (i.value("szObjectName").unwrap_or("").to_string(), city(i.value("szCityLocation"))))
                        .collect()
                })
                .unwrap_or_default(),
        ),
        "growcity" => Goal::GrowCity(
            c.child("GrowCityList")
                .map(|l| {
                    l.named("GrowCityListItem")
                        .map(|i| {
                            // the four words, whatever kinds the scenario has
                            let level =
                                |f| ["village", "town", "city", "metropolis"].iter().position(|w| *w == word(i, f)).unwrap_or(0) as u32;
                            (
                                level("szTargetSize"),
                                city(i.value("szCityTagName")),
                                level("szInitialSize"),
                                num(i, "iGrowQuantity").unwrap_or(1),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        ),
        _ => Goal::Other(c.value("szType").unwrap_or("").to_string()),
    };
    Condition {
        goal,
        required: num::<u32>(c, "bRequired").unwrap_or(1) != 0,
        text: c.value("szDescription").unwrap_or("").to_string(),
        headline: c.value("szNewspaperHeadlineSuccess").unwrap_or("").to_string(),
        paper: (
            c.value("szNewspaperTitleSuccess").unwrap_or("").to_string(),
            c.value("szNewspaperTextSuccess").unwrap_or("").to_string(),
            c.value("szNewspaperBitmapSuccess").unwrap_or("").to_string(),
        ),
    }
}

/// Progress of the human through the eras.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Progress {
    /// Era being played (index into `World::eras`); `eras.len()` when all are over.
    pub era: usize,
    /// Older saves: how many eras before the chosen Start Year `won` leaves out.
    #[serde(default)]
    pub start_era: usize,
    /// Conditions met per era (a met condition stays met).
    pub met: Vec<Vec<bool>>,
    /// Eras finished with every required condition met.
    pub won: Vec<bool>,
    /// Carloads shipped by the human: (good, from city, to city) → carloads.
    pub shipped: Vec<(usize, Option<usize>, Option<usize>, f32)>,
    /// World speed record, mph (0 = none yet).
    #[serde(default)]
    pub speed_record: f32,
    /// Average speed of the human's train that last beat its own best.
    #[serde(default)]
    pub speed_reached: f32,
    /// End Year (0 = none); set once the player goes on after it (the original grants 100 years, then
    /// ends every New Year; here the number itself says nothing); and the game-over flag.
    #[serde(default)]
    pub end_year: u32,
    #[serde(default)]
    pub years_left: Option<u32>,
    #[serde(default)]
    pub over: bool,
    /// The human has taken over every rival ("Monopoly" victory, always on).
    #[serde(default)]
    pub monopoly: bool,
}

impl Game {
    /// City a station serves (its city, or the city of its in-city industry).
    pub fn station_city(&self, s: usize) -> Option<usize> {
        match self.net.stations[s].serves {
            Serves::City(c) => Some(c),
            Serves::Industry(i) => self.world.industries[i].city,
        }
    }

    pub(crate) fn progress(&self, owner: usize) -> Option<&Progress> {
        if owner == 0 { Some(&self.goals) } else { self.players.get(owner)?.progress.as_deref() }
    }

    fn progress_mut(&mut self, owner: usize) -> Option<&mut Progress> {
        if owner == 0 { Some(&mut self.goals) } else { self.players.get_mut(owner)?.progress.as_deref_mut() }
    }

    /// Record a delivery for ShipGoods goals (human only).
    pub(crate) fn record_shipment(&mut self, owner: usize, good: usize, from: Option<usize>, to: usize, carloads: f32) {
        let key = (good, from, self.station_city(to));
        let Some(progress) = self.progress_mut(owner) else { return };
        match progress.shipped.iter_mut().find(|e| (e.0, e.1, e.2) == key) {
            Some(e) => e.3 += carloads,
            None => progress.shipped.push((key.0, key.1, key.2, carloads)),
        }
    }

    /// Carloads brought so far that count for this item of a ShipGoods goal.
    fn shipped_for(&self, progress: &Progress, (good, _, from, to): &(Option<String>, f32, Option<usize>, Option<usize>)) -> f32 {
        let of = |g: usize| good.as_ref().is_none_or(|n| self.world.goods[g].name.eq_ignore_ascii_case(n));
        progress
            .shipped
            .iter()
            // to any city: a station in one
            .filter(|e| of(e.0) && (from.is_none() || e.1 == *from) && (to.is_none() && e.2.is_some() || to.is_some() && e.2 == *to))
            .map(|e| e.3)
            .sum()
    }

    /// Is condition `c` met for the human right now?
    pub fn goal_met(&self, c: &Goal) -> bool {
        self.goal_met_for(0, &self.goals, c)
    }

    fn goal_met_for(&self, seat: usize, progress: &Progress, c: &Goal) -> bool {
        let mine = |s: usize| self.net.stations[s].owner == seat;
        let has_station = |c: usize| (0..self.net.stations.len()).any(|s| mine(s) && self.station_city(s) == Some(c));
        match c {
            // a station of ours in every city; track is not checked
            Goal::ConnectCities(all) => !all.is_empty() && all.iter().all(|&c| has_station(c)),
            // our first station in the city is exactly that depot type
            Goal::BuildDepot(items) => items.iter().all(|(size, city)| {
                let first = |c: usize| (0..self.net.stations.len()).find(|&s| mine(s) && self.station_city(s) == Some(c));
                match *city {
                    Some(c) => first(c).is_some_and(|s| self.net.stations[s].size == *size),
                    None => (0..self.world.cities.len()).filter_map(first).any(|s| self.net.stations[s].size == *size),
                }
            }),
            Goal::ShipGoods(items) => items.iter().all(|item| self.shipped_for(progress, item) >= item.1 - 1e-3),
            Goal::GrowCity(items) => {
                // counted on from one "any city" to the next
                let mut n = 0;
                items.iter().all(|&(target, city, initial, qty)| match city {
                    Some(c) => has_station(c) && self.producers[c].level >= target,
                    None => {
                        let grown =
                            |&c: &usize| has_station(c) && self.world.cities[c].first_level == initial && self.producers[c].level >= target;
                        n += (0..self.world.cities.len()).filter(grown).take((qty as usize).saturating_sub(n).max(1)).count();
                        n >= qty as usize
                    }
                })
            }
            Goal::NetWorth(x) => self.players[seat].worth >= *x,
            // (the shares of companies taken over count)
            Goal::OwnStock(target, pct) => {
                let has = |c: usize| self.companies[c].held[seat] * 10 >= *pct;
                let mut rivals = (0..self.companies.len()).filter(|&i| i != seat);
                match target {
                    0 => has(seat),
                    1 => rivals.any(has),
                    _ => self.companies.len() > 1 && rivals.all(has),
                }
            }
            // as many owned for all the items together as there are items
            Goal::OwnIndustry(items) => {
                let n = self.world.cities.len();
                let owned = |(name, city): &(String, Option<usize>)| {
                    let mine = |&i: &usize| {
                        let ind = &self.world.industries[i];
                        self.producers[n + i].holder == Some(seat)
                            && self.world.industry_types[ind.ty].name.eq_ignore_ascii_case(name)
                            && (city.is_none() || ind.city == *city)
                    };
                    (0..self.world.industries.len()).filter(mine).count()
                };
                items.iter().map(owned).sum::<usize>() == items.len()
            }
            Goal::SpeedRecord { .. } | Goal::Other(_) => false,
        }
    }

    /// How far the human is with a goal: the lines under its text in the Victory report
    /// (depots, cities, carloads, industries,
    /// the original shares, speed). `end`: won or lost for good, which says only that.
    pub fn goal_lines(&self, g: &Goal, end: Option<bool>) -> Vec<String> {
        if let Some(won) = end {
            return vec![goal_end(g, won)];
        }
        let name = |c: usize| self.world.cities[c].name.as_str();
        let first = |c: usize| (0..self.net.stations.len()).find(|&s| self.net.stations[s].owner == 0 && self.station_city(s) == Some(c));
        match g {
            Goal::ConnectCities(all) => {
                all.iter().map(|&c| format!("- {} {}connected", name(c), if first(c).is_some() { "" } else { "not yet " })).collect()
            }
            Goal::BuildDepot(items) => items
                .iter()
                .filter_map(|(size, city)| {
                    let (there, city) = (first((*city)?), name((*city)?));
                    let depot = &self.world.depots.sized(*size)?.name;
                    let there = there.is_some_and(|s| self.net.stations[s].size == *size);
                    Some(if there { format!("- {depot} constructed in {city}") } else { format!("- {city} needs a {depot}") })
                })
                .collect(),
            Goal::ShipGoods(items) => items
                .iter()
                .map(|item| {
                    let (good, loads, from, to) = item;
                    let n = self.shipped_for(&self.goals, item).min(*loads);
                    let done = n >= *loads - 1e-3;
                    let good = good.as_deref().unwrap_or("any good");
                    let what = if to.is_none() && from.is_some() { "Picked up" } else { "Delivered" };
                    let whole = crate::players::grouped(*loads as i64);
                    let count = if done { whole } else { format!("{} / {whole}", crate::players::grouped((n + 1e-3) as i64)) };
                    let place = [("from", *from), ("to", *to)]
                        .iter()
                        .filter_map(|(w, c)| Some(format!(" {w} {}", name((*c)?))))
                        .collect::<String>();
                    format!("- {what} {count} carloads of {good}{place}{}", if done { " (completed)" } else { "" })
                })
                .collect(),
            Goal::GrowCity(_) => vec!["Incomplete".into()],
            Goal::NetWorth(_) => vec![format!("Current net worth: {}", crate::players::money(self.net_worth(0)))],
            // the last best speed of one's trains, not the fastest
            Goal::SpeedRecord { .. } => vec![format!("Current fastest avg. speed {}", self.goals.speed_reached as i64)],
            Goal::OwnStock(0, _) => vec![format!("You own {}% of your own stock", self.companies[0].held[0] * 10)],
            // the first of those one owns the most of
            Goal::OwnStock(1, _) => {
                let most =
                    (1..self.companies.len()).rev().max_by_key(|&c| self.companies[c].held[0]).filter(|&c| self.companies[c].held[0] > 0);
                vec![match most {
                    Some(c) => format!("You own {}% of the stock of {}", self.companies[c].held[0] * 10, self.players[c].name),
                    None => "You do not own any of your competitor's stock.".into(),
                }]
            }
            Goal::OwnStock(_, 100) => {
                let rivals = 1..self.companies.len();
                let out = rivals.clone().filter(|&c| self.companies[c].held[0] == crate::stocks::SHARES).count();
                vec![format!("You have bought out {out} out of {} competitors.", rivals.len())]
            }
            Goal::OwnStock(..) => vec!["Incomplete".into()],
            Goal::OwnIndustry(items) => items
                .iter()
                .filter(|item| !self.goal_met(&Goal::OwnIndustry(vec![(*item).clone()])))
                .map(|(what, city)| match *city {
                    Some(c) => format!("- {} needs {what}", name(c)),
                    None => format!("- need to own {what} in any city."),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Eras that begin in the End Year or later are no part of the game. The game
    /// keeps the marks of the others; a save made before has marks for the dropped ones too.
    pub fn drop_late_eras(&mut self) {
        let end = self.goals.end_year;
        let keep: Vec<bool> = self.world.eras.iter().map(|e| end == 0 || e.begin.1 < end).collect();
        let p = &mut self.goals;
        if p.met.len() == keep.len() {
            p.era = keep.iter().take(p.era).filter(|k| **k).count();
            for v in [0, 1] {
                let mut kept = keep.iter();
                let mut stays = || *kept.next().unwrap_or(&true);
                if v == 0 { p.met.retain(|_| stays()) } else { p.won.retain(|_| stays()) }
            }
        }
        let mut kept = keep.iter();
        self.world.eras.retain(|_| *kept.next().unwrap());
    }

    /// Goals about competitors' stock are not set in a game without rivals (since 1.1). The game
    /// keeps the marks of the other goals; a save made before has marks for the dropped ones too.
    pub fn drop_rival_goals(&mut self) {
        if self.players.len() > 1 {
            return;
        }
        for (k, era) in self.world.eras.iter_mut().enumerate() {
            let keep: Vec<bool> = era.conditions.iter().map(|c| !matches!(c.goal, Goal::OwnStock(target, _) if target > 0)).collect();
            if let Some(met) = self.goals.met.get_mut(k).filter(|m| m.len() == keep.len()) {
                let mut kept = keep.iter();
                met.retain(|_| *kept.next().unwrap());
            }
            let mut kept = keep.iter();
            era.conditions.retain(|_| *kept.next().unwrap());
            if keep.contains(&false)
                && let (Some(won), Some(met)) = (self.goals.won.get_mut(k), self.goals.met.get(k))
            {
                *won = met.iter().all(|&m| m);
            }
        }
    }

    /// Monthly check of the running era: newly met conditions make the news; past the era's last
    /// month it closes, won when every condition was met. The original says nothing then: the
    /// era's texts of victory and failure are read and never shown.
    pub(crate) fn goals_tick(&mut self) {
        for seat in 0..self.net.humans.max(1) {
            if seat > 0 && self.players[seat].out {
                continue;
            }
            let Some(progress) = self.progress_mut(seat) else { continue };
            let mut progress = std::mem::take(progress);
            let eras = &self.world.eras;
            let mut news = Vec::new();
            while progress.met.len() < eras.len() {
                let n = eras[progress.met.len()].conditions.len();
                progress.met.push(vec![false; n]);
            }
            // (a map's file may have got more conditions since the game was saved)
            for (met, era) in progress.met.iter_mut().zip(eras) {
                met.resize(era.conditions.len(), false);
            }
            // every era not yet closed at once, whatever its begin date
            for k in progress.era..eras.len() {
                for (j, c) in eras[k].conditions.iter().enumerate() {
                    if !progress.met[k][j] && self.goal_met_for(seat, &progress, &c.goal) {
                        // tried for the last time as the era closes, and then without news
                        progress.met[k][j] = true;
                        if seat == 0 && self.calendar.year < eras[k].end.1 {
                            news.push((k, j));
                        }
                    }
                }
            }
            // an era closes on 1 January of its end year (the end month is not used)
            while eras.get(progress.era).is_some_and(|e| self.calendar.year >= e.end.1) {
                let all = progress.met[progress.era].iter().all(|&m| m);
                progress.won.push(all);
                progress.era += 1;
            }

            *self.progress_mut(seat).unwrap() = progress;
            for (k, j) in news {
                self.condition_met(k, j);
            }
        }
    }

    /// Start Year chosen on the new game screen: the calendar starts at 1 January of that year.
    /// The eras over by then are judged at once, on what the railroad has at its start.
    pub fn set_start(&mut self, month: u32, year: u32) {
        let _ = month;
        self.calendar = crate::economy::Calendar::starting(year, self.calendar.turns);
        let year = self.calendar.year;
        self.year_seen = year;
        self.players[0].worth = self.net_worth(0);
        let era = self.world.eras.iter().position(|e| e.end.1 > year).unwrap_or(self.world.eras.len());
        self.goals.era = era;
        self.goals.won.clear();
        for k in 0..era {
            let met: Vec<bool> = self.world.eras[k].conditions.iter().map(|c| self.goal_met(&c.goal)).collect();
            self.goals.won.push(met.iter().all(|&m| m));
            self.goals.met[k] = met;
        }
    }

    /// Is it End Year or later?
    fn past_end(&self) -> bool {
        self.goals.end_year > 0 && self.calendar.year >= self.goals.end_year
    }

    /// 1 January: the game ends at End Year, once.
    pub(crate) fn new_year_end_check(&mut self) {
        if self.past_end() && self.goals.years_left.is_none() && !self.level().train_table {
            self.goals.over = true;
        }
    }

    /// "Continue playing": from End Year on for as long as the player likes.
    pub fn continue_playing(&mut self) {
        if self.players[0].out {
            return;
        }
        if self.past_end() {
            self.goals.years_left = Some(0);
        }
        self.goals.over = false;
    }

    /// "Retire".
    pub fn retire(&mut self) {
        self.goals.over = true;
    }

    /// A condition is met: it stays met, with its success newspaper if nothing of that is left out.
    fn condition_met(&mut self, k: usize, j: usize) {
        self.goals.met[k][j] = true;
        let c = &self.world.eras[k].conditions[j];
        let (title, text, pic) = c.paper.clone();
        if [&title, &c.headline, &text, &pic].iter().any(|s| s.is_empty()) {
            return;
        }
        let page = Page { head: c.headline.clone(), sub: text, image: Some(pic), title, kind: Paper::Objective };
        self.cues.push("AS2D_NEWSPAPER_SCENARIO_GOAL_COMPLETED");
        self.post_page(page);
    }

    /// What a train is called: the name it was given, else its route's, the places of the first and the last stop.
    pub fn train_name(&self, i: usize) -> String {
        let t = &self.trains[i];
        if let Some(n) = &t.title {
            return n.clone();
        }
        let place = |s: Option<&usize>| match s.map(|&s| self.net.stations[s].serves) {
            Some(Serves::City(c)) => self.world.cities[c].name.clone(),
            Some(Serves::Industry(k)) => self.producers[self.world.cities.len() + k].name.clone(),
            None => String::new(),
        };
        if t.stops.len() < 2 { "Empty Route".into() } else { format!("{}-{}", place(t.stops.first()), place(t.stops.last())) }
    }

    /// Name of a record train: its first stop's city (for an annex the last stop's
    /// city or industry) and one of six words.
    fn record_name(&mut self, i: usize) -> String {
        let word = ["Flyer", "Zephyr", "Comet", "Express", "Special", "Rocket"][self.rand_int(5) as usize];
        let stops = &self.trains[i].stops;
        let place = |s: usize| match self.net.stations[s].serves {
            Serves::City(c) => (true, self.world.cities[c].name.clone()),
            Serves::Industry(k) => (false, self.producers[self.world.cities.len() + k].name.clone()),
        };
        let (first, last) = (place(stops[0]), place(stops[stops.len() - 1]));
        format!("{} {word}", if first.0 { first.1 } else { last.1 })
    }

    /// A train has arrived: a leg average above its best
    /// with cars and load > 40 (50 before 1.1) is a new personal best; it can beat the world record by 5 mph
    ///  and meet SpeedRecord goals (ours only).
    pub(crate) fn speed_check(&mut self, i: usize) {
        if std::mem::take(&mut self.trains[i].diverted) {
            return;
        }
        let t = &self.trains[i];
        let avg = t.leg_average();
        if avg <= t.best || t.cars.is_empty() || t.load <= 40.0 {
            return;
        }
        self.trains[i].best = avg;
        let t = &self.trains[i];
        let owner = t.owner;
        let here = self.station_city(t.stations[1]);
        if owner == 0 {
            self.goals.speed_reached = avg;
        }
        if let Some(progress) = &mut self.players[owner].progress {
            progress.speed_reached = avg;
        }
        let record = self.goals.speed_record;
        if record == 0.0 {
            self.goals.speed_record = avg;
        } else if avg.trunc() >= (record + 5.0).trunc() {
            self.goals.speed_record = avg;
            // (the first stop of its route, wherever it went so fast)
            let near = self.station_label(self.trains[i].stops[0]).to_uppercase();
            let sub = format!("{} sets new speed record with the {}", self.players[owner].name, t.engine.model_name());
            let (unit, shown) = if self.metric { ("KM/H", (avg.trunc() * 1.609_344 + 0.5) as i64) } else { ("MPH", avg as i64) };
            let p = self.trains[i].pose(&self.net, self.trains[i].dist).0;
            self.news_at.push((self.news.len(), [p[0], p[1]]));
            self.cues.push("AS2D_NEWSPAPER_SPEED_RECORD");
            self.post_page(Page {
                head: format!("NEW SPEED RECORD!\n{shown} {unit} NEAR {near}"),
                sub,
                image: Some("event_speedrecord.dds".into()),
                title: "Railroader's Gazette".into(),
                kind: Paper::Record,
            });
            self.players[owner].prestige += 2;
            let co = &mut self.companies[owner];
            co.momentum += 0.02 * co.price;
            if self.trains[i].title.is_none() {
                self.trains[i].title = Some(self.record_name(i));
            }
        }
        let Some(progress) = self.progress(owner) else { return };
        if self.unlimited || self.level().train_table {
            return;
        }
        // the leg: previous stop to this one
        let t = &self.trains[i];
        let leg = [self.station_city(t.stations[0]), here];
        let carried = |g: usize| t.cars.iter().filter(|c| c.good == g).map(|c| c.amount).sum::<f32>();
        let mut hits = Vec::new();
        for (k, era) in self.world.eras.iter().enumerate().skip(progress.era) {
            let Some(met_era) = progress.met.get(k) else { continue };
            for (j, c) in era.conditions.iter().enumerate() {
                let Goal::SpeedRecord { engine, stops, good, speed } = &c.goal else { continue };
                if met_era.get(j).copied().unwrap_or(false)
                    || engine.as_ref().is_some_and(|e| !e.eq_ignore_ascii_case(&t.engine.name))
                    || avg <= *speed
                {
                    continue;
                }
                if let Some(g) = good
                    && self.world.goods.iter().position(|x| x.name.eq_ignore_ascii_case(g)).is_none_or(|g| carried(g) < 1.0)
                {
                    continue;
                }
                // with one city named, a run between two places in no city counts too
                let ok = match *stops {
                    [None, None] => true,
                    [Some(_), Some(_)] => leg.iter().all(|x| stops.contains(x)),
                    [a, b] => leg.contains(&a.or(b)) || leg == [None, None],
                };
                if ok {
                    hits.push((k, j));
                }
            }
        }
        for (k, j) in hits {
            if owner == 0 {
                self.condition_met(k, j);
            } else if let Some(progress) = self.progress_mut(owner) {
                progress.met[k][j] = true;
            }
        }
    }

    /// Objectives score: +2 per condition met or currently true,
    /// +2 per era completed, +5 when every one was, those before the Start Year too.
    pub fn objectives_score(&self) -> i64 {
        let mut conds = 0i64;
        let mut eras_won = 0i64;
        for (k, era) in self.world.eras.iter().enumerate() {
            let mut era_all = true;
            for (j, c) in era.conditions.iter().enumerate() {
                let met = self.goals.met.get(k).and_then(|v| v.get(j)).copied().unwrap_or(false)
                    || (k >= self.goals.era && self.goal_met(&c.goal));
                if met {
                    conds += 1;
                } else {
                    era_all = false;
                }
            }
            if era_all {
                eras_won += 1;
            }
        }
        let all = eras_won as usize == self.world.eras.len();
        conds * 2 + eras_won * 2 + if all { 5 } else { 0 }
    }

    /// Net worth score: 3.5 per million over the first, times
    /// t = 1 − (year − start)/(2033 − start) clamped to [0.33, 1].
    pub fn net_worth_score(&self) -> i64 {
        let start = self.calendar.start as f32;
        let t = (1.0 - (self.calendar.year as f32 - start) / (2033.0 - start)).clamp(0.33, 1.0);
        let worth = (self.players[0].worth - 1_000_000) as f32 * 1e-6 * 3.5;
        (t * worth.max(0.0)) as i64
    }

    /// Retirement score and rank (RRT_Quayle.xml).
    pub fn retirement(&self) -> (i64, String) {
        let score = self.net_worth_score() + self.objectives_score() + self.players[0].prestige;
        (score, self.world.ranks.get(self.rank_of(score)).map_or(String::new(), |r| r.0.clone()))
    }

    /// The first rank of the list that such a score reaches, else its last one.
    fn rank_of(&self, score: i64) -> usize {
        let ranks = &self.world.ranks;
        ranks.iter().position(|r| score >= r.1).unwrap_or(ranks.len().saturating_sub(1))
    }

    /// Music of the retirement screen: good for the best quarter of the ranks,
    /// bad for the last one.
    pub fn retirement_music(&self) -> &'static str {
        let at = self.rank_of(self.retirement().0);
        let part = |k: f64| (self.world.ranks.len() as f64 * k) as usize;
        if at < part(0.25) {
            "AS2D_RETIRE_GOOD"
        } else if at < part(0.75) {
            "AS2D_RETIRE_MEDIOCRE"
        } else {
            "AS2D_RETIRE_BAD"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn us_east_eras_parse_and_goals_are_checked() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        let cities: Vec<String> = g.world.cities.iter().map(|c| c.name.clone()).collect();
        let city = |n: &str| cities.iter().position(|c| c == n).unwrap();
        let eras = &g.world.eras;
        assert_eq!(eras.len(), 3);
        assert_eq!(eras[0].end, (12, 1880));
        assert_eq!(eras[0].conditions[0].goal, Goal::ConnectCities(["Washington", "Philadelphia", "New York"].map(city).into()));
        assert_eq!(
            eras[0].conditions[2].goal,
            Goal::ShipGoods(vec![(Some("Passengers".into()), 50.0, Some(city("New York")), Some(city("Washington")))])
        );
        assert_eq!(eras[1].conditions[0].goal, Goal::NetWorth(20_000_000));
        assert_eq!(eras[2].conditions[0].goal, Goal::OwnIndustry(vec![("Steel Mill".into(), Some(city("New York")))]));
        assert!(g.world.ranks.iter().any(|r| r.0 == "Hobo" && r.1 == 0));

        // without rivals nobody asks for their shares, in a game just loaded either
        let stock = |g: &Game| g.world.eras.iter().flat_map(|e| &e.conditions).filter(|c| matches!(c.goal, Goal::OwnStock(..))).count();
        assert_eq!(stock(&g), 1);
        let whole: Vec<usize> = g.goals.met.iter().map(Vec::len).collect();
        let before = g.world.clone();
        g.drop_rival_goals();
        let marks = |g: &Game| g.goals.met.iter().map(Vec::len).collect::<Vec<_>>();
        assert_eq!((stock(&g), marks(&g).iter().sum::<usize>()), (0, whole.iter().sum::<usize>() - 1));
        g.world.eras = before.eras;
        g.drop_rival_goals();
        assert_eq!(marks(&g), g.world.eras.iter().map(|e| e.conditions.len()).collect::<Vec<_>>());

        g.demo("Wilmington", "Dover").unwrap();
        assert!(g.goal_met(&Goal::ConnectCities(["Wilmington", "Dover"].map(city).into())));
        assert!(!g.goal_met(&Goal::ConnectCities(["Wilmington", "Baltimore"].map(city).into())));
        assert!(!g.goal_met(&Goal::BuildDepot(vec![(2, Some(city("Dover")))])));
        g.upgrade_station(1).unwrap();
        assert!(g.goal_met(&Goal::BuildDepot(vec![(2, Some(city("Dover")))])));
        // a passenger train shipping Wilmington -> Dover
        let cars = g.default_consist(0, 1);
        g.buy_train(0, 1, &cars).unwrap();
        let ship = Goal::ShipGoods(vec![(Some("passengers".into()), 1.0, Some(city("Wilmington")), Some(city("Dover")))]);
        for _ in 0..3000 {
            g.step();
            if g.goal_met(&ship) {
                break;
            }
        }
        assert!(g.goal_met(&ship), "shipped {:?}", g.goals.shipped);
        // monthly checks mark met conditions of era 1 (none of the real ones yet)
        assert_eq!(g.goals.era, 0);
        assert_eq!(g.objectives_score(), 0);
        let (score, rank) = g.retirement();
        eprintln!("score {score} rank {rank}");
        assert!(!rank.is_empty());
        // 20 ranks: the first of them reached, the last for less than nothing
        for (score, rank, music) in
            [(75, 5, "MEDIOCRE"), (80, 4, "GOOD"), (24, 16, "BAD"), (29, 15, "BAD"), (34, 14, "MEDIOCRE"), (-1, 19, "BAD")]
        {
            g.players[0].prestige = score - g.net_worth_score();
            assert_eq!(g.retirement(), (score, g.world.ranks[rank].0.clone()));
            assert_eq!(g.retirement_music(), format!("AS2D_RETIRE_{music}"));
        }
    }

    /// As players' maps write them: goods and kinds in another letter case, any city in more than one
    /// way, a city that is not there.
    #[test]
    #[ignore = "needs the original game"]
    fn words_of_goals_in_any_letter_case() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let dover = world.cities.iter().position(|c| c.name == "Dover");
        let item = |good, to| {
            format!(
                "<GoodsListItem><szGood>{good}</szGood><iCarloads>3</iCarloads><szCityFrom>Any_City</szCityFrom><szCityTo>{to}</szCityTo></GoodsListItem>"
            )
        };
        let text = format!(
            "<A><Eras><Era><VictoryConditions><Condition><szType>Shipgoods</szType><GoodsList>{}{}{}</GoodsList></Condition></VictoryConditions></Era></Eras></A>",
            item("COAL", "tag_us_northeast_name_dover"),
            item("ANY_GOOD", "TAG_CITY_NAME_ANY_CITY"),
            item("Coal", "TAG_US_NORTHEAST_NAME_DOWER"),
        );
        let eras =
            parse_eras(&smr_data::parse_xml("goals", text.as_bytes(), smr_data::DecodePolicy::StrictUtf8).unwrap().tree, &world.cities);
        let want = vec![(Some("COAL".into()), 3.0, None, dover), (None, 3.0, None, None), (Some("Coal".into()), 3.0, None, None)];
        assert_eq!(eras[0].conditions[0].goal, Goal::ShipGoods(want.clone()));
        let mut g = Game::new(world);
        let good = |g: &Game, n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        let (coal, mail) = (good(&g, "Coal"), good(&g, "Mail"));
        g.goals.shipped = vec![(coal, None, dover, 2.0), (coal, Some(1), dover, 1.0), (mail, Some(1), dover, 1.0), (coal, None, None, 9.0)];
        assert_eq!(want.iter().map(|i| g.shipped_for(&g.goals, i)).collect::<Vec<_>>(), [3.0, 4.0, 3.0]);
        assert_eq!(
            g.goal_lines(&eras[0].conditions[0].goal, None)[..2],
            ["- Delivered 3 carloads of COAL to Dover (completed)", "- Delivered 3 carloads of any good (completed)"]
        );
    }
}

#[cfg(test)]
mod grow_tests {
    use crate::game::Game;
    use crate::goals::Goal;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn midwest_grow_city_goal_follows_the_city_level() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_scenario(&install, "US_Midwest").unwrap());
        let goal = g
            .world
            .eras
            .iter()
            .flat_map(|e| &e.conditions)
            .find(|c| matches!(c.goal, Goal::GrowCity(_)))
            .map(|c| c.goal.clone())
            .expect("Midwest has a GrowCity goal");
        let Goal::GrowCity(items) = &goal else { unreachable!() };
        let c = g.world.cities.iter().position(|c| c.name == "Indianapolis").unwrap();
        assert_eq!((items[0].0, items[0].1), (3, Some(c)));
        g.producers[c].level = 3;
        assert!(!g.goal_met(&goal), "needs a station of ours there");
        let p = g.world.cities[c].pos;
        let near = (0..g.world.cities.len())
            .filter(|&k| k != c)
            .min_by_key(|&k| {
                let q = g.world.cities[k].pos;
                ((q[0] - p[0]).hypot(q[1] - p[1])) as i64
            })
            .unwrap();
        let other = g.world.cities[near].name.clone();
        g.demo("Indianapolis", &other).unwrap();
        assert!(g.goal_met(&goal));
        // ANY_CITY: two villages grown to metropolises
        let any = Goal::GrowCity(vec![(3, None, 0, 1)]);
        let village = g.world.cities[c].level == 0;
        assert_eq!(g.goal_met(&any), village);
        // a village that grows counts as one all the same
        let v_ix = (0..g.world.cities.len()).find(|&k| g.world.cities[k].first_level == 0).unwrap();
        let vp = g.world.cities[v_ix].pos;
        let other_ix = (0..g.world.cities.len()).find(|&k| k != v_ix).unwrap();
        let v_name = g.world.cities[v_ix].name.clone();
        let o_name = g.world.cities[other_ix].name.clone();
        g.players[0].cash = 10_000_000;
        let _ = g.build_station(vp, 0.0).or_else(|_| g.demo(&v_name, &o_name).map(|_| 0));
        g.set_city_level(v_ix, 3);
        assert!(g.goal_met(&any));
        assert!(g.goal_met(&Goal::GrowCity(vec![(3, None, 0, 1), (3, None, 9, 1)])), "the count goes on");
    }
}

#[cfg(test)]
mod speed_tests {
    use crate::game::Game;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn loaded_trains_set_personal_bests_and_the_world_record() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let cars = g.default_consist(0, 1);
        g.buy_train(0, 1, &cars).unwrap();
        while g.trains[0].arrivals == 0 {
            g.step();
        }
        // it is timed as its work at the stop begins, a tick after it has come in: the share price
        // of the tick between does not know of the record yet
        let load = g.trains[0].load;
        assert!(g.trains[0].best == 0.0 && load > 40.0);
        g.step();
        assert!(g.trains[0].best > 0.0);
        for _ in 0..4000 {
            g.step();
        }
        let t = &g.trains[0];
        eprintln!("best {:.1} record {:.1} load {:.0} arrivals {}", t.best, g.goals.speed_record, t.load, t.arrivals);
        assert!(t.best > 5.0 && t.best <= t.engine.max_speed * 10.0 + 50.0);
        // the first best becomes the record silently; after that only +5 mph replaces it
        let record = g.goals.speed_record;
        assert!(record > 5.0 && t.best >= record && t.best.trunc() < (record + 5.0).trunc(), "best {} record {record}", t.best);
        let goal = super::Goal::SpeedRecord { engine: None, stops: [None, None], good: None, speed: 60.0 };
        assert_eq!(g.goal_lines(&goal, None), [format!("Current fastest avg. speed {}", t.best as i64)]);
        assert_eq!(g.goal_lines(&goal, Some(true)), ["Success! You attained a speed record"]);
        // a car of mail is too light for a best, anything more is not (50 before 1.1)
        let t = &mut g.trains[0];
        (t.cars, t.best, t.leg_sum, t.leg_steps) = (vec![crate::economy::Car::empty(0)], 0.0, 1000.0, 10);
        for load in [40.0, 41.0] {
            g.trains[0].load = load;
            g.speed_check(0);
            assert_eq!(g.trains[0].best > 0.0, load > 40.0);
        }
    }
}

#[cfg(test)]
mod end_tests {
    use super::Goal;
    use crate::game::Game;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn the_game_ends_at_end_year_once_and_goes_on_for_good() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        assert_eq!(g.goals.end_year, 1970, "the last era's end");
        g.goals.end_year = 1831;
        while g.calendar.year < 1831 {
            assert!(!g.goals.over);
            g.step();
        }
        assert!(g.goals.over);
        g.continue_playing();
        let quiet_until = |g: &mut Game, year| {
            while g.calendar.year < year {
                g.step();
                assert!(!g.goals.over, "over again in {}", g.calendar.year);
            }
        };
        quiet_until(&mut g, 1833);
        // a hundred years on, and in games saved before with some of their years left, or none
        g.goals.end_year = 1733;
        quiet_until(&mut g, 1835);
        let path = std::env::current_exe().unwrap().with_file_name(format!("end-{}.json", std::process::id()));
        for (left, year) in [(Some(0), 1837), (Some(1), 1839)] {
            g.goals.years_left = left;
            g.save_game(&path).unwrap();
            g = Game::load_game(World::load_us_east(&install).unwrap(), &path).unwrap();
            quiet_until(&mut g, year);
        }
        std::fs::remove_file(path).unwrap();
        let prices = g.events.prices[0].len();
        quiet_until(&mut g, 1840);
        assert_eq!(g.events.prices[0].len(), prices + 1, "the other news of a New Year still comes");
        g.retire();
        assert!(g.goals.over);
    }

    /// The first leg after a change of route on the way counts for no record.
    #[test]
    #[ignore = "needs the original game"]
    fn a_diverted_leg_sets_no_record() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let cars = g.default_consist(0, 1);
        let ti = g.buy_train(0, 1, &cars).unwrap();
        g.trains[ti].cars = vec![crate::economy::Car::empty(cars[0])];
        let mut best = |load: f32, diverted: bool| {
            let t = &mut g.trains[ti];
            (t.leg_sum, t.leg_steps, t.load, t.diverted, t.best) = (600.0, 10, load, diverted, 0.0);
            g.speed_check(ti);
            g.trains[ti].best
        };
        assert_eq!([best(65.0, true), best(65.0, false)], [0.0, 60.0]);
        // nor does a light train
        assert_eq!([best(40.0, false), best(41.0, false)], [0.0, 60.0]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn eras_after_the_end_year_and_bare_goals_are_left_out() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        let whole = g.world.eras.clone();
        g.goals.end_year = 1880;
        g.drop_late_eras();
        assert_eq!((g.world.eras.len(), g.goals.met.len()), (1, 1));
        g.world.eras = whole; // as a save is read
        g.drop_late_eras();
        assert_eq!((g.world.eras.len(), g.goals.met.len()), (1, 1));

        // as many industries as the goal has items, whichever of them
        let n = g.world.cities.len();
        let of = |t: usize| (0..g.world.industries.len()).filter(|&i| g.world.industries[i].ty == t).collect::<Vec<_>>();
        let many = (0..g.world.industry_types.len()).map(of).max_by_key(Vec::len).unwrap();
        let name = g.world.industry_types[g.world.industries[many[0]].ty].name.clone();
        let two = Goal::OwnIndustry(vec![(name, None), ("Nothing".into(), None)]);
        for (k, met) in [false, true, false].into_iter().enumerate() {
            g.producers[n + many[k]].holder = Some(0);
            assert_eq!(g.goal_met(&two), met, "{} owned", k + 1);
        }

        // no page without its picture
        let news = g.news.len();
        g.world.eras[0].conditions[0].paper.2.clear();
        g.condition_met(0, 0);
        assert_eq!(g.news.len(), news);
        g.condition_met(0, 1);
        assert_eq!(g.news.len(), news + 1);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn objectives_score_counts_completed_current_era_and_speed_check_safe_in_unlimited() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_scenario(&install, "UK").unwrap());
        g.set_unlimited();
        g.demo("London", "Birmingham").unwrap();
        let cars = g.default_consist(0, 1);
        let ti = g.buy_train(0, 1, &cars).unwrap();
        g.trains[ti].leg_sum = 1000.0;
        g.trains[ti].leg_steps = 10;
        g.trains[ti].load = 100.0;
        g.speed_check(ti); // must not panic when unlimited/un-ticked

        let mut g2 = Game::new(World::load_us_east(&install).unwrap());
        g2.players[0].cash = 100_000_000;
        for c in &g2.world.eras[0].conditions {
            let _ = c;
        }
        for j in 0..g2.world.eras[0].conditions.len() {
            g2.goals.met[0][j] = true;
        }
        // retiring before Era 1's end year still awards the +2 era completion bonus
        assert!(g2.objectives_score() >= (g2.world.eras[0].conditions.len() as i64 * 2 + 2));
    }
}
