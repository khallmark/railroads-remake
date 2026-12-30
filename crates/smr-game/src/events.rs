//! Random events with their newspaper and patents: one event and one
//! patent auction every 5–15 years, each on its own timer.

use crate::draws::Draws;
use crate::game::{AUCTION_TICKS, Auction, Game};
use crate::world::{Good, read_xml};
use std::path::Path;

/// Opening bid of a patent auction (of every patent instance).
pub const PATENT_PRICE: i64 = 50_000;
/// Exclusive years in ticks (`0x780`; `iPatentDuration` is never read).
const PATENT_MONTHS: u32 = 120;
/// What a paper is about; its number is the place of its alert option.
#[derive(Clone, Copy, Default, Debug, serde::Serialize, serde::Deserialize)]
pub enum Paper {
    #[default]
    News = 1,
    Record = 2,
    Objective = 3,
    /// A buyout: shown whatever the options say.
    Buyout = 4,
}

/// A newspaper: a whole page over the stopped game.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Page {
    pub head: String,
    pub sub: String,
    /// `szImage` and the like.
    pub image: Option<String>,
    pub title: String,
    pub kind: Paper,
}

/// What a click on a message opens.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Link {
    Page(Page),
    /// A mission with a place: its page opens by itself, a click goes to the place (version 1.1).
    Mission(Page),
    /// By its name.
    Engine(String),
    Shares,
    /// By its `id`: the trains move up the list as others go.
    Train(usize),
    /// A city or an industry that has grown, by its number among the producers.
    Place(usize),
    /// An industry won in an auction: yours opens its report, a rival's is chosen.
    Won(usize),
    /// A patent won in an auction.
    Patent(usize),
}

/// The scenario paper.
pub const SHAWAN: &str = "The Shawan St. Journal";

/// Patent effect types (`szType`), in the original's id order.
pub const PATENT_KINDS: [&str; 9] = [
    "GoodDeliveryBonus",
    "LocoSpeedInTurns",
    "LocoSpeedUpHill",
    "LocoPower",
    "TrackCost",
    "TunnelCost",
    "BridgeCost",
    "Maintenance",
    "IndustryGrowthRate",
];
pub const GOOD_DELIVERY: u8 = 0;
pub const SPEED_IN_TURNS: u8 = 1;
pub const SPEED_UP_HILL: u8 = 2;
pub const LOCO_POWER: u8 = 3;
pub const TRACK_COST: u8 = 4;
pub const TUNNEL_COST: u8 = 5;
pub const BRIDGE_COST: u8 = 6;
pub const MAINTENANCE: u8 = 7;

#[derive(Clone, Debug)]
pub enum Effect {
    /// A good's price multiplier moves to a target for a while, then back to 1.
    Good { good: usize, min: f32, max: f32, ticks: (u32, u32), accel: f32, decel: f32 },
    /// Every company's stock momentum += m·price.
    Stock { min: f32, max: f32 },
}

#[derive(Clone, Debug)]
pub struct EventDef {
    pub title: String,
    pub headline: String,
    pub subhead: String,
    /// `szImage`: picture shown in the newspaper.
    pub image: Option<String>,
    pub effects: Vec<Effect>,
    /// (month, year)
    pub earliest: (u32, u32),
    pub latest: (u32, u32),
}

#[derive(Clone, Debug)]
pub struct PatentDef {
    pub name: String,
    /// `szImage`: its picture in the auction window.
    pub image: Option<String>,
    pub brief: String,
    /// `szDescription` and `szLargeImage`: the Patents report.
    pub about: String,
    pub large: Option<String>,
    pub kind: u8,
    /// Goods of a GoodDeliveryBonus.
    pub goods: Vec<usize>,
    /// Per-effect `(good, modifier)` pairs.
    pub good_mods: Vec<(usize, f32)>,
    /// The last effect's fModifier, carried over from the previous patent when absent
    /// (the parser never resets it: Parsons gets Baldwin's 0.75).
    pub modifier: f32,
}

/// A patent a player holds: `left` ticks of exclusivity, −1 = for good.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Held {
    pub patent: usize,
    pub owner: usize,
    pub left: i32,
}

/// Reward of a mayor's offer.
pub const MAYOR_REWARD: i64 = 100_000;

/// A mayor's offer: cash for the first railroad to bring
/// enough of a good to a city industry no station serves yet.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Mayor {
    /// The industry, as an index into `producers`.
    pub target: usize,
    pub good: usize,
    pub carloads: u32,
    /// Carloads (including partial loads) each player has brought.
    pub brought: Vec<f32>,
}

/// Event manager state and the newspaper.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Events {
    /// Ticks to the next event / patent; 0 = not drawn yet.
    pub event_in: u32,
    pub patent_in: u32,
    /// Patents already offered (mask): never offered again.
    pub used: Vec<bool>,
    pub held: Vec<Held>,
    /// The mayor's offer now open (one at a time), and the ticks to the next.
    #[serde(default)]
    pub mayor: Option<Mayor>,
    #[serde(default)]
    pub mayor_in: Option<i32>,
    /// Price of a full car of each good at every New Year, the Goods report's chart.
    #[serde(default)]
    pub prices: Vec<Vec<i32>>,
}

/// `atof`: the leading number of "0.1f".
fn atof(s: &str) -> Option<f32> {
    let end = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(s.len());
    s[..end].parse().ok()
}

fn date(s: &str) -> Option<(u32, u32)> {
    let (m, y) = s.trim().split_once('/')?;
    Some((m.parse().ok()?, y.parse().ok()?))
}

/// RRT_Events.xml, kept to the titles the scenario file lists (if any).
pub fn load_events(install: &Path, scenario: Option<&Path>, goods: &[Good]) -> Vec<EventDef> {
    let Ok(all) = crate::lists::tree(install, "RRT_Events.xml") else { return Vec::new() };
    let keep: Vec<String> = scenario
        .and_then(|p| read_xml(p).ok())
        .map(|x| x.tree.named("Event").filter_map(|e| e.value("szTitle").map(str::to_string)).collect())
        .unwrap_or_default();
    all.named("Event")
        .filter_map(|e| {
            let title = e.value("szTitle")?.to_string();
            if !keep.is_empty() && !keep.contains(&title) {
                return None;
            }
            let mut fx = Vec::new();
            if let Some(list) = e.child("Effects") {
                for x in list.named("EventEffect") {
                    let f = |k: &str| x.value(k).and_then(atof);
                    match x.value("szType") {
                        Some("Good") => {
                            let Some(good) = x.value("szGood").and_then(|g| goods.iter().position(|q| q.name == g)) else { continue };
                            let d = |k: &str| (f(k).unwrap_or(0.0) * 4.0) as u32;
                            fx.push(Effect::Good {
                                good,
                                min: f("fModifierMin")?,
                                max: f("fModifierMax")?,
                                ticks: (d("fDurationMin"), d("fDurationMax")),
                                accel: f("fAccel").unwrap_or(0.1),
                                decel: f("fDecel").unwrap_or(0.1),
                            });
                        }
                        Some("Stock") => fx.push(Effect::Stock { min: f("fModifierMin")?, max: f("fModifierMax")? }),
                        _ => {}
                    }
                }
            }
            Some(EventDef {
                title,
                headline: e.value("szHeadline").unwrap_or("").to_string(),
                image: e.value("szImage").filter(|s| !s.is_empty()).map(str::to_string),
                subhead: e.value("szSubHead").unwrap_or("").to_string(),
                effects: fx,
                earliest: e.value("szEarliestDate").and_then(date).unwrap_or((1, 1800)),
                latest: e.value("szLatestDate").and_then(date).unwrap_or((12, 2050)),
            })
        })
        .collect()
}

/// RRT_Patents.xml.
pub fn load_patents(install: &Path, goods: &[Good]) -> Vec<PatentDef> {
    let Ok(x) = read_xml(&crate::files::file(install, "Assets/XML/RRT_Patents.xml")) else { return Vec::new() };
    let mut carry = 0.0f32;
    x.tree
        .named("Patent")
        .filter_map(|p| {
            let kind = PATENT_KINDS.iter().position(|k| Some(*k) == p.value("szType"))? as u8;
            let mut list = Vec::new();
            let mut good_mods = Vec::new();
            if let Some(fx) = p.child("Effects") {
                for e in fx.named("Effect") {
                    if let Some(m) = e.value("fModifier").and_then(atof) {
                        carry = m;
                    }
                    if let Some(g) = e.value("szGood").and_then(|g| goods.iter().position(|q| q.name == g)) {
                        list.push(g);
                        good_mods.push((g, carry));
                    }
                }
            }
            Some(PatentDef {
                name: p.value("szName")?.to_string(),
                image: p.value("szImage").map(|v| v.trim().to_string()),
                brief: p.value("szBriefDescription").unwrap_or("").to_string(),
                about: p.value("szDescription").unwrap_or("").trim().to_string(),
                large: p.value("szLargeImage").map(|v| v.trim().to_string()),
                kind,
                goods: list,
                good_mods,
                modifier: carry,
            })
        })
        .collect()
}

impl Game {
    /// `rand_int(n)`: 0..=n from the game's LCG.
    pub(crate) fn rand_int(&mut self, n: u32) -> u32 {
        (self.rand() as u64 * (n as u64 + 1) / 32768) as u32
    }

    fn next_in(&mut self, often: f32) -> u32 {
        ((960 + self.rand_int(1920)) as f32 / often.max(0.01)).max(1.0) as u32
    }

    /// Product of the modifiers of player `p`'s patents of a type.
    pub fn patent_mod(&self, p: usize, kind: u8) -> f32 {
        self.events
            .held
            .iter()
            .filter(|h| h.owner == p)
            .filter_map(|h| self.world.patents.get(h.patent))
            .filter(|d| d.kind == kind)
            .map(|d| d.modifier)
            .product()
    }

    /// What the GoodDeliveryBonus patents of player `p` do to the
    /// price of `good`.
    pub fn patent_mods_good(&self, p: usize, good: usize) -> impl Iterator<Item = f32> {
        self.events
            .held
            .iter()
            .filter(move |h| h.owner == p)
            .filter_map(|h| self.world.patents.get(h.patent))
            .filter(|d| d.kind == GOOD_DELIVERY)
            .flat_map(move |d| d.good_mods.iter().filter(move |&&(g, _)| g == good).map(|&(_, m)| m))
    }

    /// `events_tick` (every world tick, not in Train Table or Tutorial mode): the
    /// count to the next patent stands still while an event happens.
    pub(crate) fn events_tick(&mut self) {
        let (news, patents) = (self.rules.news, self.rules.patents);
        if self.events.event_in == 0 {
            self.events.event_in = self.drawing(Draws::Events, |g| g.next_in(news));
        }
        if self.events.patent_in == 0 {
            self.events.patent_in = self.drawing(Draws::Patents, |g| g.next_in(patents));
        }
        if news > 0.0 {
            self.events.event_in -= 1;
            if self.events.event_in == 0 {
                self.drawing(Draws::Events, |g| {
                    g.events.event_in = g.next_in(news);
                    g.fire_event();
                });
                return;
            }
        }
        if patents > 0.0 {
            self.events.patent_in -= 1;
            if self.events.patent_in == 0 {
                self.drawing(Draws::Patents, |g| {
                    g.events.patent_in = g.next_in(patents);
                    g.offer_patent();
                });
            }
        }
    }

    fn event_available(&self, event: &EventDef) -> bool {
        event.effects.iter().all(|fx| match *fx {
            Effect::Good { good, .. } => self.world.good_available(good),
            Effect::Stock { .. } => true,
        })
    }

    /// A random event whose dates cover today (`events_tick`, uniform, repeats allowed).
    pub fn fire_event(&mut self) {
        let (m, y) = (self.calendar.month, self.calendar.year);
        let ok: Vec<usize> = (0..self.world.events.len())
            .filter(|&k| {
                let e = &self.world.events[k];
                // the boundary-year month tests are inverted in the original
                self.event_available(e)
                    && e.earliest.1 <= y
                    && y <= e.latest.1
                    && (y != e.earliest.1 || m <= e.earliest.0)
                    && (y != e.latest.1 || m >= e.latest.0)
            })
            .collect();
        if ok.is_empty() {
            return;
        }
        let k = ok[self.rand_int(ok.len() as u32 - 1) as usize];
        self.fire_event_of(k);
    }

    /// Event `k`, whatever its dates.
    pub fn fire_event_of(&mut self, k: usize) {
        let Some(e) = self.world.events.get(k).filter(|e| self.event_available(e)).cloned() else { return };
        for fx in &e.effects {
            match *fx {
                Effect::Good { good, min, max, ticks, accel, decel } => {
                    let target = min + (max - min) * self.rand() as f32 / 32768.0;
                    let span = self.rand_int(ticks.1.saturating_sub(ticks.0));
                    let mk = &mut self.markets[good];
                    mk.event_target = target;
                    mk.event_count = (ticks.0 + span) as i32;
                    (mk.event_accel, mk.event_decel) = (accel, decel);
                }
                Effect::Stock { min, max } => {
                    let m = min + (max - min) * self.rand() as f32 / 32768.0;
                    for c in &mut self.companies {
                        c.momentum += m * c.price;
                    }
                }
            }
        }
        if !e.headline.is_empty() {
            self.cues.push(if is_good_news(&e.effects) { "AS2D_NEWSPAPER_RANDOM_GOOD" } else { "AS2D_NEWSPAPER_RANDOM_BAD" });
            self.post_page(Page { head: e.headline, sub: e.subhead, image: e.image, title: SHAWAN.into(), kind: Paper::News });
        }
    }

    fn mayor_wait(&mut self) -> i32 {
        ((240 + self.rand_int(480)) as f32 / self.rules.mayors.max(0.01)).max(1.0) as i32
    }

    /// One offer at a time, 1.25 to 3.75 years apart.
    pub(crate) fn mayor_tick(&mut self) {
        if self.rules.mayors == 0.0 {
            return;
        }
        let mut left = match self.events.mayor_in {
            Some(n) => n,
            None => self.mayor_wait(),
        };
        left = left.saturating_sub(1);
        if left == 0 {
            left = self.mayor_wait();
            // with no industry left to ask for the original's count goes below zero for good
            if self.events.mayor.is_none() && !self.offer_mayor() {
                left = -1;
            }
        }
        self.events.mayor_in = Some(left);
    }

    /// The first city industry without a station that has every station of every railroad
    /// 5000 - k to 10000 + 2k away, for the least k.
    fn mayor_target(&self) -> Option<usize> {
        let stations: Vec<[f32; 2]> = (0..self.net.stations.len()).map(|s| self.station_xyz(s)).map(|p| [p[0], p[1]]).collect();
        let served: Vec<usize> = (0..self.net.stations.len()).flat_map(|s| self.station_producers(s)).collect();
        (self.world.cities.len()..self.producers.len())
            .filter(|p| self.producers[*p].in_city && !served.contains(p))
            .filter_map(|p| {
                let q = self.producers[p].pos;
                let k = stations
                    .iter()
                    .map(|s| (s[0] - q[0]).hypot(s[1] - q[1]))
                    .map(|d| (5_000.0 - d).max((d - 10_000.0) * 0.5).max(0.0).ceil() as u32)
                    .max()
                    .unwrap_or(0);
                (k < 5_000).then_some((k, p))
            })
            .min()
            .map(|b| b.1)
    }

    /// A new offer, with its newspaper. False when there is no industry to make it for.
    pub fn offer_mayor(&mut self) -> bool {
        let Some(target) = self.mayor_target() else { return false };
        let carloads = self.rand_int(6) + 4;
        let goods: Vec<usize> = self.producers[target].recipes.iter().filter_map(|r| r.input).collect();
        if goods.is_empty() {
            return false;
        }
        let good = goods[self.rand_int(goods.len() as u32 - 1) as usize];
        self.events.mayor = Some(Mayor { target, good, carloads, brought: vec![0.0; self.players.len()] });
        self.ai_look_all();
        let head = format!("Mayor of {} Solicits Railways", self.producer_city(target)).to_uppercase();
        let sub = format!("Cash incentive offered to first line to deliver {carloads} carloads of {}", self.world.goods[good].name);
        self.cues.push("AS2D_NEWSPAPER_MISSION_OFFERED");
        let at = self.producers[target].pos;
        self.news_at.push((self.news.len(), [at[0], at[1]]));
        let k = self.rand_int(7) + 1;
        self.mayor_paper(head, sub, format!("MissionMayor0{k}.dds"));
        if let Some((_, l)) = self.links.last_mut()
            && let Link::Page(p) = l
        {
            *l = Link::Mission(p.clone());
        }
        true
    }

    fn producer_city(&self, p: usize) -> String {
        let c = self.world.industries.get(p.wrapping_sub(self.world.cities.len())).and_then(|i| i.city);
        c.map_or_else(|| self.producers[p].name.clone(), |c| self.world.cities[c].name.clone())
    }

    fn mayor_paper(&mut self, head: String, sub: String, image: String) {
        self.post_page(Page { head, sub, image: Some(image), title: "The Evening Firaxian".into(), kind: Paper::News });
    }

    /// Print a page: a message, and the page to open with it.
    pub(crate) fn post_page(&mut self, page: Page) {
        self.links.push((self.news.len(), Link::Page(page.clone())));
        self.news.push(format!("{}\n{}", page.head.replace('\n', " "), page.sub));
    }

    /// What message `k` opens.
    pub fn news_link(&self, k: usize) -> Option<&Link> {
        self.links.iter().rev().find(|l| l.0 == k).map(|l| &l.1)
    }

    /// A car with `amount` of `good` was unloaded at station `at` by the acting player: the first to bring enough is paid.
    pub(crate) fn mayor_delivery(&mut self, at: usize, good: usize, amount: f32) {
        let Some(m) = &self.events.mayor else { return };
        if m.good != good || !self.station_producers(at).contains(&m.target) {
            return;
        }
        let (p, target, carloads) = (self.actor, m.target, m.carloads);
        let m = self.events.mayor.as_mut().expect("checked");
        m.brought.resize(self.players.len(), 0.0);
        m.brought[p] += amount;
        if m.brought[p] < carloads as f32 {
            return;
        }
        self.events.mayor = None;
        self.events.mayor_in = None;
        self.ai_look_all();
        self.waiting = false;
        if let Some(c) = self.companies.get_mut(p) {
            c.momentum += c.price * 0.03;
        }
        let w = &mut self.players[p];
        w.cash += MAYOR_REWARD;
        w.book(self.calendar.year, "Mayor's incentive", MAYOR_REWARD);
        w.prestige += 2;
        w.ledger.push(("Mayor's incentive".into(), MAYOR_REWARD));
        let head = format!("{} Rewarded!", w.name);
        let sub = format!(
            "{} doles out {} cash for completion of incentive offer.  Company stock on the rise.",
            self.producer_city(target),
            crate::players::money(MAYOR_REWARD)
        );
        self.cues.push("AS2D_NEWSPAPER_MISSION_COMPLETED");
        self.mayor_paper(head, sub, "MissionComplete.dds".into());
    }

    /// PATENTAUCTION: an unused patent goes to auction at $50 000.
    pub fn offer_patent(&mut self) {
        let n = self.world.patents.len();
        self.events.used.resize(n, false);
        if n == 0 {
            return;
        }
        let available =
            |k: usize, game: &Game| !game.events.used[k] && game.world.patents[k].goods.iter().all(|&g| game.world.good_available(g));
        let mut pick = None;
        for _ in 0..100 {
            let k = (self.rand() as usize * n) / 32768;
            if available(k, self) {
                pick = Some(k);
                break;
            }
        }
        let Some(k) = pick.or_else(|| (0..n).find(|&k| available(k, self))) else { return };
        self.events.used[k] = true;
        self.auction_queue.push(Auction {
            // (carried out after the next tick, so it begins in the one after that)
            since: self.ticks + 1,
            industry: 0,
            bid: PATENT_PRICE,
            leader: 0,
            ticks: AUCTION_TICKS,
            patent: Some(k),
            led: false,
        });
    }

    /// A patent auction ended: the winner pays the bid, gets 10 exclusive years, +1
    /// prestige and momentum +0.02·price; no bids and the patent is lost.
    pub(crate) fn award_patent(&mut self, a: &Auction) {
        let Some(k) = a.patent else { return };
        let name = self.world.patents[k].name.clone();
        if !a.led {
            return;
        }
        self.events.held.push(Held { patent: k, owner: a.leader, left: (PATENT_MONTHS * self.calendar.turns) as i32 });
        if let Some(c) = self.companies.get_mut(a.leader) {
            c.momentum += c.price * 0.02;
        }
        let w = &mut self.players[a.leader];
        w.prestige += 1;
        self.links.push((self.news.len(), Link::Patent(k)));
        self.news.push(format!("{} wins {name} auction\nPaid {} for 10 year exclusivity", w.name, crate::players::money(a.bid)));
    }

    /// Exclusivity runs out: every other railroad gets the patent for good. The holder's own
    /// stays at 0, so it still changes hands with its company.
    pub(crate) fn patents_tick(&mut self) {
        let mut done = Vec::new();
        for h in &mut self.events.held {
            if h.left > 0 {
                h.left -= 1;
                if h.left == 0 {
                    done.push((h.patent, h.owner));
                }
            }
        }
        for (k, owner) in done {
            for p in 0..self.players.len() {
                if p != owner && !self.players[p].out {
                    self.events.held.push(Held { patent: k, owner: p, left: -1 });
                }
            }
        }
    }
}

/// When every effect is good.
fn is_good_news(effects: &[Effect]) -> bool {
    effects.iter().all(|fx| match *fx {
        Effect::Good { min, max, .. } => (min + max) * 0.5 >= 1.0,
        Effect::Stock { min, max } => (min + max) * 0.5 >= 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn a_mayor_pays_the_first_railroad_to_deliver() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        assert!(g.offer_mayor());
        let m = g.events.mayor.clone().unwrap();
        assert!((4..=10).contains(&m.carloads) && g.producers[m.target].accepts(m.good) && g.producers[m.target].in_city);
        eprintln!("{:?}", g.links.last());
        let city = g.world.industries[m.target - g.world.cities.len()].city.unwrap();
        let at = g.world.cities[city].pos;
        g.players[0].cash = 10_000_000;
        let s = (0..48)
            .find_map(|k| {
                let a = k as f32 * 0.4;
                g.build_station([at[0] + a.cos() * 600.0, at[1] + a.sin() * 600.0], a).ok()
            })
            .expect("a station in the city");
        let cash = g.players[0].cash;
        for _ in 1..m.carloads {
            g.mayor_delivery(s, m.good, 1.0);
        }
        assert!(g.events.mayor.is_some() && g.players[0].cash == cash);
        g.mayor_delivery(s, m.good, 1.0);
        assert!(g.events.mayor.is_none());
        assert_eq!((g.players[0].cash, g.players[0].prestige), (cash + MAYOR_REWARD, 2));
        // the next one comes by itself, for an industry still without a station
        for _ in 0..725 {
            g.step();
            while g.events.mayor.is_none() && g.events.mayor_in == Some(1) {
                g.step();
            }
        }
        if let Some(n) = &g.events.mayor {
            assert_ne!(n.target, m.target);
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn mayor_accumulates_partial_carloads() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        assert!(g.offer_mayor());
        // rivals look their missions over when it comes and when it is met
        assert!(std::mem::take(&mut g.players[1].ai_state.look));
        let m = g.events.mayor.clone().unwrap();
        let city = g.world.industries[m.target - g.world.cities.len()].city.unwrap();
        let at = g.world.cities[city].pos;
        g.players[0].cash = 10_000_000;
        let s = (0..48)
            .find_map(|k| {
                let a = k as f32 * 0.4;
                g.build_station([at[0] + a.cos() * 600.0, at[1] + a.sin() * 600.0], a).ok()
            })
            .expect("a station in the city");
        let cash = g.players[0].cash;
        for _ in 0..5 {
            g.mayor_delivery(s, m.good, 0.5);
        }
        assert!((g.events.mayor.as_ref().unwrap().brought[0] - 2.5).abs() < 1e-4);
        for _ in 0..(m.carloads * 2) {
            if g.events.mayor.is_none() {
                break;
            }
            g.mayor_delivery(s, m.good, 0.5);
        }
        assert!(g.events.mayor.is_none(), "partial loads must sum up to finish offer");
        assert!(g.players[1].ai_state.look && !g.players[0].ai_state.look);
        assert_eq!(g.players[0].cash, cash + MAYOR_REWARD);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn us_east_events_and_patents_fire_and_apply() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        assert_eq!(world.events.len(), 21);
        let names: Vec<_> = world.patents.iter().map(|p| (p.name.as_str(), p.kind, p.modifier)).collect();
        eprintln!("{names:?}");
        assert_eq!(world.patents.len(), 9);
        let parsons = world.patents.iter().find(|p| p.kind == LOCO_POWER).unwrap();
        let patched = crate::files::patch(&install).is_some() || crate::files::patched_itself(&install);
        assert_eq!(parsons.modifier, if patched { 1.15 } else { 0.75 }, "without the patch carried over from the patent before it");
        let mut g = Game::new(world);
        // a patent auction: opening bid with no leader, the human wins it
        g.offer_patent();
        for _ in 0..2 {
            g.step();
        }
        let k = g.auction.as_ref().and_then(|a| a.patent).expect("patent auction running");
        let cash = g.players[0].cash;
        // the first bid is the asked price itself
        g.raise_bid(10_000).unwrap();
        assert_eq!(g.players[0].cash, cash - PATENT_PRICE);
        while g.auction.is_some() {
            g.step();
        }
        assert!(g.events.held.iter().any(|h| h.patent == k && h.owner == 0 && h.left == 1919));
        let kind = g.world.patents[k].kind;
        assert!(g.patent_mod(0, kind) != 1.0 || kind == GOOD_DELIVERY);
        // events over 40 years: some fire and move a price multiplier or the stock
        let heads: Vec<String> = g.world.events.iter().map(|e| e.headline.clone()).filter(|h| !h.is_empty()).collect();
        let shawan = |n: &String| heads.iter().any(|h| n.starts_with(h.as_str()));
        let mut fired = 0;
        let mut moved = false;
        for _ in 0..(40 * 192) {
            let before = g.news.len();
            g.step();
            fired += g.news[before..].iter().filter(|n| shawan(n)).count();
            moved |= g.markets.iter().any(|m| m.event_mult != 1.0);
        }
        eprintln!("{fired} events in 40 years; {:?}", g.news.iter().filter(|n| shawan(n)).collect::<Vec<_>>());
        assert!((2..=9).contains(&fired));
        assert!(moved);
        // after 10 years everyone else holds it too, for good
        assert!(g.events.held.iter().filter(|h| h.patent == k).all(|h| h.left < 1));
    }
}
