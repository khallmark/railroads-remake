//! Computer rivals: they think one at a time, about every 4 world ticks,
//! and run the same commands as the player (stations, track, trains, upgrades, bids).
//!
//! As in the original: start pause, wait between missions, mission order inputs, track cap
//! 250 000 (+50 000), upgrade score, auction bids.
//! Read from the code, not compared with the running game: whose turn it is, jobs, missions,
//! scores, depot sites, trains and their detours, debt.

use crate::draws::Draws;
use crate::game::Game;
use crate::network::{NodeId, Serves, Target, wrap};
use crate::players::{MAX_PLAYERS, Player};
use crate::train::StopPlan;
use anyhow::{Result, bail, ensure};

/// Track spending limit per connection and its raise.
pub const TRACK_CAP: i64 = 250_000;
pub const TRACK_CAP_RAISE: i64 = 50_000;
/// Route reach: 8 000 with fewer than two trains, else 20 000 (before 1.1
/// 6 000 and 18 000); 12 000 for the stations of a railroad it has bought.
pub const REACH_FIRST: f32 = 8_000.0;
pub const REACH: f32 = 20_000.0;
const REACH_BOUGHT: f32 = 12_000.0;
/// How far apart a rival's platforms lie, and how far they keep off a station and the shore.
const CLEAR: f32 = 97.5;
/// Cash lent while a connection is priced by building it.
pub(crate) const RICH: i64 = i64::MAX / 4;
/// Ours: how long a connection that could not be laid is left alone (40 years of world ticks).
const GIVE_UP: u64 = 40 * 192;

/// What the rivals know of the places. The goods one makes, takes and works up stand on its card, written the next
/// time a rival looks at the place after the card was torn up: when a store there runs out or has something in it
/// again, or an industry is built in the city. What a grown city takes besides is news to them only with its next
/// card. The goods a connection counts as worked up are looked up once for each new card of its start, and none is
/// ever taken off again.
/// Saves hold nothing of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Known {
    cards: Vec<[u64; 3]>,
    listed: Vec<bool>,
    worked: std::collections::HashMap<(usize, usize), u64>,
}

/// What connections are scored by, looked up once for a whole list: the goods' worth, the goods
/// each place makes and takes (a bit for each), those a city works up into others (its industries
/// or itself; nothing for an industry on its own), the last two places of the list and those with
/// a human's station.
struct Scale {
    w: Vec<f32>,
    makes: Vec<u64>,
    takes: Vec<u64>,
    works: Vec<u64>,
    last: [Option<usize>; 2],
    human: Vec<usize>,
}

impl Scale {
    /// The goods to carry from `a` to `b`, and those from `b` to `a`.
    fn ways(&self, a: usize, b: usize) -> (u64, u64) {
        (self.makes[a] & self.takes[b], self.makes[b] & self.takes[a])
    }

    /// The goods worth three times as much from `a` to `b`:
    /// those a city there works up. The original marks a city's own only after going through all
    /// places, so on its way to the last one alone.
    fn worked_up(&self, a: usize, b: usize) -> u64 {
        let last = self.last.into_iter().flatten().find(|&q| q != a);
        self.works[b] | if last == Some(b) { self.works[a] } else { 0 }
    }
}

/// Distance factor of a connection: 1 up to 1000, 0.2 from 8000.
fn distance_factor(d: f32) -> f32 {
    const FALL: f32 = (0.2 - 1.0) * (1.0 / 7000.0);
    if d >= 8000.0 {
        0.2
    } else if d <= 1000.0 {
        1.0
    } else {
        (1.0 - 1000.0 * FALL) + FALL * d
    }
}

/// The square of how far apart two points are. Here and in the rest of a connection's score every
/// step is rounded, and of two that are worth the same the last digit decides which the rival takes:
/// so the steps come in the original's order, the heights first.
fn apart2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y, z) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    z * z + y * y + x * x
}

/// The direction of `v`.
fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-6 { v.map(|x| x * (1.0 / l)) } else { [0.0; 3] }
}

/// Time of a run in the original's reckoning.
fn run_time(d: f32) -> f32 {
    10.0 + (d - 2000.0).max(0.0) * 0.002
}

/// The stops of a train bought or sent another way: with no cars, which it chooses at each as it
/// comes in.
fn no_cars(stops: &[usize]) -> Vec<StopPlan> {
    vec![StopPlan::default(); stops.len()]
}

/// A connection a rival could build: from one of its stations to another place.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Candidate {
    pub score: f32,
    /// Places: producers that are cities or rural industries.
    pub from: usize,
    pub to: usize,
    pub station: usize,
}

/// A rival's list of connections: a heap with the best one on top. Of several worth the same the one on top is built
/// first, so its moves are the original's one by one.
mod heap {
    use super::Candidate;

    /// The one at `k` rises till one at least as good is above it.
    fn up(list: &mut [Candidate], mut k: usize, top: usize) {
        while k > top && list[(k - 1) / 2].score < list[k].score {
            list.swap(k, (k - 1) / 2);
            k = (k - 1) / 2;
        }
    }

    /// The one at `top` sinks to the very end, the better of the two below taking its place each
    /// time, and rises from there.
    fn down(list: &mut [Candidate], top: usize) {
        let mut k = top;
        while 2 * k + 1 < list.len() {
            let (a, b) = (2 * k + 1, 2 * k + 2);
            let next = if b < list.len() && list[b].score >= list[a].score { b } else { a };
            list.swap(k, next);
            k = next;
        }
        up(list, k, top);
    }

    pub fn make(list: &mut [Candidate]) {
        (0..list.len() / 2).rev().for_each(|k| down(list, k));
    }

    pub fn push(list: &mut Vec<Candidate>, c: Candidate) {
        let last = list.len();
        list.push(c);
        up(list, last, 0);
    }

    /// The one at `k`, off the list. The original only ever takes the best.
    pub fn take(list: &mut Vec<Candidate>, k: usize) -> Candidate {
        let c = list.swap_remove(k);
        if k == 0 {
            down(list, 0)
        } else {
            make(list)
        }
        c
    }
}

/// A good a rival wants to bring to market (record 0x4C B).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Mission {
    pub good: usize,
    pub weight: f32,
    /// Where it has to go, if anywhere in particular.
    pub target: Option<usize>,
    /// Comes from a mayor's offer.
    pub offer: bool,
    /// What it is made from, the raw good first, and the stage reached.
    pub chain: Vec<usize>,
    pub stage: Option<usize>,
    /// Places worth reaching now, and the one distances are taken to.
    pub places: Vec<usize>,
    pub aim: Option<usize>,
    /// Own place nearest to the aim so far, and its distance.
    pub home: Option<(usize, f32)>,
    pub done: bool,
}

/// The job a rival has in hand: a step of it on each of its turns.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Job {
    /// The best connection on its list, then a train for the station it built last.
    Connect,
    Serve,
    /// A train from one station to another.
    Train(usize, usize),
    Upgrade(usize),
    /// Saving up for so much cash, since this tick once begun.
    Save(Option<u64>, i64),
    /// Ours (`worth.rs`): a train with this engine for a round of stations.
    Round(Vec<usize>, usize),
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AiState {
    /// Since when it does nothing (start pause, wait after a job), and the tick that ends.
    #[serde(default)]
    pub paused: Option<u64>,
    pub wake: u64,
    pub started: bool,
    /// It takes no turn up to this tick (ai+8).
    #[serde(default)]
    pub rest: u64,
    #[serde(default)]
    pub job: Option<Job>,
    /// Track spending limit for one connection.
    pub track_cap: i64,
    /// It looks at the stock market after this tick.
    pub stock_review: u64,
    /// Possible connections, best first (mission 0's list), and the one in hand with the
    /// tick it was begun.
    #[serde(default)]
    pub list: Vec<Candidate>,
    #[serde(default)]
    pub pending: Option<(u64, Candidate)>,
    /// The price of the line in hand while it waits for money.
    #[serde(default)]
    pub short: Option<i64>,
    /// The last line could not be built: the next job of the kind ends the wide search.
    #[serde(default)]
    pub dropped: bool,
    /// Lines that could not be laid (station, from, to, try), with the ends a second try
    /// starts from and where the first was to end, on the map as `failed_on` says:
    /// laying them again only to fail the same way costs ~100 ms each. With the cash there was: what
    /// it has too little for is not asked about.
    #[serde(skip)]
    pub failed: std::collections::HashMap<(usize, usize, usize, usize), (Option<(bool, bool, [f32; 2])>, i64)>,
    #[serde(skip)]
    pub failed_on: u64,
    /// Ours: connections that could not be laid (station, to) and the tick they may be tried again.
    #[serde(default)]
    pub gave_up: Vec<(usize, usize, u64)>,
    /// Ours: those that cost more than it would pay (station, to), and the price.
    #[serde(default)]
    pub dear: Vec<(usize, usize, i64)>,
    #[serde(default)]
    pub missions: Vec<Mission>,
    /// With none open the missions are looked over after this tick; at once with `look`.
    #[serde(default)]
    pub review: u64,
    #[serde(default)]
    pub look: bool,
    /// Good of the last finished mission, and goods carried so far.
    #[serde(default)]
    pub last_good: Option<usize>,
    #[serde(default)]
    pub shipped: Vec<usize>,
    /// Searching the full reach; keeping clear of the human; may go into debt.
    #[serde(default)]
    pub wide: bool,
    #[serde(default)]
    pub avoid: bool,
    #[serde(default)]
    pub debt: bool,
    /// Cheapest line dropped for its price.
    #[serde(default)]
    pub over: Option<i64>,
    /// The counter of saving up, and whether the last choice was to save.
    #[serde(default)]
    pub patience: Option<i64>,
    #[serde(default)]
    pub saved: Option<bool>,
    /// Its part in the running auction.
    #[serde(default)]
    pub bidding: Option<Bidding>,
    /// Rival company currently targeted for stock purchases.
    #[serde(default)]
    pub stock_target: Option<usize>,
    /// Month since the start in which it last looked for an industry to put up for auction.
    #[serde(default)]
    pub auctioned: u32,
    /// The goods' prices have jumped: the list is to be scored again.
    #[serde(default)]
    pub rescore: bool,
    /// Ours (`worth.rs`): the most the line in hand may cost, the cash its plan waits for, and the
    /// tick up to which it makes no other.
    #[serde(default)]
    pub most: Option<i64>,
    #[serde(default)]
    pub wanted: Option<i64>,
    #[serde(default)]
    pub plan_after: u64,
    /// The place the line in hand goes to.
    #[serde(default)]
    pub line_to: Option<usize>,
    /// The train it looked over last, by its number among its own, and when the next one is due.
    #[serde(default)]
    pub fleet: usize,
    #[serde(default)]
    pub fleet_after: u64,
    /// The places it liked best for a line, and where among all of them it goes on looking.
    #[serde(default)]
    pub found: Vec<usize>,
    #[serde(default)]
    pub scan: usize,
}

impl AiState {
    /// Station `s` is gone, and `moved` has got its number.
    pub(crate) fn station_gone(&mut self, s: usize, moved: usize) {
        let now = |x: &mut usize| *x = if *x == moved { s } else { *x };
        self.list.retain(|c| c.station != s);
        self.pending.take_if(|(_, c)| c.station == s);
        self.gave_up.retain(|g| g.0 != s);
        self.dear.retain(|d| d.0 != s);
        self.list.iter_mut().chain(self.pending.as_mut().map(|p| &mut p.1)).for_each(|c| now(&mut c.station));
        self.gave_up.iter_mut().map(|g| &mut g.0).chain(self.dear.iter_mut().map(|d| &mut d.0)).for_each(now);
        match &mut self.job {
            Some(Job::Train(a, b)) if *a != s && *b != s => [a, b].into_iter().for_each(now),
            Some(Job::Upgrade(x)) if *x != s => now(x),
            Some(Job::Round(stops, _)) if !stops.contains(&s) => stops.iter_mut().for_each(now),
            Some(Job::Train(..) | Job::Upgrade(_) | Job::Round(..)) => self.job = None,
            _ => {}
        }
    }
}

/// Bits of `Player::brain`. This one goes by the original's rules among others that do not.
pub const BY_ORIGINAL: u32 = 1 << 31;

/// What a rival makes of the running auction.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Bidding {
    /// Appraisal, drawn once per auction.
    pub value: i64,
    /// Ticks it lets pass after a bid before it answers, drawn anew for every new leader.
    pub delay: u64,
    /// The leader it last saw.
    pub leader: Option<usize>,
}

/// An end of a station's track: the way out of it and how many pieces go on from there.
#[derive(Clone, Copy)]
struct End {
    node: NodeId,
    out: f32,
    links: usize,
}

impl Game {
    /// The game's LCG (`s = s·0x41C64E6D + 0x3039`, 15 bits).
    pub fn rand(&mut self) -> u32 {
        self.rng = self.rng.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        (self.rng >> 16) & 0x7FFF
    }

    /// Our own preferences of the rivals (new places first, no saving up while there is a line to
    /// build, a quarter of the cash for one, giving up on hopeless ones, a depot beside a station
    /// without room, credit for one that cannot afford any): always with the smarter ones, where
    /// `worth.rs` settles most of it, else with F10 like our track shaping; off = the original.
    pub(crate) fn ours_for(&self, p: usize) -> bool {
        crate::network::shaping() || self.clever_for(p)
    }

    /// AI pause in world ticks from a difficulty range in seconds (4 ticks per second at 1×), shorter
    /// or longer by the rules.
    fn ai_ticks(&self, (lo, hi): (f32, f32)) -> (u32, u32) {
        let second = 4.0 / self.rules.pace.max(0.1);
        ((lo * second) as u32, (hi * second).max(lo * second + 1.0) as u32)
    }

    fn rand_range(&mut self, (lo, hi): (u32, u32)) -> u32 {
        lo + ((hi - lo) as u64 * self.rand() as u64 / 32768) as u32
    }

    /// Add up to `n` AI rivals with characters drawn from the scenario list without
    /// repeats; railroad names are "<last name> Railroad" (ours).
    pub fn add_ai(&mut self, n: usize) {
        // the scenario's characters first; more rivals than it names come from the others
        let mut free = self.world.ai_characters.clone();
        let mut reserve = self.world.ai_reserve.clone();
        for all in [&mut free, &mut reserve] {
            all.retain(|c| self.players.iter().all(|p| p.name != c.0));
        }
        // every railroad starts in a city of its own
        for _ in 0..n.min(self.world.cities.len().saturating_sub(self.players.len())) {
            if free.is_empty() {
                free = std::mem::take(&mut reserve);
            }
            if free.is_empty() || self.players.len() >= MAX_PLAYERS {
                break;
            }
            let k = self.rand_int(free.len() as u32 - 1) as usize;
            let (name, last, robber) = free.remove(k);
            let mut p = Player::new(&name, &format!("{last} Railroad"), true);
            p.robber = robber;
            p.ai_state = AiState { wake: 0, started: false, track_cap: TRACK_CAP, ..Default::default() };
            self.companies.push(crate::stocks::Company::new(self.players.len()));
            self.players.push(p);
            self.apply_start(self.players.len() - 1);
        }
    }

    /// Every railroad draws its own start city: one of the
    /// `<bIsStartLocation>` cities, or any city when they are too few. Everyone gets a free
    /// Depot there at once. `first` fixes the player's city; returns it.
    pub fn start_cities(&mut self, first: Option<usize>) -> Option<usize> {
        let n = self.players.len();
        if self.world.cities.len() < n {
            return None;
        }
        let mut pool: Vec<usize> = (0..self.world.cities.len()).filter(|&c| self.world.cities[c].start).collect();
        if pool.len() < 4 {
            pool = (0..self.world.cities.len()).collect();
        }
        let mut homes: Vec<usize> = first.into_iter().collect();
        while homes.len() < n {
            // more railroads than start cities, or than the original has where any will do (ours):
            // the rest start where there is something to trade, or else anywhere
            let any = 0..self.world.cities.len();
            let left = |pool: &[usize]| pool.iter().any(|c| !homes.contains(c));
            if !left(&pool) || homes.len() >= 4 && pool.len() == any.len() {
                let towns: Vec<usize> = any.clone().filter(|&c| self.world.cities[c].level > 0).collect();
                pool = if left(&towns) { towns } else { any.collect() };
            }
            let c = pool[self.rand() as usize * pool.len() / 32768];
            if !homes.contains(&c) {
                homes.push(c);
            }
        }
        // the markets have no room yet (comes after the depots), so every price is a middle one
        let markets = self.markets.clone();
        self.markets.iter_mut().for_each(|m| (m.b, m.c) = (0.0, 0.0));
        self.ai_prices = self.ai_weights();
        for p in 0..n {
            let Err(e) = self.start_depot(p, homes[p]) else { continue };
            eprintln!("no start depot in {}: {e:#}", self.world.cities[homes[p]].name);
            // the city the player asked for stays; anyone else tries the other free ones
            if p == 0 && first.is_some() {
                continue;
            }
            for c in 0..self.world.cities.len() {
                if !homes.contains(&c) && self.start_depot(p, c).is_ok() {
                    homes[p] = c;
                    break;
                }
            }
        }
        self.markets = markets;
        Some(homes[0])
    }

    /// Free Terminal of player `p` over the middle of one piece of 1500 units, south of the city
    /// and turned with it, ((level + 3) / 2 + 4) blocks from its centre.
    pub(crate) fn start_depot(&mut self, p: usize, city: usize) -> Result<()> {
        let c = &self.world.cities[city];
        let off = ((c.level + 3) / 2 + 4) as f32 * self.world.block;
        let end = |x: f32| {
            let e = c.at([x, -off]);
            [e[0], e[1], self.world.surface_at(e).0]
        };
        let (a, b) = (end(-750.0), end(750.0));
        let to = Target::Turned([b[0], b[1]], b[2], c.turn);
        let turned = c.turn + std::f32::consts::FRAC_PI_2;
        let actor = std::mem::replace(&mut self.actor, p);
        // one piece with the station over its middle, on whatever ground there is; it cost nothing
        // and is worth nothing
        let built = self.quote_headed(a, c.turn, to).map(|q| {
            let first = self.net.pieces.len();
            self.net.builder = p;
            let from = self.net.add_free_start(&q);
            self.net.build(from, to, q);
            for p in first..self.net.pieces.len() {
                self.conform_piece(p);
            }
            // the building on the side of the city
            let s = self.net.add_station(&self.world, first, Serves::City(city), true);
            self.net.settle(s);
            self.net.stations[s].turned = Some(turned);
            // the biggest kind, counted at its full price
            if let Some(d) = self.world.depots.called("Terminal") {
                self.net.stations[s].become_kind(d.clone());
            }
            self.blocks = self.net.blocks();
        });
        self.actor = actor;
        built?;
        self.station_added(self.net.stations.len() - 1);
        Ok(())
    }

    /// One world tick of the rivals: the start pause of a new one, the
    /// auctions, and the turn of the one that has it.
    pub(crate) fn ai_tick(&mut self) {
        let now = self.ticks;
        for p in 1..self.players.len() {
            if self.players[p].ai && !self.players[p].ai_state.started {
                let range = self.ai_ticks(self.level().start_time);
                let pause = self.drawing(Draws::Rival(p), |g| g.rand_range(range)) as u64;
                let pause = pause + (self.rules.head_start * 12.0) as u64 * u64::from(self.calendar.turns);
                let s = &mut self.players[p].ai_state;
                s.started = true;
                (s.paused, s.wake) = (Some(now), now + pause);
                // when it first looks at its missions and at the market
                (s.review, s.stock_review) = (now + 240, now + 1200);
            }
        }
        self.ai_prices_tick();
        self.ai_auction_tick();
        self.ai_guard_tick();
        if self.rules.pace > 0.0
            && let Some(p) = self.ai_gate()
        {
            self.ai_slush(p);
            crate::tally::turn(p);
            let actor = std::mem::replace(&mut self.actor, p);
            self.drawing(Draws::Rival(p), |g| g.ai_step(p));
            self.actor = actor;
        }
    }

    /// The rival that takes its turn now: more than 3 ticks after the
    /// turn before, and more than 20 after its own last one, or 4 when that ended a job. The turn
    /// goes round those with stations; one that has to wait keeps the others waiting. (In the
    /// original a rival bought out while the turn is its own never passes it on, and nobody
    /// thinks again before the game is loaded anew.)
    fn ai_gate(&mut self) -> Option<usize> {
        let n = self.players.len();
        let able = |g: &Self, p: usize| g.players[p].ai && !g.players[p].out && g.net.stations.iter().any(|s| s.owner == p);
        let after = |g: &Self, p: usize| (1..=n).map(|k| (p + k) % n).find(|&q| able(g, q));
        if !able(self, self.ai_turn) {
            self.ai_turn = after(self, self.ai_turn)?;
        }
        let p = self.ai_turn;
        // (with more than three rivals the turns come faster, so that each still thinks about as often: ours)
        let rivals = self.players.iter().filter(|p| p.ai && !p.out).count() as u64;
        let pace = self.rules.pace.max(0.1);
        let gap = ((12 / rivals.max(3)) as f32 / pace).max(1.0) as u64;
        if self.ticks < self.ai_last + gap || self.ticks <= self.players[p].ai_state.rest {
            return None;
        }
        self.ai_turn = after(self, p)?;
        self.ai_last = self.ticks;
        self.players[p].ai_state.rest = self.ticks + (20.0 / pace) as u64;
        Some(p)
    }

    /// What goods are worth to the rivals changes with the market; when one jumps by over 2000 in
    /// a tick they score their connections again.
    fn ai_prices_tick(&mut self) {
        let now = self.ai_weights();
        let old = std::mem::replace(&mut self.ai_prices, now);
        if old.iter().zip(&self.ai_prices).any(|(a, b)| (a - b).abs() > 2_000.0) {
            self.players.iter_mut().filter(|p| p.ai).for_each(|p| p.ai_state.rescore = true);
        }
    }

    /// The turn of rival `p`: a job is chosen, or one step of it done.
    fn ai_step(&mut self, p: usize) {
        let now = self.ticks;
        let s = &mut self.players[p].ai_state;
        if let Some(since) = s.paused {
            // the time it paused does not count for the missions and the market
            if s.wake < now {
                s.paused = None;
                s.review += now - since;
                s.stock_review += now - since;
            }
            return;
        }
        self.ai_avoid(p);
        self.know_engines(p);
        // ours finds what pays by itself, without the list and the missions
        let smart = self.clever_for(p);
        if std::mem::take(&mut self.players[p].ai_state.rescore) && !smart {
            self.ai_rescore(p);
        }
        let job = match self.players[p].ai_state.job.take() {
            None => self.ai_choose(p),
            Some(job) => self.ai_work(p, job),
        };
        self.players[p].ai_state.job = job;
        self.ai_fleet(p);
        // while a mission is open they are looked over only when a train has been bought or a
        // mayor's offer has come or been met
        let s = &self.players[p].ai_state;
        let open = s.missions.iter().any(|m| !m.done);
        let look = !smart && (s.look || !open && now > s.review);
        if look {
            self.ai_review_missions(p);
            self.ai_update_missions(p, None);
        }
        if look || open {
            let s = &mut self.players[p].ai_state;
            (s.look, s.review) = (false, now + 240);
        }
        self.ai_stock_review(p);
    }

    /// Every rival looks its missions over on its next turn, open or not.
    pub(crate) fn ai_look_all(&mut self) {
        self.players.iter_mut().filter(|p| p.ai).for_each(|p| p.ai_state.look = true);
    }

    /// The job with the highest score, the first one on a tie: connection, train, station upgrade, saving. It takes the whole turn. With
    /// nothing worth doing there is none; the original has the first one then, which in 1.1 finds
    /// nothing to do and never ends.
    fn ai_choose(&mut self, p: usize) -> Option<Job> {
        if self.clever_for(p) {
            return self.ai_choose_well(p);
        }
        let build = self.ai_route_score(p);
        let train = self.ai_train_wanted(p);
        let upgrade = self.ai_upgrade_wanted(p);
        // ours: no saving up while there is a line to build
        let save = if self.ours_for(p) && build > 0 { 0 } else { self.ai_save_score(p) };
        let scores = [build, train.map_or(0, |t| t.0), upgrade.map_or(0, |u| u.0), save];
        let best = (0..4).fold(0, |b, k| if scores[k] > scores[b] { k } else { b });
        match best {
            1 => train.map(|(_, from, to)| Job::Train(from, to)),
            2 => upgrade.map(|(_, s)| Job::Upgrade(s)),
            3 => {
                let cash = self.players[p].cash;
                Some(Job::Save(None, 2 * if (0..=200_000).contains(&cash) { 200_000 } else { cash }))
            }
            _ => (build > 0).then_some(Job::Connect),
        }
    }

    /// Score of building (as in 1.1): that of the best connection. A list whose best one is worth
    /// nothing is scored again, or filled when it is empty; if that does not help it is emptied.
    fn ai_route_score(&mut self, p: usize) -> i64 {
        if self.enough_stations(p) {
            return 0;
        }
        let top = |g: &mut Self| g.ai_pick(p).map_or(0, |k| g.players[p].ai_state.list[k].score as i64);
        let mut best = top(self);
        if best == 0 {
            self.ai_collect(p, None);
            best = top(self);
        }
        if best == 0 {
            self.players[p].ai_state.list.clear();
            self.ai_look_further(p);
        }
        best
    }

    /// One step of the job in hand; None when it is over. Only a connection is
    /// followed by a pause.
    fn ai_work(&mut self, p: usize, job: Job) -> Option<Job> {
        let now = self.ticks;
        let mine = |g: &Self, s: usize| g.net.stations.get(s).is_some_and(|x| x.owner == p);
        match job {
            Job::Connect => {
                if self.players[p].ai_state.pending.is_none() && !self.ai_next_route(p) {
                    return None;
                }
                match self.ai_build(p) {
                    None => Some(Job::Connect),
                    Some(built) => built.then_some(Job::Serve),
                }
            }
            Job::Serve => {
                if self.clever_for(p) {
                    self.ai_serve_well(p);
                } else if let Some(&s) = self.stations_of(p).last() {
                    let _ = self.ai_add_train(p, s, None);
                }
                let wait = self.rand_range(self.ai_ticks(self.level().wait_interval)) as u64;
                let s = &mut self.players[p].ai_state;
                (s.wide, s.debt) = (false, false);
                (s.paused, s.wake) = (Some(now), now + wait);
                None
            }
            Job::Train(from, to) => {
                if mine(self, from) && mine(self, to) {
                    let _ = self.ai_add_train(p, from, Some(to));
                }
                None
            }
            Job::Round(stops, e) => {
                if stops.iter().all(|&s| mine(self, s)) {
                    self.ai_buy(p, e, &stops);
                }
                None
            }
            Job::Upgrade(s) => {
                if mine(self, s) {
                    let _ = match self.clever_for(p) && self.players[p].ai_state.debt {
                        true => self.ai_lent(p, |g| g.upgrade_station(s)),
                        false => self.upgrade_station(s),
                    };
                }
                None
            }
            // until the cash doubles, 240 ticks pass or the income drops
            Job::Save(since, goal) => {
                let since = since.unwrap_or(now);
                let s = &mut self.players[p].ai_state;
                (s.saved, s.rest) = (Some(true), now + 4);
                let over = self.players[p].last_row[0] < 50_000 || self.players[p].cash > goal || now > since + 240;
                (!over).then_some(Job::Save(Some(since), goal))
            }
        }
    }

    /// Score of saving up: with Robber + 4 stations, Robber + 3 trains and
    /// 50 000 earned in the last two-year row, a counter that starts at 10·(5 − Robber), loses 10
    /// after each pause and gains 10 otherwise, at most that income / 4000. A Tycoon does not
    /// save twice running, and starts from nothing after it (1.1: less idling).
    fn ai_save_score(&mut self, p: usize) -> i64 {
        let robber = self.robber(p) as usize;
        let earned = self.players[p].last_row[0];
        if self.stations_of(p).len() < robber + 4 || self.ai_train_places(p) < robber + 3 || earned < 50_000 {
            return 0;
        }
        let start = (5 - robber.min(5) as i64) * 10;
        let tycoon = self.difficulty == 4;
        let rest = self.ticks + 4;
        let s = &mut self.players[p].ai_state;
        if tycoon && s.saved == Some(true) {
            (s.patience, s.saved) = (Some(0), Some(false));
            return 0;
        }
        let mut c = s.patience.unwrap_or(start);
        c += match s.saved {
            Some(true) => -10,
            Some(false) => 10,
            None => 0,
        };
        c = c.min(start + 20).max(0);
        (s.patience, s.saved, s.rest) = (Some(c), Some(false), rest);
        c.min(earned / 4000)
    }

    /// Keeping clear of the human: below Tycoon, for the first
    /// 10·2^(3 − level) years, unless the search has already been widened.
    fn ai_avoid(&mut self, p: usize) {
        let years = self.calendar.year.saturating_sub(self.calendar.start);
        let on = match self.rules.clear {
            0 => self.difficulty < 4 && years < 10 << (3 - self.difficulty),
            n => n == 1,
        };
        let (clever, never) = (self.clever_for(p), self.rules.clear == 2);
        let s = &mut self.players[p].ai_state;
        if clever || never {
            // (`best_line` widens the search)
            s.avoid = on;
        } else if !s.wide && !s.avoid && on {
            (s.avoid, s.rescore) = (true, true);
        }
    }

    /// The place (city or rural industry) a producer belongs to.
    fn place_of_producer(&self, q: usize) -> usize {
        match self.producers[q].owner {
            crate::producers::Owner::Industry(i) => self.world.industries[i].city.unwrap_or(q),
            crate::producers::Owner::City(_) => q,
        }
    }

    /// The places of all producers from `first` on go on the list of who makes what.
    pub(crate) fn note_makers(&mut self, first: usize) {
        for q in first..self.producers.len() {
            let at = self.place_of_producer(q);
            for r in &self.producers[q].recipes {
                let Some(out) = r.output else { continue };
                let row = self.makers.iter().position(|m| (m.0, m.1) == (r.input, out)).unwrap_or(self.makers.len());
                if row == self.makers.len() {
                    self.makers.push((r.input, out, Vec::new()));
                }
                if !self.makers[row].2.contains(&at) {
                    self.makers[row].2.push(at);
                }
            }
        }
    }

    /// Producers of a good, as places, with the input of the first recipe that makes it. A city that has grown
    /// since the list was written is not among them.
    fn ai_source(&self, good: usize) -> Option<(Option<usize>, Vec<usize>)> {
        self.makers.iter().find(|m| m.1 == good).map(|m| (m.0, m.2.clone()))
    }

    /// A good and everything it is made from, the raw good first.
    fn ai_chain(&self, good: usize) -> Vec<usize> {
        let mut chain = vec![good];
        while let Some((Some(input), _)) = self.ai_source(chain[0]) {
            if chain.contains(&input) {
                break;
            }
            chain.insert(0, input);
        }
        chain
    }

    /// A mission for a good and a target there is none for yet; a mayor's offer
    ///  does not mind one of the rival's own.
    fn ai_add_mission(&mut self, p: usize, good: usize, weight: f32, target: Option<usize>, offer: bool) {
        if self.players[p].ai_state.missions.iter().any(|m| m.good == good && m.target == target && (m.offer || !offer)) {
            return;
        }
        let chain = self.ai_chain(good);
        self.players[p].ai_state.missions.push(Mission { good, weight, target, offer, chain, ..Default::default() });
    }

    /// Finished missions go; the dearest good the railroad has not carried yet,
    /// whose whole chain has producers, becomes one;
    /// with more than 2 trains so does a mayor's offer.
    fn ai_review_missions(&mut self, p: usize) {
        self.players[p].ai_state.missions.retain(|m| !m.done);
        let w = self.ai_weights();
        let mut goods: Vec<usize> = (0..w.len()).filter(|&g| w[g] > 0.0).collect();
        goods.sort_by(|&a, &b| w[b].total_cmp(&w[a]));
        let s = &self.players[p].ai_state;
        let pick = goods
            .into_iter()
            .find(|&g| s.last_good != Some(g) && !s.shipped.contains(&g) && self.ai_chain(g).iter().all(|&c| self.ai_source(c).is_some()));
        if let Some(g) = pick
            && !s.missions.iter().any(|m| m.good == g && !m.offer)
        {
            self.ai_add_mission(p, g, w[g], None, false);
        }
        if self.ai_train_places(p) > 2
            && let Some(m) = self.events.mayor.clone()
        {
            let at = self.place_of_producer(m.target);
            self.ai_add_mission(p, m.good, 100_000.0, Some(at), true);
        }
    }

    /// The station of player `p` at a place.
    pub(crate) fn ai_station_at(&self, p: usize, place: usize) -> Option<usize> {
        (0..self.net.stations.len()).find(|&s| self.net.stations[s].owner == p && self.place_of(s) == place)
    }

    /// Where each mission stands: the first good of the chain without a station
    /// at any of its producers, or with none joined to the stage before; its producers are the
    /// places to reach. After the last good comes the mission's own target, open till a train is
    /// meant for it (`ai_reached`). The line sets out from the place nearest to it: of all with a
    /// station, or the new one `at` if that is nearer than the one before.
    fn ai_update_missions(&mut self, p: usize, at: Option<usize>) {
        let mut missions = std::mem::take(&mut self.players[p].ai_state.missions);
        let homes = at.map_or_else(|| self.stations_of(p).iter().map(|&s| self.place_of(s)).collect(), |q| vec![q]);
        for m in missions.iter_mut() {
            if m.offer
                && !self.events.mayor.as_ref().is_some_and(|o| o.good == m.good && Some(self.place_of_producer(o.target)) == m.target)
            {
                m.done = true;
            }
            if m.done {
                continue;
            }
            let from = m.stage.and_then(|g| m.chain.iter().position(|&c| c == g)).unwrap_or(0);
            let mut before = from.checked_sub(1).map(|k| m.chain[k]);
            let mut open = None;
            for &g in &m.chain[from..] {
                let places = self.ai_source(g).map_or(Vec::new(), |r| r.1);
                // the original asks by mistake for another station of the same stage
                let earlier = match before {
                    Some(b) if self.ours_for(p) => self.ai_source(b).map_or(Vec::new(), |r| r.1),
                    _ => places.clone(),
                };
                let own = |&q: &usize| self.ai_station_at(p, q);
                let joined = |s: usize| {
                    earlier.iter().filter_map(own).any(|x| x != s && self.net.route(x, s).is_some() && self.net.route(s, x).is_some())
                };
                let served = places.iter().filter_map(own).any(|s| before.is_none() || joined(s));
                if !served {
                    open = Some((g, places));
                    break;
                }
                before = Some(g);
            }
            match (open, m.target) {
                (Some((g, places)), _) => {
                    m.aim = places.last().copied();
                    (m.stage, m.places) = (Some(g), places);
                }
                (None, None) => {
                    m.done = true;
                    self.players[p].ai_state.last_good = Some(m.good);
                }
                (None, Some(t)) => (m.stage, m.places, m.aim) = (None, vec![t], Some(t)),
            }
            let Some(aim) = m.aim else { continue };
            for &h in &homes {
                let d = self.place_distance(h, aim);
                if m.home.is_none_or(|(_, best)| d < best) {
                    m.home = Some((h, d));
                }
            }
        }
        self.players[p].ai_state.missions = missions;
    }

    pub(crate) fn place_distance(&self, a: usize, b: usize) -> f32 {
        apart2(self.producers[a].pos, self.producers[b].pos).sqrt()
    }

    /// Extra points of missions for a connection `a`–`b`: how far it points the right way
    ///  and the weight of the missions that want
    /// `b`, twice for one whose good it carries.
    fn ai_mission_terms(&self, p: usize, s: &Scale, a: usize, b: usize) -> (f32, f32) {
        let pos = |q: usize| self.producers[q].pos;
        let way = |a: usize, b: usize| unit([pos(b)[0] - pos(a)[0], pos(b)[1] - pos(a)[1], 0.0]);
        let (mut align, mut bonus) = (0.0f32, 0.0f32);
        let dir = way(a, b);
        for m in self.players[p].ai_state.missions.iter().filter(|m| !m.done) {
            if let Some((home, reach)) = m.home
                && self.place_distance(home, b) < reach
            {
                let to = way(a, home);
                align = align.max(dir[1] * to[1] + dir[0] * to[0]);
            }
            if m.places.contains(&b) {
                let w = m.weight * 0.001;
                bonus = bonus.max(w);
                // twice as much when the good is carried from here to there; the other way round the
                // original asks by mistake whether mail is made there, or passengers when the good is
                // not taken here, so to a city it is always twice (1.1)
                let there = s.ways(a, b).0 >> m.good & 1 == 1;
                let asked = usize::from(m.good != 0 && s.takes[a] >> m.good & 1 == 1);
                if there || s.makes[b] >> asked & 1 == 1 {
                    bonus += w;
                }
            }
        }
        (align, bonus * distance_factor(self.place_distance(a, b)))
    }

    /// What every place makes and takes at the moment: a city what it and its industries have some of
    /// (before 1.1 its own whether there was any or not), and all they take.
    fn ai_scale(&self) -> Scale {
        let (n, k) = (self.world.cities.len(), self.producers.len());
        let human =
            (0..self.net.stations.len()).filter(|&s| !self.players[self.net.stations[s].owner].ai).map(|s| self.place_of(s)).collect();
        let mut places = self.ai_places().into_iter().rev();
        let last = [places.next(), places.next()];
        let mut s = Scale { w: self.ai_weights(), makes: vec![0; k], takes: vec![0; k], works: vec![0; k], last, human };
        for (q, pr) in self.producers.iter().enumerate() {
            // (an industry in a city counts for the city too)
            let city = q.checked_sub(n).and_then(|i| self.world.industries[i].city);
            for at in std::iter::once(q).chain(city) {
                for r in &pr.recipes {
                    s.makes[at] |= r.output.filter(|&g| at >= n || pr.available(g) > 0.0).map_or(0, |g| 1 << g);
                    s.takes[at] |= r.input.map_or(0, |g| 1 << g);
                    s.works[at] |= r.input.filter(|_| at < n && r.output.is_some()).map_or(0, |g| 1 << g);
                }
            }
        }
        s
    }

    /// The same as the rivals know it, by the cards of the places: those of the places `anew` are
    /// written now, and with `rest` all that are missing.
    fn ai_known(&mut self, anew: &[usize], rest: bool) -> Scale {
        // (one that plays our way always knows how things stand)
        let ours = self.ours_for(self.actor);
        let rest = rest || ours;
        let mut s = self.ai_scale();
        let known = &mut self.known[usize::from(ours)];
        if ours {
            *known = Known::default();
        }
        known.cards.resize(self.producers.len(), [0; 3]);
        known.listed.resize(self.producers.len(), false);
        for (q, card) in known.cards.iter_mut().enumerate() {
            if rest && card[0] | card[1] == 0 || anew.contains(&q) {
                *card = [s.makes[q], s.takes[q], s.works[q]];
            }
            [s.makes[q], s.takes[q], s.works[q]] = *card;
        }
        s
    }

    /// What the connections of place `a` count as worked up, once for each card of it.
    fn ai_note_worked(&mut self, s: &Scale, a: usize) {
        let whose = usize::from(self.ours_for(self.actor));
        if std::mem::replace(&mut self.known[whose].listed[a], true) {
            return;
        }
        for b in self.ai_places().into_iter().filter(|&b| b != a) {
            *self.known[whose].worked.entry((a, b)).or_default() |= s.worked_up(a, b);
        }
    }

    /// The card of the place of producer `q` is torn up when a good is on it of which there is none
    /// left here, or not on it though there is some. (Ours write theirs anew each time.)
    pub(crate) fn ai_check_card(&mut self, q: usize) {
        let Some(card) = self.known[0].cards.get(self.place_of_producer(q)) else { return };
        let wrong = |r: &crate::producers::Recipe| r.output.is_some_and(|g| (card[0] >> g & 1 == 1) != (r.stock_out > 0.0));
        if self.producers[q].recipes.iter().any(wrong) {
            self.ai_tear_card(q);
        }
    }

    pub(crate) fn ai_tear_card(&mut self, q: usize) {
        let at = self.place_of_producer(q);
        if at < self.known[0].cards.len() {
            (self.known[0].cards[at], self.known[0].listed[at]) = ([0; 3], false);
        }
    }

    /// Score of a connection from place `a` to place `b` for player `p`: (alignment + 1)·value + bonus. The value is that
    /// of the goods the two trade, nothing when its first stations at both are `joined` already; a
    /// mission adds to a place, it does not hide the others.
    fn ai_score(&self, p: usize, s: &Scale, a: usize, b: usize, joined: bool) -> f32 {
        let (align, bonus) = self.ai_mission_terms(p, s, a, b);
        let value = if joined { 0.0 } else { self.route_value(p, s, a, b) };
        (align + 1.0) * value + bonus
    }

    /// Refresh the list of possible connections, best first: they are scored again,
    /// and those of the new station `at` added, or of every station when there are none.
    fn ai_collect(&mut self, p: usize, at: Option<usize>) {
        self.ai_rescore(p);
        let from = match at {
            Some(s) => vec![s],
            None if !self.players[p].ai_state.list.is_empty() => Vec::new(),
            None => self.stations_of(p),
        };
        // (places on its list of trains, so one that sold its first and has another counts as two)
        let trains = self.ai_train_places(p);
        let reach = if trains < 2 && !self.players[p].ai_state.wide { REACH_FIRST } else { REACH };
        self.ai_list(p, &from, reach);
    }

    /// On the list with the connections of stations `from` to every other place: one further than `reach` is worth nothing till the next
    /// scoring (before 1.1 it was left out).
    fn ai_list(&mut self, p: usize, from: &[usize], reach: f32) {
        let scale = self.ai_known(&[], true);
        for &s in from {
            self.ai_note_worked(&scale, self.place_of(s));
        }
        let mut list = std::mem::take(&mut self.players[p].ai_state.list);
        let mut joined = self.ai_joined(p);
        for &s in from {
            let a = self.place_of(s);
            for b in self.ai_places().into_iter().filter(|&b| b != a) {
                let score = if self.place_distance(a, b) > reach { 0.0 } else { self.ai_score(p, &scale, a, b, joined(a, b)) };
                heap::push(&mut list, Candidate { score, from: a, to: b, station: s });
            }
        }
        drop(joined);
        self.players[p].ai_state.list = list;
    }

    /// The connections on the list with their scores as they are now, best first.
    fn ai_rescore(&mut self, p: usize) {
        let scale = self.ai_known(&[], true);
        let mut list = std::mem::take(&mut self.players[p].ai_state.list);
        let mut joined = self.ai_joined(p);
        for c in &mut list {
            c.score = self.ai_score(p, &scale, c.from, c.to, joined(c.from, c.to));
        }
        drop(joined);
        heap::make(&mut list);
        self.players[p].ai_state.list = list;
    }

    /// Whether the first stations of player `p` at two places are joined. Ours: any of those there.
    fn ai_joined(&self, p: usize) -> impl FnMut(usize, usize) -> bool + '_ {
        let mut at: std::collections::HashMap<usize, Vec<usize>> = Default::default();
        for s in self.stations_of(p) {
            let there = at.entry(self.place_of(s)).or_default();
            if there.is_empty() || self.ours_for(p) {
                there.push(s);
            }
        }
        let mut nets = std::collections::HashMap::new();
        move |a, b| {
            let (Some(from), Some(to)) = (at.get(&a), at.get(&b)) else { return false };
            from.iter().any(|&s| {
                let net = nets.entry(s).or_insert_with(|| self.net.reach(s));
                to.iter().any(|&o| self.net.reaches(net, o))
            })
        }
    }

    /// The first station of player `p` at each place where it has one.
    fn ai_homes(&self, p: usize) -> std::collections::HashMap<usize, usize> {
        self.stations_of(p).into_iter().rev().map(|s| (self.place_of(s), s)).collect()
    }

    /// Cities and rural industries.
    pub(crate) fn ai_places(&self) -> Vec<usize> {
        let n = self.world.cities.len();
        (0..n).chain((0..self.world.industries.len()).filter(|&i| self.world.industries[i].city.is_none()).map(|i| n + i)).collect()
    }

    /// The connection on the list to start on: the best one.
    fn ai_pick(&mut self, p: usize) -> Option<usize> {
        if !self.ours_for(p) {
            return self.players[p].ai_state.list.first().filter(|c| c.score > 0.0).map(|_| 0);
        }
        let now = self.ticks;
        self.players[p].ai_state.gave_up.retain(|g| g.2 > now);
        let (pick, over) = self.ai_pick_ours(p);
        if pick.is_none() {
            self.players[p].ai_state.over = over;
        }
        pick
    }

    /// Ours: the best connection that can be laid and paid for, to a place without a station of its
    /// own before a link between two it has. One from a station without room will do as long as a
    /// depot fits beside it, and what could not be laid waits its turn. Also the price of the
    /// cheapest one too dear now.
    fn ai_pick_ours(&self, p: usize) -> (Option<usize>, Option<i64>) {
        let (cash, cap, s) = (self.players[p].cash, self.ai_cap(p), &self.players[p].ai_state);
        // a poor one waits for the money of the line in hand, or borrows
        let most = if cash < TRACK_CAP || s.debt { cap } else { cap.min(cash) };
        let gone: std::collections::HashSet<(usize, usize)> = s.gave_up.iter().map(|g| (g.0, g.1)).collect();
        let dear: std::collections::HashMap<(usize, usize), i64> = s.dear.iter().map(|d| ((d.0, d.1), d.2)).collect();
        // at first the price is that of the track alone, for what is left of the way between two stations
        let rate = 30.0 * self.patent_mod(p, crate::events::TRACK_COST) * self.level_of(p).track_cost;
        let homes = self.ai_homes(p);
        let mut over: Option<i64> = None;
        let mut best: Vec<(usize, &Candidate)> = s.list.iter().enumerate().filter(|(_, c)| c.score >= 1.0).collect();
        best.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
        for new in [true, false] {
            for &(k, c) in best.iter().filter(|(_, c)| homes.contains_key(&c.to) != new) {
                let room = |x: usize| self.net.takes_track(x);
                let fits = match homes.get(&c.to) {
                    Some(&o) => room(c.station) && room(o),
                    None => (room(c.station) || !self.ai_crowded(c.from)) && !self.ai_crowded(c.to),
                };
                if !fits || gone.contains(&(c.station, c.to)) {
                    continue;
                }
                let price = dear.get(&(c.station, c.to)).copied().unwrap_or(((self.place_distance(c.from, c.to) - 2000.0) * rate) as i64);
                if price <= most {
                    return (Some(k), None);
                }
                over = Some(over.map_or(price, |o| o.min(price)));
            }
        }
        (None, over)
    }

    /// Two stations stand at place `q` already, whoever owns them: there is no room for another.
    pub(crate) fn ai_crowded(&self, q: usize) -> bool {
        (0..self.net.stations.len()).filter(|&s| self.place_of(s) == q).count() > 1
    }

    /// The most rival `p` pays for one line. Ours: a quarter of its cash may go on one, so a rich
    /// rival is not held back.
    fn ai_cap(&self, p: usize) -> i64 {
        let pl = &self.players[p];
        if let Some(most) = pl.ai_state.most.filter(|_| self.clever_for(p)) {
            return most;
        }
        pl.ai_state.track_cap.max(if self.ours_for(p) { pl.cash / 4 } else { 0 })
    }

    /// Take the best connection off the list. With none left
    /// look further and fill the list anew for the next job.
    fn ai_next_route(&mut self, p: usize) -> bool {
        let now = self.ticks;
        let s = &mut self.players[p].ai_state;
        if std::mem::take(&mut s.dropped) {
            s.wide = false;
        }
        let mut pick = self.ai_pick(p);
        // ours: before a link between its own stations, the list is scored over again
        if self.ours_for(p) && pick.is_some_and(|k| self.ai_station_at(p, self.players[p].ai_state.list[k].to).is_some()) {
            self.ai_collect(p, None);
            pick = self.ai_pick(p);
        }
        if let Some(k) = pick {
            let s = &mut self.players[p].ai_state;
            let c = heap::take(&mut s.list, k);
            (s.pending, s.short) = (Some((now, c)), None);
            return true;
        }
        self.ai_look_further(p);
        self.players[p].ai_state.list.clear();
        self.ai_collect(p, None);
        false
    }

    /// Nothing left to build: the search goes wide, or if it is does not keep clear of the human
    /// any more, and the track limit goes up.
    fn ai_look_further(&mut self, p: usize) {
        let s = &mut self.players[p].ai_state;
        if !s.wide {
            s.wide = true;
        } else {
            s.avoid = false;
        }
        self.ai_raise_track_cap(p);
    }

    /// `ai_raise_track_cap`: 50 000 above the cheapest line that was too dear. A
    /// railroad without the cash for it, without shares and without trains may go into debt.
    fn ai_raise_track_cap(&mut self, p: usize) {
        let Some(over) = self.players[p].ai_state.over.take() else {
            self.ai_nearest_mission(p, None);
            self.players[p].ai_state.avoid = false;
            return;
        };
        let shares = self.companies.iter().enumerate().any(|(c, co)| !self.players[c].out && co.held[p] > 0);
        let trains = self.trains.iter().any(|t| t.owner == p);
        let poor = self.players[p].cash < over && !shares && !trains;
        let s = &mut self.players[p].ai_state;
        s.track_cap = over + TRACK_CAP_RAISE;
        s.debt |= poor;
    }

    /// The nearest place within 8 000 of station `at`, or
    /// of the first one, without a station, that trades a good with another such place; its good
    /// is one the station has no use for, the first of them if there are more. The mission is for
    /// the nearer place if that takes any of these goods. Weight: a quarter of the price.
    fn ai_nearest_mission(&mut self, p: usize, at: Option<usize>) {
        let s = &self.players[p].ai_state;
        if !self.trains.iter().any(|t| t.owner == p) && !s.missions.is_empty() && !s.wide {
            return;
        }
        let Some(first) = at.or_else(|| self.stations_of(p).first().copied()) else { return };
        let home = self.place_of(first);
        let scale = self.ai_known(&[home], true);
        let homes = self.ai_homes(p);
        let places: Vec<usize> = self.ai_places().into_iter().filter(|&q| q != home && !homes.contains_key(&q)).collect();
        let mut best: Option<(f32, usize, usize)> = None;
        for &q in &places {
            // seen from above; the original takes the squares of the models' radii off, some 10 of 3000
            let (a, b) = (self.producers[home].pos, self.producers[q].pos);
            let near = (a[0] - b[0]).hypot(a[1] - b[1]);
            if near > 8_000.0 {
                continue;
            }
            self.ai_note_worked(&scale, q);
            for &r in places.iter().filter(|&&r| r != q) {
                let d = near + self.place_distance(q, r);
                if best.is_some_and(|b| d >= b.0) {
                    continue;
                }
                let (there, back) = scale.ways(q, r);
                let goods = (there | back) & !(scale.makes[home] | scale.takes[home]);
                if goods != 0 && self.ai_score(p, &scale, q, r, false) > 0.0 {
                    best = Some((d, goods.trailing_zeros() as usize, if goods & scale.takes[q] != 0 { q } else { r }));
                }
            }
        }
        if let Some((_, good, target)) = best {
            self.ai_add_mission(p, good, (self.car_price(good) / 4) as f32, Some(target), false);
            self.ai_update_missions(p, None);
            self.ai_collect(p, None);
        }
    }

    /// A station has been built: the human's makes every rival score its
    /// connections again; a rival's own ends its wide search, puts the connections of the new one
    /// on its list and looks for a mission round it.
    pub(crate) fn station_added(&mut self, s: usize) {
        let p = self.net.stations[s].owner;
        if !self.players[p].ai {
            self.ai_score_anew();
            return;
        }
        if self.clever_for(p) {
            return;
        }
        self.ai_update_missions(p, Some(self.place_of(s)));
        self.players[p].ai_state.wide = false;
        self.ai_collect(p, Some(s));
        self.ai_nearest_mission(p, Some(s));
    }

    /// The rivals by the original's rules score their connections again.
    fn ai_score_anew(&mut self) {
        for q in 1..self.players.len() {
            if self.players[q].ai && !self.clever_for(q) {
                self.players[q].ai_state.rescore = true;
            }
        }
    }

    /// The same for the stations of a railroad `p` has bought.
    pub(crate) fn stations_bought(&mut self, p: usize, stations: &[usize]) {
        if !self.players[p].ai {
            self.ai_score_anew();
            return;
        }
        if self.clever_for(p) {
            return;
        }
        self.ai_rescore(p);
        // one station after the other, so that the missions changed by one count for the next
        for &s in stations {
            self.ai_note_runs(p, &[s]);
            self.ai_list(p, &[s], REACH_BOUGHT);
            self.ai_update_missions(p, Some(self.place_of(s)));
        }
    }

    /// One step of the connection in hand: whether
    /// it was built, None while it waits for money, 180 s at most.
    fn ai_build(&mut self, p: usize) -> Option<bool> {
        let (since, c) = self.players[p].ai_state.pending.clone()?;
        let built = self.ai_try(p, &c);
        if built.is_none() && self.ticks <= since + 720 {
            return None;
        }
        // ours: a rival with no train, or too poor for any line (in the red with one losing
        // train), would stand for good, so it borrows for the next one
        let poor = self.players[p].cash < TRACK_CAP || !self.trains.iter().any(|t| t.owner == p);
        let rest = self.ticks + 4;
        let ours = self.ours_for(p);
        let s = &mut self.players[p].ai_state;
        s.debt |= ours && built.is_none() && poor;
        (s.pending, s.short, s.rest, s.dropped) = (None, None, rest, built != Some(true));
        Some(built == Some(true))
    }

    /// Connection `c` is priced by building it: the line, new platforms and the straight track of a
    /// new depot, but neither its building nor the track that joins a platform to the line. Above
    /// the limit it is dropped and the price remembered; above the cash a share is sold on each
    /// turn, and with the money there it is planned anew on the next.
    fn ai_try(&mut self, p: usize, c: &Candidate) -> Option<bool> {
        if let Some(price) = self.players[p].ai_state.short {
            if self.players[p].ai_state.debt || self.players[p].cash >= price {
                self.players[p].ai_state.short = None;
            } else {
                self.ai_sell_for(p);
            }
            return None;
        }
        let (cash, cap) = (self.players[p].cash, self.ai_cap(p));
        let mut hopeless = true;
        let map = self.ai_map();
        if self.players[p].ai_state.failed_on != map {
            self.players[p].ai_state.failed.clear();
            self.players[p].ai_state.failed_on = map;
        }
        let mut ends = None;
        // ours: the third try is for a new place only, and leaves from a new depot beside the station
        let more = self.ours_for(p) && self.ai_station_at(p, c.to).is_none() && !self.ai_crowded(c.from);
        for side in 0..if more { 3 } else { 2 } {
            let tried = (c.station, c.from, c.to, side);
            // (ours never saves up for a line that cannot be laid)
            let asked = if self.ours_for(p) { i64::MAX } else { cash };
            if let Some(&(e, had)) = self.players[p].ai_state.failed.get(&tried)
                && asked >= had
            {
                ends = e;
                continue;
            }
            if side == 1 && ends.is_none() {
                continue;
            }
            crate::tally::count(|w| w.tries += 1);
            let snapshot = (self.net.clone(), self.trains.clone(), self.players[p].clone(), self.blocks.clone());
            crate::earthworks::begin(&mut self.world);
            let dirty = self.terrain_dirty;
            let laid = std::mem::take(&mut self.laid);
            let heard = self.towns.as_ref().map_or(0, |t| t.heard());
            self.players[p].cash = RICH;
            let r = self.ai_line(p, c, side, &mut ends, asked);
            let spent = RICH - self.players[p].cash;
            let price = r.as_ref().map_or(0, |r| r.1);
            let fits = r.is_ok() && price <= cap && (self.players[p].ai_state.debt || price <= cash);
            crate::earthworks::end(&mut self.world, !fits);
            let new_track = std::mem::replace(&mut self.laid, laid);
            if fits {
                self.laid.extend(new_track);
                self.players[p].cash = cash - spent;
                for s in snapshot.0.stations.len()..self.net.stations.len() {
                    self.station_added(s);
                }
                return Some(true);
            }
            // the ground is as it was: nothing for the renderer to redraw, nor for the cities to see
            self.terrain_dirty = dirty;
            if let Some(t) = &mut self.towns {
                t.forget(heard);
            }
            hopeless &= r.is_err();
            (self.net, self.trains, self.players[p], self.blocks) = snapshot;
            let (ours, clever) = (self.ours_for(p), self.clever_for(p));
            let s = &mut self.players[p].ai_state;
            if r.is_err() {
                s.failed.insert(tried, (ends, asked));
                continue;
            }
            if price <= cap && !clever && (cash < TRACK_CAP || !ours) {
                s.short = Some(price);
                self.ai_sell_for(p);
                return None;
            }
            s.over = Some(s.over.map_or(price, |o| o.min(price)));
            if ours {
                s.dear.retain(|d| (d.0, d.1) != (c.station, c.to));
                s.dear.push((c.station, c.to, price));
            }
            break;
        }
        if hopeless && self.ours_for(p) {
            // (a smart one looks again sooner, above all while it has nothing else)
            let years = match self.clever_for(p) {
                true if self.trains.iter().any(|t| t.owner == p) => 10,
                true => 2,
                false => GIVE_UP / 192,
            };
            let until = self.ticks + years * 192;
            self.players[p].ai_state.gave_up.push((c.station, c.to, until));
        }
        Some(false)
    }

    /// One number for all that decides whether a line can be laid: the track, the stations, the
    /// year and the places with their size, which a depot keeps off by; money does not count.
    fn ai_map(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        self.calendar.year.hash(&mut h);
        self.net.pieces.iter().for_each(|p| (p.a, p.b, p.owner, p.curve.length.to_bits()).hash(&mut h));
        self.net.stations.iter().for_each(|s| (s.piece, s.owner, s.size, &s.extra).hash(&mut h));
        self.producers.iter().for_each(|p| p.level.hash(&mut h));
        h.finish()
    }

    /// One share sold towards a job too dear for the cash: not while its own
    /// stake is still small and its trains are young or earned well in 24 months. The smallest
    /// stake in another railroad goes first, its own when it has no other.
    fn ai_sell_for(&mut self, p: usize) {
        if self.players[p].ai_state.debt {
            return;
        }
        // (the rounding mostly lets it sell with exactly that stake, as in the original)
        let stake = self.companies[p].held[p] as f32 / crate::stocks::SHARES as f32;
        let small = self.ai_own_stake(p) - 0.1;
        let mine: Vec<usize> = (0..self.trains.len()).filter(|&i| self.trains[i].owner == p).collect();
        if stake <= small && !mine.is_empty() {
            let slot = self.calendar.slot();
            let profit: i64 = mine.iter().map(|&i| self.trains[i].stats.last_months(slot, 24)).map(|(r, m)| r - m).sum();
            let well = profit >= self.difficulty as i64 * 50_000 + 25_000;
            if self.calendar.year.saturating_sub(self.calendar.start) <= 4 || ((mine.len() > 2 || self.players[p].cash >= 0) && well) {
                return;
            }
        }
        let pick = (0..self.companies.len())
            .filter(|&c| !self.players[c].out && self.companies[c].held[p] > 0)
            .min_by_key(|&c| (c == p, self.companies[c].held[p]));
        if let Some(c) = pick {
            self.companies[c].cooldown[p] = 0;
            let _ = self.sell_share(c);
        }
    }

    /// Review of the rival's trains. Above Financier a train that was
    /// once fuller than its engine can pull gets the newest one, if that is any faster (1.1; before
    /// it every train did). A train over 5 years old is looked at every 2 years (over 12: every
    /// year), one stuck for long at once: replaced when its upkeep of 24 months passes its price or
    /// at 20 years, by the newest engine if that is faster, else by another of its kind (1.1); sold
    /// when it earns less than its upkeep and less than twice its price while others run.
    fn ai_fleet(&mut self, p: usize) {
        if self.clever_for(p) {
            return self.ai_fleet_well(p);
        }
        let Some(newest) = self.usual_rival_engine(p) else { return };
        let slot = self.calendar.slot();
        let mine: Vec<usize> = self.trains_in_order().into_iter().filter(|&i| self.trains[i].owner == p).collect();
        if self.difficulty > 2 {
            let name = self.world.engines[newest].name.clone();
            let mut gained = false;
            for &i in &mine {
                let asks = self.trains[i].engine.name != name && std::mem::take(&mut self.trains[i].full);
                if !asks || !self.ai_faster(i, newest) {
                    continue;
                }
                gained = true;
                self.ai_change_engine(p, i, newest);
            }
            // the review then waits for the next turn (of 1.1)
            if gained {
                return;
            }
        }
        // the list is emptied whatever comes of it, but nothing more is done in the
        // tick of a sale
        let mut list: Vec<usize> = mine.iter().copied().filter(|&i| std::mem::take(&mut self.trains[i].review)).collect();
        // asked again here: by now a train may be as old as at its last review, when it had another engine
        list.retain(|&i| self.trains[i].review_due(self.calendar.turns));
        for &i in &list {
            self.trains[i].reviewed = self.calendar.months(self.trains[i].counter);
        }
        for i in list {
            let t = &self.trains[i];
            let (revenue, upkeep) = t.stats.last_months(slot, 24);
            let price = self.train_value(t);
            if revenue < upkeep && mine.len() > 1 && revenue < 2 * price {
                let _ = self.sell_train(i);
                break;
            }
            if upkeep > price || t.reviewed >= 240 {
                let same = self.world.engines.iter().position(|e| e.name == t.engine.name);
                let e = same.filter(|_| !self.ai_faster(i, newest)).unwrap_or(newest);
                self.ai_change_engine(p, i, e);
            }
        }
    }

    /// The engine rival `p` takes that goes by the original's rules: the newest, or as the rules want it.
    fn usual_rival_engine(&self, p: usize) -> Option<usize> {
        match self.rules.choice {
            crate::rules::BEST | crate::rules::NEWEST => self.newest_engine(true),
            _ => self.engines_to_choose(p).into_iter().next(),
        }
    }

    /// Engine `e` for train `i` (`ai_change_engine`), whether the cash is there or not.
    fn ai_change_engine(&mut self, p: usize, i: usize, e: usize) {
        let cash = std::mem::replace(&mut self.players[p].cash, RICH);
        let _ = self.upgrade_train(i, e);
        self.players[p].cash -= RICH - cash;
    }

    /// Whether train `i`, a year old at least, would climb faster with engine `e` (of
    /// 1.1): with the heaviest of the consists on its list, four of its heaviest cars at least.
    fn ai_faster(&self, i: usize, e: usize) -> bool {
        let t = &self.trains[i];
        let weight = |g: &usize| crate::economy::CAR_LOAD[self.world.goods[*g].class.min(4) as usize];
        let consist = t.plan.iter().map(|s| s.cars.iter().map(weight).sum()).fold(0.0f32, f32::max);
        let car = t.plan.iter().flat_map(|s| s.cars.iter().map(weight)).fold(0.0f32, f32::max);
        let drag = 10.0 * self.uphill(t.owner);
        let power = self.patent_mod(t.owner, crate::events::LOCO_POWER);
        let speed = |e, age| crate::train::engine_speed_with(e, age, consist.max(4.0 * car), drag, power);
        self.calendar.months(t.counter) > 11 && speed(&self.world.engines[e], 0) > speed(&t.engine, t.counter)
    }

    fn stations_of(&self, p: usize) -> Vec<usize> {
        (0..self.net.stations.len()).filter(|&s| self.net.stations[s].owner == p).collect()
    }

    fn trains_at(&self, s: usize) -> usize {
        self.trains.iter().filter(|t| t.stops.contains(&s)).count()
    }

    /// Length of the rival's list of trains. A train sold leaves a hole in it, which the
    /// next one bought fills; only the last one's place goes with it.
    fn ai_train_places(&self, p: usize) -> usize {
        let mine = self.trains.iter().filter(|t| t.owner == p);
        mine.clone().map(|t| t.slot + 1).max().unwrap_or(0).max(mine.count())
    }

    /// Job 1 (of 1.1): at least 2 stations and a list of trains no longer than
    /// stations − 2. A station asks for a train when 4 loads or more of some freight wait there
    /// that none of those calling takes: it is not on their list for that stop, nor wanted where
    /// they go next. When every station asks there is no such job; otherwise the one whose best
    /// connection scores highest gets a train straight to its partner, for five times that score.
    /// Two stations that one of its trains calls at already are no such connection (of 1.1; without
    /// it train after train went to the best pair and they all stood in a jam).
    fn ai_train_wanted(&mut self, p: usize) -> Option<(i64, usize, usize)> {
        let mine = self.stations_of(p);
        let trains: Vec<&crate::train::Train> = self.trains.iter().filter(|t| t.owner == p).collect();
        if mine.len() < 2 || self.enough_trains(p) || (!trains.is_empty() && self.ai_train_places(p) + 2 > mine.len()) {
            return None;
        }
        let taken = |s: usize, g: usize| {
            trains.iter().any(|t| {
                (0..t.stops.len()).filter(|&k| t.stops[k] == s).any(|k| {
                    let next = t.stops[(k + 1) % t.stops.len()];
                    t.plan.get(k).is_some_and(|c| c.cars.contains(&g))
                        || self.station_producers(next).iter().any(|&q| self.producers[q].accepts(g))
                })
            })
        };
        let asks =
            |s: usize| (0..self.world.goods.len()).any(|g| self.world.goods[g].class > 1 && self.ai_waiting(s, g) >= 4.0 && !taken(s, g));
        let open: Vec<usize> = mine.iter().copied().filter(|&s| asks(s)).collect();
        if open.len() == mine.len() {
            return None;
        }
        self.ai_note_runs(p, &mine);
        let w = self.ai_weights();
        let mut best = None;
        for s in open {
            let free: Vec<usize> =
                mine.iter().copied().filter(|o| !self.trains.iter().any(|t| t.stops.contains(&s) && t.stops.contains(o))).collect();
            if let Some((v, _, to)) = self.ai_partner(p, &w, s, false, &free)
                && v > best.map_or(0, |b: (i64, usize, usize)| b.0) as f32
            {
                best = Some((v as i64, s, to));
            }
        }
        best.map(|(v, s, to)| (5 * v, s, to))
    }

    /// Goods waiting at station `s`.
    fn ai_waiting(&self, s: usize, g: usize) -> f32 {
        self.station_producers(s)
            .iter()
            .flat_map(|&q| &self.producers[q].recipes)
            .filter(|r| r.output == Some(g))
            .map(|r| r.stock_out)
            .sum()
    }

    pub(crate) fn station_distance(&self, a: usize, b: usize) -> f32 {
        let (a, b) = (self.station_xyz(a), self.station_xyz(b));
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    /// The runs out of the stations `from` of player `p` are looked at: one between two that
    /// were not joined before is as long from now on as they are apart now.
    fn ai_note_runs(&mut self, p: usize, from: &[usize]) {
        let mine = self.stations_of(p);
        for &a in from {
            let new: Vec<usize> = mine.iter().copied().filter(|&b| b != a && !self.apart.contains_key(&(a, b))).collect();
            if new.is_empty() {
                continue;
            }
            let reach = self.net.reach(a);
            for b in new.into_iter().filter(|&b| self.net.reaches(&reach, b)) {
                self.apart.insert((a, b), self.station_distance(a, b));
            }
        }
    }

    /// Length of the run from station `a` to `b`, as the rivals know it.
    fn ai_run_long(&self, a: usize, b: usize) -> f32 {
        self.apart.get(&(a, b)).copied().unwrap_or_else(|| self.station_distance(a, b))
    }

    /// What becomes of `good` on a run from station `a` to `b`. The original looks at a railroad's
    /// stations in their order and does not forget from one to the next what they make, so it is the
    /// first of `among` up to `b`, connected with `a`, that makes anything of it: `b` may only use it up.
    fn ai_made(&self, a: usize, b: usize, good: usize, among: &[usize]) -> Vec<usize> {
        let made = |s: usize| -> Vec<usize> {
            let there = self.station_producers(s);
            let of = there.iter().flat_map(|&q| &self.producers[q].recipes).filter(|r| r.input == Some(good));
            of.filter_map(|r| r.output).collect()
        };
        if self.ours_for(self.net.stations[a].owner) {
            return made(b);
        }
        let place = |s: usize| self.net.stations[s].slot;
        let mut first: Vec<usize> = among.iter().copied().filter(|&s| s != a && s != b && place(s) < place(b)).collect();
        first.sort_by_key(|&s| place(s));
        first.push(b);
        let first = first.into_iter().find_map(|s| made(s).first().copied().filter(|_| s == b || self.net.route(a, s).is_some()));
        first.into_iter().collect()
    }

    /// Score of running from station `a` to `b`: the dearest good waiting at `a`
    /// that `b` takes (or the mean of it and what `b` makes of it, if dearer; before 1.1 that
    /// alone), × the distance factor; and what the missions add to one above 0.
    fn ai_run_score(&self, p: usize, w: &[f32], a: usize, b: usize, among: &[usize]) -> (f32, f32) {
        let there = self.station_producers(b);
        // (the smarter rivals know that a city has shrunk)
        let takes = |q: usize, g: usize| if crate::ways::smart() { self.producers[q].accepts(g) } else { self.producers[q].took(g) };
        let f = distance_factor(self.ai_run_long(a, b));
        let mut best = 0.0f32;
        for g in 0..w.len() {
            if self.ai_waiting(a, g) <= 0.0 || !there.iter().any(|&q| takes(q, g)) {
                continue;
            }
            let v = self.ai_made(a, b, g, among).into_iter().map(|o| (w[o] * 0.001 + w[g] * 0.001) * 0.5).fold(w[g] * 0.001, f32::max);
            best = best.max(v * f);
        }
        if best <= 0.0 {
            return (0.0, 0.0);
        }
        let (at, mut bonus) = (self.place_of(b), 0.0f32);
        for m in self.players[p].ai_state.missions.iter().filter(|m| !m.done && m.places.contains(&at)) {
            let v = m.weight * 0.001;
            bonus = bonus.max(v);
            if self.ai_waiting(a, m.good) > 0.0 && there.iter().any(|&q| takes(q, m.good)) {
                bonus += v;
            }
        }
        (best, bonus)
    }

    /// The best station of `among` connected with `s` for a train of `s`, missions counted in:
    /// where it goes to, or with `into` where it comes from. (score, missions' part, station)
    fn ai_partner(&self, p: usize, w: &[f32], s: usize, into: bool, among: &[usize]) -> Option<(f32, f32, usize)> {
        let mine = self.stations_of(p);
        let mut best: Option<(f32, f32, usize)> = None;
        for &o in among.iter().filter(|&&o| o != s) {
            let (v, more) = if into { self.ai_run_score(p, w, o, s, &mine) } else { self.ai_run_score(p, w, s, o, among) };
            if v + more > best.map_or(0.0, |b| b.0 + b.1) && self.net.route(s, o).is_some() {
                best = Some((v, more, o));
            }
        }
        best
    }

    /// Worth of a run from station `a` to `b`: the price of up to 5 carloads of what
    /// waits there, the dearest goods first, whether they are taken at `b` or not (ours: only those).
    fn ai_run_worth(&self, w: &[f32], a: usize, b: usize) -> f32 {
        let there = self.station_producers(b);
        let taken = |g: usize| !self.ours_for(self.net.stations[a].owner) || there.iter().any(|&q| self.producers[q].accepts(g));
        let mut goods: Vec<(f32, f32)> =
            (0..w.len()).filter(|&g| taken(g)).map(|g| (w[g], self.ai_waiting(a, g))).filter(|x| x.1 > 0.0).collect();
        goods.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (mut left, mut sum) = (5.0f32, 0.0);
        for (price, waiting) in goods {
            let n = waiting.ceil().min(left);
            sum += price * n;
            left -= n;
        }
        sum
    }

    /// Worth of a round through `stops` per unit of time (10, and 0.002 for each unit of
    /// distance over 2000), less `fine`.
    fn ai_round_worth(&self, w: &[f32], stops: &[usize], fine: f32) -> f32 {
        let (mut worth, mut time) = (-fine, 0.0);
        for (k, &a) in stops.iter().enumerate() {
            let b = stops[(k + 1) % stops.len()];
            worth += self.ai_run_worth(w, a, b);
            time += run_time(self.ai_run_long(a, b));
        }
        worth / time
    }

    /// A train for station `s`: a new one to `partner`, or, for
    /// a station just built, one with its best partner, or below Mogul the station added to a
    /// train that already runs, when three rounds' gain of a new train does not cover its price.
    fn ai_add_train(&mut self, p: usize, s: usize, partner: Option<usize>) -> Result<()> {
        let mine = self.stations_of(p);
        let mut known = None;
        if partner.is_none() {
            self.ai_note_runs(p, &mine);
            // (whatever comes of it, it looks at the places where its trains call anew)
            let called: Vec<usize> =
                self.trains.iter().filter(|t| t.owner == p).flat_map(|t| &t.stops).map(|&x| self.place_of(x)).collect();
            known = Some(self.ai_known(&called, false));
            if self.trains_at(s) > 0 {
                return Ok(());
            }
        }
        let w = self.ai_weights();
        let (from, to) = match (partner, self.ai_partner(p, &w, s, true, &mine)) {
            // the pair its choice fell on a turn ago: what waited then counts, another train may have
            // taken it since
            (Some(o), _) => (s, o),
            (None, Some((.., o))) => (o, s),
            (None, None) => (s, self.ai_partner(p, &w, s, false, &mine).ok_or_else(|| anyhow::anyhow!("nothing to carry"))?.2),
        };
        // (the runs are scored before the missions of this one are ticked off)
        let longer = known
            .filter(|_| self.difficulty <= 2)
            .and_then(|k| self.ai_train_for(p, &k, s))
            .filter(|&i| self.ours_for(p) || self.ai_may_join(i, s))
            .and_then(|i| Some((i, self.ai_detour(p, &w, i, s)?)));
        self.ai_reached(p, from, to);
        // the pair by its one way, the way it was found
        let new = self.ai_run_worth(&w, from, to) / run_time(self.ai_run_long(from, to));
        // (ours: with nothing left to carry there by now it buys none)
        if new == 0.0 && self.ours_for(p) {
            return Ok(());
        }
        anyhow::ensure!(!self.enough_trains(p), "It has trains enough");
        let e = self.usual_rival_engine(p).ok_or_else(|| anyhow::anyhow!("No engines on sale"))?;
        let price = self.train_price(&self.world.engines[e]);
        if let Some((i, stops)) = longer {
            // (the running train by its whole round)
            let old = self.ai_round_worth(&w, &self.ai_round(i), 0.0);
            let mut seen = stops.clone();
            seen.push(s);
            seen.sort_unstable();
            seen.dedup();
            let works = seen.iter().filter(|&&x| !matches!(self.net.stations[x].serves, Serves::City(_))).count();
            let fine = works.saturating_sub(1) as f32 * 100_000.0 + seen.len().saturating_sub(3) as f32 * 50_000.0;
            let both = self.ai_round_worth(&w, &stops, fine);
            if both > 0.0 && 3.0 * both > 3.0 * (old + new) - price as f32 {
                return self.ai_lengthen(i, &stops);
            }
        }
        let stops = [from, to];
        let cash = self.players[p].cash;
        // neither the rival nor the command asks whether the cash is there: it may go negative
        self.players[p].cash = RICH;
        let r = self.buy_train_plan(e, &stops, &no_cars(&stops));
        self.players[p].cash -= RICH - cash;
        // where its missions stand is looked over at once (1.1)
        self.players[p].ai_state.look = true;
        r.map(|_| ())
    }

    /// A train is meant to run between stations `a` and `b`: the
    /// missions for one of the two places are done, when the other one makes their good.
    fn ai_reached(&mut self, p: usize, a: usize, b: usize) {
        let (a, b) = (self.place_of(a), self.place_of(b));
        let now = self.ours_for(p).then(|| self.ai_scale());
        let mut missions = std::mem::take(&mut self.players[p].ai_state.missions);
        for m in missions.iter_mut().filter(|m| !m.offer) {
            let from = if m.target == Some(b) { a } else { b };
            let makes = now.as_ref().map_or_else(|| self.known[0].cards.get(from).map_or(0, |c| c[0]), |s| s.makes[from]);
            if (m.target == Some(a) || m.target == Some(b)) && makes >> m.good & 1 == 1 {
                m.done = true;
                self.players[p].ai_state.look = true;
            }
        }
        self.players[p].ai_state.missions = missions;
    }

    /// The train whose stations trade best with `s`. A good one of their cities works up counts for
    /// what is made from it, less 1000, when that is more than the good itself brings.
    fn ai_train_for(&self, p: usize, card: &Scale, s: usize) -> Option<usize> {
        let here = self.place_of(s);
        let mut best: Option<(f32, usize)> = None;
        for i in self.trains_in_order().into_iter().filter(|&i| self.trains[i].owner == p) {
            let mut stops = self.trains[i].stops.clone();
            stops.sort_unstable();
            stops.dedup();
            let all = |of: &[u64]| stops.iter().fold(0, |m, &x| m | of[self.place_of(x)]);
            let (out, into) = (card.makes[here] & all(&card.takes), card.takes[here] & all(&card.makes));
            let works = card.works[here] | all(&card.works);
            let near = stops.iter().map(|&x| self.station_distance(x, s)).fold(f32::MAX, f32::min);
            let mut v = 0.0;
            for (g, &w1) in card.w.iter().enumerate() {
                let mut worth = ((out >> g & 1) + (into >> g & 1)) as f32 * w1 * 0.001;
                if worth > 0.0 && works >> g & 1 == 1 {
                    worth = self.made_from(g).map_or(worth, |made| worth.max(card.w[made] * 0.001 - 1.0));
                }
                v += worth * distance_factor(near);
            }
            if stops.len() > 4 {
                v *= 1.0 / stops.len() as f32;
            }
            if best.is_none_or(|b| v > b.0) {
                best = Some((v, i));
            }
        }
        best.map(|b| b.1)
    }

    /// What is made from `good`: by the last row of the list of who makes what.
    fn made_from(&self, good: usize) -> Option<usize> {
        self.makers.iter().rev().find(|m| m.0 == Some(good) && self.car_price(m.1) > 0).map(|m| m.1)
    }

    /// Whether the original finds station `s` in what it takes for the stations of train `i`: it marks the numbers of the entries of the round, whose first stop is
    /// there again at the end, not the stations' own. So a train of two stops takes in only the
    /// first three stations of its railroad, and then two more for each one it took in.
    fn ai_may_join(&self, i: usize, s: usize) -> bool {
        self.net.stations[s].slot % 32 < self.trains[i].round().len()
    }

    /// The stops of train `i` as the original's rivals read them: from its plan, not from its orders. A plan
    /// made anew at a stop has some of them twice (`Train::round`), and a longer route is made from all of it.
    fn ai_round(&self, i: usize) -> Vec<usize> {
        if self.ours_for(self.trains[i].owner) {
            return self.trains[i].stops.clone();
        }
        let mut round = self.trains[i].round();
        if round.first() == round.last() {
            round.pop();
        }
        round
    }

    /// Stops of train `i` with a visit to `s` and back put in where it first comes to the partner of
    /// `s`: the best of the runs from `s` to its stations and of the best one there is
    /// to `s`. By the same mistake as above that one may come from a station the train does not
    /// visit: then its stops stay as they are. From one too far down the list it does
    /// not count, and the next best is not looked for.
    fn ai_detour(&self, p: usize, w: &[f32], i: usize, s: usize) -> Option<Vec<usize>> {
        let mine = self.stations_of(p);
        let mut stops = self.ai_round(i);
        let mut near = stops.clone();
        near.sort_by_key(|&x| self.net.stations[x].slot);
        near.dedup();
        let sum = |(v, more): (f32, f32)| v + more;
        let mut best: Option<(f32, usize)> = None;
        for &x in near.iter().filter(|&&x| self.net.route(s, x).is_some()) {
            let v = sum(self.ai_run_score(p, w, s, x, &mine));
            if best.is_none_or(|b| v > b.0) {
                best = Some((v, x));
            }
        }
        let from = if self.ours_for(p) { near } else { self.stations_of(p) };
        let into = self.ai_partner(p, w, s, true, &from).filter(|x| self.ours_for(p) || self.ai_may_join(i, x.2));
        let into = into.filter(|&(v, more, _)| best.is_none_or(|b| v + more > b.0));
        let back = into.map(|b| b.2).or(best.map(|b| b.1))?;
        if let Some(at) = stops.iter().position(|&x| x == back) {
            stops.splice(at + 1..at + 1, [s, back]);
            if stops.len() > 2 && stops.first() == stops.last() {
                stops.pop();
            }
        }
        // ours: one no train could run as a whole is not considered (a train is bought instead)
        (stops.len() < crate::train::MAX_STOPS && self.net.finds_loop(&stops)).then_some(stops)
    }

    /// Job 2: while it has a Depot, the Depot or Station with the most trains
    /// over its size (1, 2), the first on a tie, when the upgrade costs under half the cash:
    /// score trunc((trains − size)·156/3), at most 156.
    fn ai_upgrade_wanted(&self, p: usize) -> Option<(i64, usize)> {
        let size = |s: usize| self.net.stations[s].size;
        let mine: Vec<usize> =
            self.stations_of(p).into_iter().filter(|&s| matches!(self.net.stations[s].serves, Serves::City(_))).collect();
        if !mine.iter().any(|&s| size(s) < 2) {
            return None;
        }
        let gain = |s: usize| self.trains_at(s) as i64 - size(s) as i64;
        let next = |s: usize| self.world.depots.sized(size(s) + 1);
        let s = mine.into_iter().filter(|&s| next(s).is_some()).rev().max_by_key(|&s| gain(s))?;
        let cost = self.station_cost(p, next(s)?.build_cost);
        let score = (gain(s) * 52).min(156);
        (cost < self.players[p].cash / 2 && score > 0).then_some((score, s))
    }

    /// AI good weights: the quote of one carload; in
    /// the first 4 years Mail and Passengers lean to 59 000 / 60 000 (1.1; 39 000 / 40 000 before)
    /// by (1 − 0.2·years).
    fn ai_weights(&self) -> Vec<f32> {
        let years = self.calendar.year.saturating_sub(self.calendar.start) as f32;
        (0..self.world.goods.len())
            .map(|g| {
                let good = &self.world.goods[g];
                let mut w = self.car_price(g) as f32;
                if good.class <= 1 && years < 4.0 {
                    let f = if good.class == 0 { 59_000.0 } else { 60_000.0 };
                    w += ((f - w) * (1.0 - 0.2 * years)).trunc();
                }
                w
            })
            .collect()
    }

    /// Value of a connection from place `a` to place `b` for player `p`: the best good of w·0.001 per direction it can go, ×3 for one that the city
    /// at `b` works up, ×0.2 for Mail/Passengers after 3 years, × the distance factor; less the
    /// human's hold on it.
    fn route_value(&self, p: usize, s: &Scale, a: usize, b: usize) -> f32 {
        let late = self.calendar.year.saturating_sub(self.calendar.start) > 3;
        let fd = distance_factor(self.place_distance(a, b));
        let (there, back) = s.ways(a, b);
        let worked = self.known[usize::from(self.ours_for(p))].worked.get(&(a, b)).copied().unwrap_or_else(|| s.worked_up(a, b));
        let mut best = 0.0f32;
        for (g, w) in s.w.iter().enumerate() {
            let dirs = (there >> g & 1) + (back >> g & 1);
            if dirs == 0 {
                continue;
            }
            let mut v = dirs as f32 * w * 0.001;
            if worked >> g & 1 == 1 {
                v *= 3.0;
            }
            if late && self.world.goods[g].class <= 1 {
                v *= 0.2;
            }
            best = best.max(v * fd);
        }
        (best - self.human_hold(p, s, a, b, best)).max(0.0)
    }

    /// What the human's nearest station takes off a connection worth `value`: all of it when
    /// it stands at `b` and the rival keeps clear; otherwise, up to Financier, half of it
    /// within 1000, falling with the square of the distance to nothing at 8000; up to
    /// Investor also 0.4 × how far the line heads towards that station.
    fn human_hold(&self, p: usize, s: &Scale, a: usize, b: usize, value: f32) -> f32 {
        if value < 1.0 {
            return 0.0;
        }
        let pos = |q: usize| self.producers[q].pos;
        let near = s.human.iter().map(|&q| (apart2(pos(q), pos(b)), q)).min_by(|x, y| x.0.total_cmp(&y.0));
        let Some((d2, q)) = near else { return 0.0 };
        if d2 == 0.0 && self.players[p].ai_state.avoid {
            return value;
        }
        if self.difficulty > 2 {
            return 0.0;
        }
        let mut hold = if d2 < 1e6 {
            value * 0.5
        } else if d2 < 6.4e7 {
            (1.0 - (d2 - 1e6) * (1.0 / 6.3e7)) * 0.5 * value
        } else {
            0.0
        };
        if self.difficulty < 2 {
            let from = |q: usize| [0, 1, 2].map(|k| pos(q)[k] - pos(a)[k]);
            let dot = |u: [f32; 3], v: [f32; 3]| u[2] * v[2] + u[1] * v[1] + u[0] * v[0];
            let (h, t) = (from(q), from(b));
            if dot(h, t) > 0.0 {
                hold += dot(unit(h), unit(t)) * 0.4 * value;
            }
        }
        hold
    }

    /// The producer a station stands for: its city, or the industry of an annex.
    pub(crate) fn place_of(&self, s: usize) -> usize {
        match self.net.stations[s].serves {
            Serves::City(c) => c,
            Serves::Industry(i) => self.world.cities.len() + i,
        }
    }

    /// Both ends of a station's first platform.
    fn ai_ends(&self, s: usize) -> [End; 2] {
        let q = self.net.stations[s].piece;
        let k = &self.net.pieces[q];
        [(k.a, wrap(k.curve.heading(0.0) + std::f32::consts::PI)), (k.b, k.curve.heading(1.0))].map(|(node, out)| End {
            node,
            out,
            links: self.net.nodes[node].pieces.len() - 1,
        })
    }

    /// Build connection `c`. With no station at the aim yet a depot goes where a
    /// line from the nearer end would meet it. Of the four pairs of ends the one that turns
    /// least is taken, if it does so by less than 234 degrees. When no line can be
    /// laid there and the depot is new, a second try (`side` 1) leaves from the other end;
    /// `ends` keeps the choice of the first. Ours: a third one leaves from a new depot beside the
    /// station. Returns the station reached and the price: the line, new platforms and the straight
    /// track of a new depot, not its building nor what joins a platform to the line. Whether it
    /// can be laid is asked only of a line that costs no more than `cash`.
    fn ai_line(
        &mut self,
        p: usize,
        c: &Candidate,
        side: usize,
        ends: &mut Option<(bool, bool, [f32; 2])>,
        cash: i64,
    ) -> Result<(usize, i64)> {
        let booked = self.players[p].ledger.len();
        // all of it is planned and priced on the ground as it is...
        self.held = Some(Vec::new());
        let planned = self.ai_line_ends(p, c, side, ends, cash);
        let line = self.net.pieces.len();
        let laid = planned.as_ref().map_or(Ok(0), |&(_, _, start, end)| self.lay_line(start.0, end.0, cash));
        let mut held = self.held.take().unwrap_or_default();
        let (s, new, start, end) = planned?;
        // (paid piece by piece in equal shares of whole dollars, while prices are whole thousands)
        let paid = -self.players[p].ledger[booked..].iter().filter(|l| l.0 == "Track").map(|l| l.1).sum::<i64>();
        let price = (paid + 999) / 1000 * 1000;
        laid?;
        // ...which then takes the shape of a new platform at the start, the line and the one at its
        // end, in this order
        held.sort_by_key(|&q| if q == end.1 { 2 } else { (q >= line) as usize });
        held.into_iter().for_each(|q| self.conform_piece(q));
        let long = self.net.pieces[line..].iter().map(|p| p.curve.length).sum();
        self.ai_join(s, start.0, start.1, long);
        self.ai_join(new, end.0, end.1, long);
        ensure!(self.net.route(s, new).is_some(), "trains cannot run there");
        Ok((new, price))
    }

    /// What is new at both ends of the line: the stations and the end of a platform at each, with
    /// that platform.
    #[allow(clippy::type_complexity)]
    fn ai_line_ends(
        &mut self,
        p: usize,
        c: &Candidate,
        side: usize,
        ends: &mut Option<(bool, bool, [f32; 2])>,
        cash: i64,
    ) -> Result<(usize, usize, (NodeId, usize), (NodeId, usize))> {
        const MOST: f32 = 234.0;
        let aim = self.producers[c.to].pos;
        let there = self.ai_station_at(p, c.to);
        let s = if side == 2 {
            let a = self.producers[c.from].pos;
            self.ai_depot((aim, (a[1] - aim[1]).atan2(a[0] - aim[0])), c.from, cash)?.1
        } else {
            c.station
        };
        ensure!(std::iter::once(s).chain(there).all(|o| self.net.takes_track(o)), "station is full");
        let xy = |g: &Self, n: NodeId| [g.net.nodes[n].pos[0], g.net.nodes[n].pos[1]];
        let ahead = |g: &Self, n: NodeId| (g.net.nodes[n].pos, g.net.nodes[n].out);
        let (start, end, new) = if side == 1 {
            let Some((b, e, first)) = ends.take() else { bail!("no second try") };
            let start = self.ai_start(s, !b, first)?;
            let (track, o) = self.ai_depot(ahead(self, start.0), c.to, cash)?;
            let from = End { node: start.0, out: self.net.nodes[start.0].out, links: 0 };
            ensure!(self.ai_bend(from, track[e as usize]) <= MOST, "turns too much");
            (start, (track[e as usize].node, self.net.stations[o].piece), o)
        } else {
            *ends = None;
            let own = self.ai_ends(s);
            // (the height decides where both ends lie as far away)
            let far = |e: &End| {
                let q = self.net.nodes[e.node].pos;
                let [x, y, z] = std::array::from_fn(|k| aim[k] - q[k]);
                x * x + y * y + z * z
            };
            let near = (far(&own[1]) < far(&own[0])) as usize;
            let (track, o) = match there {
                Some(o) => (self.ai_ends(o), o),
                None => self.ai_depot(ahead(self, own[near].node), c.to, cash)?,
            };
            let mut best = None;
            for (b, e) in [(false, false), (true, false), (false, true), (true, true)] {
                let turned = self.ai_bend(own[b as usize], track[e as usize]);
                if turned < best.map_or(MOST, |(t, ..): (f32, bool, bool)| t) {
                    best = Some((turned, b, e));
                }
            }
            let Some((_, b, e)) = best else { bail!("turns too much") };
            let far_end = track[e as usize].node;
            let start = self.ai_start(s, b, xy(self, far_end))?;
            if there.is_none() {
                *ends = Some((b, e, xy(self, far_end)));
                (start, (far_end, self.net.stations[o].piece), o)
            } else {
                (start, self.ai_start(o, e, xy(self, start.0))?, o)
            }
        };
        Ok((s, new, start, end))
    }

    /// How far a piece between two track ends turns, degrees, a fifth more for
    /// each end that has track going on from it; out of the question with two there, or a third
    /// of a circle off the straight way at either end.
    fn ai_bend(&self, a: End, b: End) -> f32 {
        let (na, nb) = (&self.net.nodes[a.node], &self.net.nodes[b.node]);
        let (h0, h1) = (a.out, wrap(b.out + std::f32::consts::PI));
        let chord = wrap((nb.pos[1] - na.pos[1]).atan2(nb.pos[0] - na.pos[0]));
        let most = 120f32.to_radians();
        if a.links.max(b.links) >= 2 || crate::network::turn(h0, chord) > most || crate::network::turn(h1, chord) > most {
            return 999.0;
        }
        let Some(c) = crate::network::Curve::new(na.pos, h0, nb.pos, h1) else { return 999.0 };
        let mid = c.heading(0.5);
        (crate::network::turn(mid, h0) + crate::network::turn(mid, h1)).to_degrees() * [1.0, 1.2][a.links] * [1.0, 1.2][b.links]
    }

    /// Where a line leaves station `s`: the end of its track while
    /// nothing is joined to its platforms, else that of a new one beside them, on the side of the
    /// line already there that the aim is on, as long as the first one and 97.5 from the outermost
    /// (the original's may come to lie on another one). None where 3 lines meet that end already,
    /// nor with its `b` end on the shore. Returns the platform too.
    fn ai_start(&mut self, s: usize, b_end: bool, aim: [f32; 2]) -> Result<(NodeId, usize)> {
        let end = self.ai_ends(s)[b_end as usize].node;
        let tracks = self.net.station_tracks(s);
        let joined =
            |b: bool| tracks.iter().map(|&q| self.net.nodes[self.ai_platform_ends(s, q)[b as usize]].pieces.len() - 1).sum::<usize>();
        ensure!(joined(b_end) < 3, "no room at that end");
        if joined(false) + joined(true) == 0 {
            return Ok((end, tracks[0]));
        }
        ensure!(self.net.takes_track(s), "station is full");
        // to the last digit by the building's own angle
        let turned = self.net.stations[s].turned.unwrap_or_else(|| self.net.building_turned(tracks[0], self.net.stations[s].flip)) as f64;
        let left = [turned.cos() as f32, turned.sin() as f32].map(|x| if self.net.stations[s].flip { x } else { -x });
        let e = self.net.nodes[end].pos;
        let unit = |v: [f32; 2]| {
            let l = v[0].hypot(v[1]).max(1e-6);
            [v[0] / l, v[1] / l]
        };
        // which side of the line already there the aim lies on; on the left where that leads there too
        let to = unit([aim[0] - e[0], aim[1] - e[1]]);
        let line = self.ai_line_to(s, b_end).map_or([0.0; 2], |l| unit([l[0] - e[0], l[1] - e[1]]));
        let side = if (to[0] - line[0]) * left[0] + (to[1] - line[1]) * left[1] < 0.0 { -1.0 } else { 1.0 };
        let off = |q: usize| {
            let x = self.net.pieces[q].curve.point_at(self.net.stop_arc(s, q));
            (x[0] * left[0] + x[1] * left[1]) * side
        };
        let k = &self.net.pieces[tracks.iter().copied().max_by(|&x, &y| off(x).total_cmp(&off(y))).unwrap_or(tracks[0])];
        let ends = [k.a, k.b].map(|n| {
            let e = self.net.nodes[n].pos;
            [e[0] + left[0] * (side * CLEAR), e[1] + left[1] * (side * CLEAR)]
        });
        let h = k.curve.heading(0.0);
        let q = self.ai_platform(ends, [h, h])?;
        Ok((self.ai_platform_ends(s, q)[b_end as usize], q))
    }

    /// Where the line that leaves the platforms of station `s` at that end leads: the far end of its
    /// piece 2000 along.
    fn ai_line_to(&self, s: usize, b_end: bool) -> Option<[f32; 3]> {
        let at =
            self.net.station_tracks(s).into_iter().find_map(|q| self.ai_along(q, self.ai_platform_ends(s, q)[b_end as usize], 2000.0))?.0;
        let k = &self.net.pieces[at.0];
        Some(self.net.nodes[if at.1 { k.b } else { k.a }].pos)
    }

    /// The piece so far along the line out of the end `node` of platform `q`, 9 pieces on at most, walked in that direction, and how much of the way is left on it.
    fn ai_along(&self, q: usize, node: NodeId, mut left: f32) -> Option<((usize, bool), f32)> {
        let mut at = self.net.first_branch((q, self.net.pieces[q].b == node))?;
        for _ in 0..8 {
            let l = self.net.pieces[at.0].curve.length;
            let Some(next) = self.net.first_branch(at).filter(|_| left >= l) else { break };
            (at, left) = (next, left - l);
        }
        Some((at, left))
    }

    /// One piece of track for a platform. Whether it may lie there is not asked, nor what it crosses; ours asks.
    fn ai_platform(&mut self, [a, b]: [[f32; 2]; 2], [ha, hb]: [f32; 2]) -> Result<usize> {
        let [za, zb] = self.ai_platform_heights([a, b])?;
        let q = self.net.pieces.len();
        let (start, to) = ([a[0], a[1], za], Target::Turned(b, zb, hb));
        if self.ours_for(self.actor) {
            self.lay_track_headed(start, ha, to, None)?
        } else {
            self.lay_platform(start, ha, to)?
        };
        ensure!(self.net.pieces.len() == q + 1, "platform in pieces");
        Ok(q)
    }

    /// How high the ends of a platform lie, by the map's own heights and not the ground as it is now:
    /// not with its `b` end within 97.5 of the shore; the other one lies as high as that where it is.
    fn ai_platform_heights(&self, [a, b]: [[f32; 2]; 2]) -> Result<[f32; 2]> {
        ensure!(!self.world.near_shore(b, CLEAR), "platform on the shore");
        let zb = self.world.base_at(b).0;
        Ok([if self.world.near_shore(a, CLEAR) { zb } else { self.world.base_at(a).0 }, zb])
    }

    /// The ends of platform `q` of station `s`, the one on the side of the `a` end of its first
    /// one first.
    fn ai_platform_ends(&self, s: usize, q: usize) -> [NodeId; 2] {
        let (k, h) = (&self.net.pieces[q], self.net.pieces[self.net.stations[s].piece].curve.heading(0.5));
        if (k.curve.heading(0.5) - h).cos() > 0.0 { [k.a, k.b] } else { [k.b, k.a] }
    }

    /// The other platform of station `s` nearest to `node`, the end of platform `q` a new line
    /// `long` leaves from, joins that line 750 along, if no two lines meet its end yet.
    fn ai_join(&mut self, s: usize, node: NodeId, q: usize, long: f32) {
        let at = self.net.nodes[node].pos;
        let far = |&n: &NodeId| {
            let e = self.net.nodes[n].pos;
            (e[0] - at[0]).hypot(e[1] - at[1])
        };
        let others = self.net.station_tracks(s).into_iter().filter(|&o| o != q).flat_map(|o| self.ai_platform_ends(s, o));
        let from = others.min_by(|a, b| far(a).total_cmp(&far(b)));
        let (Some(from), Some(((line, on), out))) = (from, self.ai_along(q, node, long.min(750.0))) else { return };
        if self.net.nodes[from].pieces.len() < 3 {
            // its share of the piece's length is taken for the curve's own parameter, so the place
            // lies nearer than that: the curve is slower near its ends
            let l = &self.net.pieces[line];
            let share = (out / l.curve.length).min(1.0);
            // a line shorter than that is joined where it ends
            let to = match l.curve.arc_at(if on { share } else { 1.0 - share }) {
                s if s < 1.0 => Target::Node(l.a),
                s if s > l.curve.length - 1.0 => Target::Node(l.b),
                s => Target::Piece(line, s),
            };
            let _ = self.lay_joint(from, to);
        }
    }

    /// Train `i` takes up the longer round `stops`. Where no track leads it there all stays as it is:
    /// a rival does not pay for a transfer.
    fn ai_lengthen(&mut self, i: usize, stops: &[usize]) -> Result<()> {
        if self.rerouted(i, stops).is_none() {
            return Ok(());
        }
        self.set_route(i, stops, &no_cars(stops)).map(|_| ())
    }

    /// No depot fits at `top` for station `o`: nearer than 487.5 to it or 97.5 to its track, how much
    /// higher or lower they lie counted in.
    fn ai_spot_taken(&self, o: usize, top: [f32; 3]) -> bool {
        let far = |b: [f32; 3]| (b[0] - top[0]).hypot(b[1] - top[1]).hypot(b[2] - top[2]);
        let nearest = |t: usize| {
            let c = &self.net.pieces[t].curve;
            c.point_at(crate::network::closest_arc(c, [top[0], top[1]]).0)
        };
        far(self.net.station_centre(o)) < 5.0 * CLEAR || self.net.station_tracks(o).iter().any(|&t| far(nearest(t)) < CLEAR)
    }

    /// A depot at place `q` for a line from point `p` heading `h`: 600 and
    /// 100 per level beside its middle, on the side the line comes from, else the other one,
    /// else in front; at two thirds of 1000 units of straight track that point away from a
    /// spot a third of the way ahead of `p`. No more than one station may be there yet, 487.5
    /// from the spot with its track 97.5 away; the shore keeps off by as much, and the straight
    /// track, 97.5 longer at both ends, crosses none and can be laid, or costs more than `cash`.
    /// Returns the near and the far end of the track. Worked out in the original's order: a track of
    /// just 1000 units is where the price goes up a thousand, so the last digit counts.
    fn ai_depot(&mut self, (p, h): ([f32; 3], f32), q: usize, cash: i64) -> Result<([End; 2], usize)> {
        let d = self.producers[q].pos;
        // the way there and its length
        let way = |a: [f32; 2], b: [f32; 2]| {
            let [x, y] = [b[0] - a[0], b[1] - a[1]];
            let long = (x * x + y * y).sqrt();
            let one = if long > 1e-6 { 1.0 / long } else { 0.0 };
            ([one * x, one * y], long)
        };
        let (u, dist) = way([p[0], p[1]], [d[0], d[1]]);
        let ahead = (dist - 1000.0) * (1.0 / 3.0);
        ensure!(ahead >= 0.0, "too close");
        let (sin, cos) = ((h as f64).sin() as f32, (h as f64).cos() as f32);
        let others: Vec<usize> = (0..self.net.stations.len()).filter(|&s| self.place_of(s) == q).collect();
        ensure!(others.len() < 2, "two stations there already");
        let v = [p[0] + cos * ahead, p[1] + sin * ahead];
        let off = (self.producers[q].level * 100) as f32 + 600.0;
        let side = if cos * u[1] - sin * u[0] > 0.0 { off } else { -off };
        for n in [[u[1] * side, -u[0] * side], [u[1] * -side, -u[0] * -side], [-(u[0] * off), -(u[1] * off)]] {
            let top = [d[0] + n[0], d[1] + n[1]];
            let (w, _) = way(v, top);
            let at = [top[0] - w[0] * 1000.0 / 3.0, top[1] - w[1] * 1000.0 / 3.0];
            let near = [top[0] - w[0] * 1000.0, top[1] - w[1] * 1000.0];
            let taken = others.iter().any(|&o| self.ai_spot_taken(o, [top[0], top[1], d[2]]));
            let Ok([z, over]) = self.ai_platform_heights([near, top]) else { continue };
            let turn = crate::network::heading_of(top[0] - near[0], top[1] - near[1]);
            let [from, to] = [(near, -CLEAR), (top, CLEAR)].map(|(e, by)| [e[0] + w[0] * by, e[1] + w[1] * by]);
            let clear = match self.quote_headed([from[0], from[1], z], turn, Target::Turned(to, over, turn)) {
                Ok(q) => q.plan.len() == 1,
                Err(e) => {
                    e.downcast_ref::<crate::network::Refused>().is_some_and(|r| r.price.iter().any(|q| q.plan.len() == 1 && q.total > cash))
                }
            };
            if taken || !clear {
                continue;
            }
            let Ok(t) = self.ai_platform([near, top], [turn, turn]) else { continue };
            // the order names the place, so its reach does not matter; the building
            // stands on the side of what it serves, and the station 100 along the track: back when
            // that is the left, else on
            let cities = self.world.cities.len();
            let (serves, i) = if q < cities {
                (Serves::City(q), [d[0], d[1]])
            } else {
                (Serves::Industry(q - cities), self.world.industries[q - cities].at())
            };
            let flip = (i[1] - at[1]) * w[0] - (i[0] - at[0]) * w[1] > 0.0;
            let on = if flip { -100.0 } else { 100.0 };
            let c = self.net.pieces[t].curve.point(2.0 / 3.0);
            let s = self.station_on(t, [c[0] + w[0] * on, c[1] + w[1] * on, c[2]], serves, flip)?;
            self.net.stations[s].turned = Some(self.net.building_turned(t, flip));
            let k = &self.net.pieces[self.net.stations[s].piece];
            return Ok(([k.a, k.b].map(|node| End { node, out: self.net.nodes[node].out, links: 0 }), s));
        }
        bail!("no room for a station")
    }

    /// Ticks rival `p` waits before its next bid: 4 up to the rounds left in the clock, fewer
    /// the more of a robber it is.
    fn bid_delay(&mut self, p: usize, clock: i32) -> u64 {
        let n = (clock as f32 * 0.25).trunc() as i32 - 1;
        let most = (n - n / 5 * self.robber(p) as i32) * 4;
        4 + self.drawing(Draws::Rival(p), |g| g.rand_int((most - 4).max(0) as u32)) as u64
    }

    /// Rivals in the running auction: an industry is worth (rand(25) + 10)·10 000 to them (1.1;
    /// rand(15) before) and a patent (rand(19) + 6)·10 000, never more than half the cash, nor
    /// anything below 150 000; the asked price while nobody has bid (1.1), then +50 000, or +10 000
    /// when that does not fit. Only railroads with a train take part.
    fn ai_auction_tick(&mut self) {
        if self.auction.is_none() {
            self.players.iter_mut().for_each(|p| p.ai_state.bidding = None);
        }
        if !self.rules.bidding || self.rules.pace == 0.0 {
            return;
        }
        let mut busy = false;
        for p in 1..self.players.len() {
            if !self.players[p].ai || self.players[p].out || !self.trains.iter().any(|t| t.owner == p) {
                continue;
            }
            let Some(a) = self.auction.clone() else {
                self.ai_offer_industry(p);
                continue;
            };
            let leader = a.led.then_some(a.leader);
            // (ours: one of them a tick works out a patent, which takes a while)
            if self.players[p].ai_state.bidding.is_none() && a.patent.is_some() && self.clever_for(p) && std::mem::replace(&mut busy, true)
            {
                continue;
            }
            let mut b = match self.players[p].ai_state.bidding.take() {
                Some(b) if b.leader != leader => Bidding { delay: self.bid_delay(p, a.ticks), leader, ..b },
                Some(b) => b,
                None => {
                    let draw = |g: &mut Self, n: u32| g.drawing(Draws::Rival(p), |g| g.rand_int(n)) as i64;
                    let value = match a.patent {
                        // ours: what it brings, give or take a tenth
                        _ if self.clever_for(p) => {
                            let near = 0.9 + 0.02 * draw(self, 11) as f32;
                            (self.auction_worth(p, &a) * near) as i64 / 10_000 * 10_000
                        }
                        Some(_) => (draw(self, 19) + 6) * 10_000,
                        None => (draw(self, 25) + 10) * 10_000,
                    };
                    // (a bid that is there already is news to it at its next turn)
                    Bidding { value, delay: self.bid_delay(p, a.ticks), leader: None }
                }
            };
            let cash = self.players[p].cash;
            // (ours: more of it for works its own trains call at)
            let part = if a.patent.is_none() && self.clever_for(p) && self.calls_at_industry(p, a.industry) { 0.7 } else { 0.5 };
            let cap = b.value.min(if cash >= 150_000 { (cash as f32 * part) as i64 } else { 0 });
            let ready = leader != Some(p) && a.bid < b.value && b.delay < self.ticks.saturating_sub(a.since);
            let step = match leader {
                None => (a.bid <= cap).then_some(10_000),
                Some(_) => [50_000, 10_000].into_iter().find(|s| a.bid + s <= cap),
            };
            if ready && let Some(step) = step {
                let actor = std::mem::replace(&mut self.actor, p);
                let _ = self.raise_bid(step);
                self.actor = actor;
                let clock = self.auction.as_ref().map_or(a.ticks, |a| a.ticks);
                (b.leader, b.delay) = (Some(p), self.bid_delay(p, clock));
            }
            self.players[p].ai_state.bidding = Some(b);
        }
    }

    /// With no auction running a rich rival starts one now and then (of 1.1), in the
    /// first 90, 70, 60 or 50 years: for the industry without an owner that has grown most, in a
    /// city with anybody's station. It asks the price of it like the player. Ours: for the one that
    /// brings its owner most for its price, as soon as there is the money for it, and more often.
    fn ai_offer_industry(&mut self, p: usize) {
        let early = self.clever_for(p);
        if early && !(self.ticks + p as u64).is_multiple_of(8) {
            return;
        }
        let (cash, months, years) = match (self.difficulty, early) {
            (1, true) => (0, 120, u32::MAX),
            (2, true) => (0, 24, u32::MAX),
            (3, true) => (0, 12, u32::MAX),
            (4 | 5, true) => (0, 6, u32::MAX),
            (1, _) => (1_000_000, 360, 90),
            (2, _) => (1_000_000, 60, 70),
            (3, _) => (800_000, 24, 60),
            (4, _) => (400_000, 6, 50),
            _ => return,
        };
        let since = self.calendar.year.saturating_sub(self.calendar.start);
        let now = self.calendar.month + 12 * since;
        let has = self.players[p].cash - 75_000;
        let pl = &mut self.players[p];
        if since >= years || now < pl.ai_state.auctioned + months || pl.cash <= cash {
            return;
        }
        if !early {
            pl.ai_state.auctioned = now;
        }
        let n = self.world.cities.len();
        let served: Vec<usize> = (0..self.net.stations.len()).filter_map(|s| self.station_city(s)).collect();
        let mut best: Option<(f32, usize)> = None;
        for i in 0..self.world.industries.len() {
            let pr = &self.producers[n + i];
            let there = self.world.industries[i].city.is_some_and(|c| served.contains(&c));
            let good = if early {
                let back = pr.yearly(self.calendar.month) as f32 / self.industry_value(i).max(10_000) as f32;
                if back > 0.1 { back } else { 0.0 }
            } else {
                pr.growth
            };
            let paid = !early || self.industry_value(i) <= has;
            if pr.in_city && pr.holder.is_none() && there && good > best.map_or(0.0, |b| b.0) && paid {
                best = Some((good, i));
            }
        }
        if let Some((_, i)) = best {
            self.players[p].ai_state.auctioned = now;
            let actor = std::mem::replace(&mut self.actor, p);
            let _ = self.start_auction(i);
            self.actor = actor;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::game::Game;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn rivals_answer_a_bid_only_after_their_wait() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        g.actor = 0;
        (g.players[1].cash, g.players[1].robber) = (2_000_000, 4);
        g.auction = Some(crate::game::Auction { industry: 0, bid: 10_000, leader: 0, ticks: 120, patent: None, led: true, since: 0 });
        g.ai_auction_tick();
        let b = g.players[1].ai_state.bidding.clone().unwrap();
        assert!((100_000..=350_000).contains(&b.value) && b.leader.is_none());
        // the bid that is there already is news to it at its next turn; it waits
        // 29 rounds, a fifth fewer per point of skill: at most 36 ticks
        g.ai_auction_tick();
        let b = g.players[1].ai_state.bidding.clone().unwrap();
        assert!((4..=37).contains(&b.delay) && b.leader == Some(0));
        g.ticks = b.delay;
        g.ai_auction_tick();
        assert_eq!(g.auction.as_ref().unwrap().leader, 0);
        g.ticks += 1;
        g.ai_auction_tick();
        let a = g.auction.clone().unwrap();
        assert_eq!((a.leader, a.bid, a.since), (1, 60_000, g.ticks));
        // its own bid is no news: the wait after it is drawn at once
        let own = g.players[1].ai_state.bidding.clone().unwrap();
        assert_eq!((own.value, own.leader), (b.value, Some(1)));
        g.ticks += 1;
        g.ai_auction_tick();
        assert_eq!(g.players[1].ai_state.bidding.as_ref().unwrap().delay, own.delay);
        // where nobody has bid yet it takes the asked price
        g.auction = Some(crate::game::Auction { industry: 0, bid: 50_000, leader: 0, ticks: 120, patent: Some(0), led: false, since: 0 });
        g.ticks += 40;
        g.ai_auction_tick();
        assert_eq!(g.auction.as_ref().map(|a| (a.led, a.leader, a.bid)), Some((true, 1, 50_000)));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_station_grows_on_credit_when_the_plan_says_so() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let _on = crate::ways::Smart::on();
        let size = g.net.stations[0].size;
        g.players[1].cash = 1_000;
        for debt in [false, true] {
            g.players[1].ai_state.debt = debt;
            g.ai_work(1, super::Job::Upgrade(0));
            assert_eq!((g.net.stations[0].size > size, g.players[1].cash < 0), (debt, debt));
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rich_rival_puts_the_busiest_industry_up_for_auction() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.actor = 0;
        g.set_difficulty(2);
        let n = g.world.cities.len();
        let served = [0, 1].map(|s| g.station_city(s).unwrap());
        let there: Vec<usize> =
            (0..g.world.industries.len()).filter(|&i| g.world.industries[i].city.is_some_and(|c| served.contains(&c))).collect();
        for (k, &i) in there.iter().enumerate() {
            g.producers[n + i].growth = 1.0 + k as f32;
        }
        g.players[1].cash = 1_500_000;
        // five years pass before a Financier's first
        g.calendar.year = g.calendar.start + 4;
        g.ai_offer_industry(1);
        assert!(g.auction_queue.is_empty());
        g.calendar.year += 1;
        g.ai_offer_industry(1);
        assert_eq!(g.auction_queue.iter().map(|a| (a.industry, a.leader)).collect::<Vec<_>>(), [(*there.last().unwrap(), 1)]);
        g.auction_queue.clear();
        g.ai_offer_industry(1);
        assert!(g.auction_queue.is_empty(), "not again for five years");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_puts_up_works_that_pay_as_soon_as_it_has_the_money() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.actor = 0;
        g.set_difficulty(2);
        g.rules.old_ways = 0;
        let _on = crate::ways::Smart::on();
        let n = g.world.cities.len();
        let at = g.station_city(0).unwrap();
        let i = (0..g.world.industries.len()).find(|&i| g.world.industries[i].city == Some(at) && g.producers[n + i].in_city).unwrap();
        g.calendar.year = g.calendar.start + 3;
        let value = g.industry_value(i);
        let mut asks = |cash: i64, yearly: i64, brain: u32| {
            g.auction_queue.clear();
            (g.players[1].cash, g.players[1].brain, g.players[1].ai_state.auctioned) = (cash, brain, 0);
            g.producers[n + i].share = [yearly, 0, 0];
            (0..8).for_each(|t| {
                g.ticks = t;
                g.ai_offer_industry(1);
            });
            g.auction_queue.iter().map(|a| a.industry).collect::<Vec<_>>()
        };
        assert_eq!(asks(value + 80_000, value / 5, 0), [i]);
        assert!(asks(value + 80_000, value / 50, 0).is_empty(), "it brings too little");
        assert!(asks(value + 20_000, value / 5, 0).is_empty(), "nothing would be left");
        assert!(asks(value + 80_000, value / 5, super::BY_ORIGINAL).is_empty(), "the original's waits for a million");
    }

    /// A rival knows a run by its length when it first looked at it, wherever the two
    /// stations stand later.
    #[test]
    #[ignore = "needs the original game"]
    fn a_run_stays_as_long_as_it_was_first_seen() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        let (a, b, _) = g.demo_freight(None).unwrap();
        let (apart, score) = (g.station_distance(a, b), g.ai_run_score(1, &g.ai_weights(), a, b, &[a, b]));
        g.ai_note_runs(1, &[a]);
        let at = g.station_xyz(b);
        g.net.stations[b].moved = Some([at[0] + 700.0, at[1], at[2]]);
        assert!((g.station_distance(a, b) - apart).abs() > 10.0);
        g.ai_note_runs(1, &[a, b]);
        assert_eq!((g.ai_run_long(a, b), g.ai_run_score(1, &g.ai_weights(), a, b, &[a, b])), (apart, score));
        assert_eq!(g.ai_run_long(b, a), g.station_distance(b, a), "the way back is seen only now");
        // a station that goes takes its runs along
        g.remove_station(b);
        assert!(g.apart.is_empty());
    }

    /// What one station of a railroad makes of a good counts at those after it that take the good too.
    #[test]
    #[ignore = "needs the original game"]
    fn a_run_counts_what_the_stations_before_make() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        let (a, b, good) = g.demo_freight(None).unwrap();
        // beside the station that makes something dear of it stands one where it is only used up
        let there = g.station_producers(b);
        let city = (0..g.world.cities.len()).find(|c| !there.contains(c)).unwrap();
        let mut s = g.net.stations[b].clone();
        (s.serves, s.slot) = (crate::network::Serves::City(city), g.net.free_slot(1));
        g.net.stations.push(s);
        let c = g.net.stations.len() - 1;
        let w = g.ai_weights();
        let dear = (0..w.len()).max_by(|&x, &y| w[x].total_cmp(&w[y])).unwrap();
        assert!(w[dear] > w[good]);
        let like = g.producers[there[0]].recipes[0].clone();
        let turns = |output: Option<usize>| crate::producers::Recipe { input: Some(good), output, stock_out: 0.0, ..like.clone() };
        for q in there.iter().copied().chain(g.station_producers(c)) {
            g.producers[q].recipes.retain(|r| r.input != Some(good));
        }
        g.producers[there[0]].recipes.push(turns(Some(dear)));
        g.producers[city].recipes.push(turns(None));
        let score = |g: &Game, to: usize, among: &[usize]| g.ai_run_score(1, &w, a, to, among).0;
        let (made, plain) = (score(&g, b, &[a, b, c]), score(&g, c, &[a, c]));
        assert!(made > plain && plain > 0.0);
        assert_eq!(score(&g, c, &[a, b, c]), made, "the station before it makes something of it");
        // the other way round it does not
        let place = g.net.stations[b].slot;
        g.net.stations[b].slot = std::mem::replace(&mut g.net.stations[c].slot, place);
        assert_eq!((score(&g, c, &[a, b, c]), score(&g, b, &[a, b, c])), (plain, made));
    }

    /// Since 1.1 it is the freight nobody takes that asks for a train, not a station without one.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_is_wanted_for_freight_left_lying() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        let (a, b, good) = g.demo_freight(None).unwrap();
        let lie = |g: &mut Game, n: f32| {
            for q in g.station_producers(a) {
                g.producers[q].recipes.iter_mut().filter(|r| r.output == Some(good)).for_each(|r| r.stock_out = n);
            }
        };
        lie(&mut g, 3.9);
        assert_eq!(g.ai_train_wanted(1), None);
        // where nothing waits a new station gets no train
        let kept = g.producers.clone();
        g.producers.iter_mut().flat_map(|p| &mut p.recipes).for_each(|r| r.stock_out = 0.0);
        assert!(g.ai_add_train(1, b, None).is_err() && g.trains.is_empty());
        g.producers = kept;
        lie(&mut g, 4.0);
        let (score, from, to) = g.ai_train_wanted(1).expect("a train for the freight");
        let v = g.ai_run_score(1, &g.ai_weights(), a, b, &[a, b]).0;
        assert_eq!((score, from, to), (5 * v as i64, a, b));
        // it is bought even if another train has taken the freight by then
        let kept = g.producers.clone();
        g.producers.iter_mut().flat_map(|p| &mut p.recipes).for_each(|r| r.stock_out = 0.0);
        g.ai_add_train(1, from, Some(to)).unwrap();
        g.producers = kept;
        assert_eq!((g.trains[0].stops.clone(), g.players[1].ai_state.look), (vec![a, b], true));
        // two more stations would allow for another train, but this one takes it all
        for _ in 0..2 {
            let s = g.net.stations[b].clone();
            g.net.stations.push(s);
        }
        assert!(g.ai_train_wanted(1).is_none_or(|t| t.1 != a));
        // freight it does not take gets another train, but never between the two stations it serves
        let takes = |x: usize| g.station_producers(b).iter().any(|&q| g.producers[q].accepts(x));
        let other = (0..g.world.goods.len()).find(|&x| g.world.goods[x].class > 1 && x != good && !takes(x)).unwrap();
        let q = g.station_producers(a)[0];
        let lying = crate::producers::Recipe { input: None, output: Some(other), stock_out: 5.0, ..g.producers[q].recipes[0].clone() };
        g.producers[q].recipes.push(lying);
        assert_eq!(g.ai_train_wanted(1).map(|t| (t.1, t.2)), Some((a, 2)));
        // the place of a train sold still counts, unless it was the last one
        for slot in 1..3 {
            let mut t = g.trains[0].clone();
            t.slot = slot;
            g.trains.push(t);
        }
        g.sell_train(1).unwrap();
        assert_eq!((g.ai_train_wanted(1), g.free_slot(1)), (None, 1));
        g.sell_train(1).unwrap();
        assert!(g.ai_train_wanted(1).is_some());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_train_takes_in_the_first_stations_only() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(2);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train_with(g.engines_for_sale()[0], 0, 1, &[0]).unwrap();
        for _ in 0..3 {
            let s = crate::network::Station { slot: g.net.free_slot(1), ..g.net.stations[1].clone() };
            g.net.stations.push(s);
        }
        let slots = |g: &Game| g.net.stations.iter().map(|s| (s.owner, s.slot)).collect::<Vec<_>>();
        assert_eq!(slots(&g), [(1, 0), (1, 1), (1, 2), (1, 3), (1, 4)]);
        let joins = |g: &Game| [2, 3, 4].map(|s| g.ai_may_join(0, s));
        assert_eq!(joins(&g), [true, false, false]);
        g.trains[0].stops = vec![0, 1, 2, 1];
        assert_eq!(joins(&g), [true; 3]);
        // a railroad bought puts its stations where the buyer's list has room
        (g.net.stations[1].owner, g.net.stations[1].slot) = (2, 0);
        g.take_over(1, 2);
        assert_eq!(slots(&g)[1], (1, 1));
        g.net.stations[1].slot = 34;
        assert!(g.ai_may_join(0, 1));
    }

    /// Beside the runs to the stops only the best one there is to the new station counts. From a
    /// station too far down the list for the train it is left out, and the next best with it.
    #[test]
    #[ignore = "needs the original game"]
    fn only_the_best_run_to_a_new_station_counts() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(2);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train_with(g.engines_for_sale()[0], 0, 1, &[0]).unwrap();
        for k in [0, 0, 1] {
            let s = crate::network::Station { slot: g.net.free_slot(1), ..g.net.stations[k].clone() };
            g.net.stations.push(s);
        }
        g.trains[0].stops = vec![0, 4];
        let n = g.world.cities.len();
        let super::Serves::City(city) = g.net.stations[1].serves else { panic!("no city") };
        let rural: Vec<usize> = g.ai_places().into_iter().filter(|&q| q >= n).collect();
        for (s, q) in [(0, rural[0]), (2, rural[1]), (3, rural[2]), (4, rural[3])] {
            g.net.stations[s].serves = super::Serves::Industry(q - n);
        }
        let w = g.ai_weights();
        let mut freight: Vec<usize> = (0..w.len()).filter(|&k| g.world.goods[k].class > 1).collect();
        freight.sort_by(|&a, &b| w[a].total_cmp(&w[b]));
        let goods = [freight[0], freight[freight.len() / 2], freight[freight.len() - 1]];
        let r =
            |input, output| crate::producers::Recipe { input, output, ratio: 1.0, max: 4.0, stock_in: 0.0, stock_out: 4.0, worked: 0.0 };
        g.producers.iter_mut().for_each(|p| p.recipes.clear());
        for (k, &good) in goods.iter().enumerate() {
            g.producers[rural[k]].recipes = vec![r(None, Some(good))];
        }
        g.producers[city].recipes = goods.iter().map(|&good| r(Some(good), None)).collect();
        (g.makers, g.known) = Default::default();
        g.note_makers(0);
        g.ai_known(&[], true);
        assert!(g.ai_may_join(0, 2) && !g.ai_may_join(0, 3));
        assert_eq!(g.ai_detour(1, &w, 0, 1), Some(vec![0, 1, 0, 4]));
        // with nothing to carry from there the best run comes from one it takes for its own
        g.producers[rural[2]].recipes.clear();
        g.ai_known(&[], true);
        assert_eq!(g.ai_detour(1, &w, 0, 1), Some(vec![0, 4]));
        // planned anew as it stood at the second stop, its plan goes there twice: more stations count as its own
        g.trains[0].replanned = true;
        assert!(g.ai_may_join(0, 3) && !g.ai_may_join(0, 4));
        assert_eq!(g.ai_detour(1, &w, 0, 1), Some(vec![0, 4, 0, 4]));
    }

    /// The best run to a new station is one for a mission, from a station the train does not visit:
    /// its stops stay as they are, though the mission is done with that very run.
    #[test]
    #[ignore = "needs the original game"]
    fn a_longer_route_is_looked_for_while_the_mission_still_counts() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(2);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train_with(g.engines_for_sale()[0], 0, 1, &[0]).unwrap();
        for k in 0..2 {
            let s = crate::network::Station { slot: g.net.free_slot(1), ..g.net.stations[k].clone() };
            g.net.stations.push(s);
        }
        g.trains[0].stops = vec![0, 1, 0, 1];
        let n = g.world.cities.len();
        let rural: Vec<usize> = g.ai_places().into_iter().filter(|&q| q >= n).collect();
        for (s, q) in [(0, rural[0]), (2, rural[1])] {
            g.net.stations[s].serves = super::Serves::Industry(q - n);
        }
        let super::Serves::City(city) = g.net.stations[3].serves else { panic!("no city") };
        let w = g.ai_weights();
        let mut freight: Vec<usize> = (0..w.len()).filter(|&k| g.world.goods[k].class > 1).collect();
        freight.sort_by(|&a, &b| w[a].total_cmp(&w[b]));
        let (cheap, dear) = (freight[0], freight[freight.len() - 1]);
        let r =
            |input, output| crate::producers::Recipe { input, output, ratio: 1.0, max: 4.0, stock_in: 0.0, stock_out: 4.0, worked: 0.0 };
        g.producers.iter_mut().for_each(|p| p.recipes.clear());
        g.producers[rural[0]].recipes = vec![r(None, Some(dear))];
        g.producers[rural[1]].recipes = vec![r(None, Some(cheap))];
        g.producers[city].recipes = vec![r(Some(dear), None), r(Some(cheap), None)];
        (g.makers, g.known) = Default::default();
        g.note_makers(0);
        g.ai_known(&[], true);
        let mission = super::Mission { good: cheap, weight: 100_000.0, target: Some(city), places: vec![city], ..Default::default() };
        g.players[1].ai_state.missions = vec![mission];
        g.ai_add_train(1, 3, None).unwrap();
        assert!(g.players[1].ai_state.missions[0].done);
        assert_eq!((g.trains.len(), &g.trains[0].stops[..]), (1, &[0, 1, 0, 1][..]));
        // with the mission done the dearer good would decide, and the train take the station in
        assert_eq!(g.ai_detour(1, &w, 0, 3), Some(vec![0, 3, 0, 1, 0, 1]));
    }

    /// The original never forgets what a city took: when it has shrunk, even to nothing, a rival
    /// still picks a run there for it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_counts_on_what_a_city_took_before_it_shrank() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let super::Serves::City(dover) = g.net.stations[1].serves else { panic!("no city") };
        let w = g.ai_weights();
        for r in g.producers.iter_mut().flat_map(|p| &mut p.recipes) {
            r.stock_out = 1.0;
        }
        let score = |g: &Game| g.ai_run_score(1, &w, 0, 1, &[0, 1]).0;
        let people = g.producers[dover].recipes.iter().find_map(|r| r.input).unwrap();
        assert!(score(&g) > 0.0 && g.producers[dover].accepts(people));
        g.set_city_level(dover, 0);
        assert!(g.producers[dover].recipes.is_empty() && !g.producers[dover].accepts(people));
        assert!(score(&g) > 0.0 && g.producers[dover].took(people));
        let _smart = crate::ways::Smart::on();
        assert_eq!(score(&g), 0.0);
    }

    /// The mill of the new station's city makes the ore worth its steel, so the train from the mine
    /// is the one to call there, though another one trades in more goods with the city.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_hears_of_what_a_city_wants_when_a_store_there_changes_or_its_train_calls() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        let id = |g: &Game, name: &str| g.world.goods.iter().position(|x| x.name == name).unwrap();
        let [mail, coal, steel, food, paper] = ["Mail", "Coal", "Steel", "Food", "Paper"].map(|n| id(&g, n));
        let r = |input, output, stock_out| crate::producers::Recipe {
            input,
            output,
            ratio: 1.0,
            max: 4.0,
            stock_in: 0.0,
            stock_out,
            worked: 0.0,
        };
        // a city that makes mail, with a mill in it
        let (city, mill) = (0, g.world.cities.len());
        g.world.industries[0].city = Some(city);
        g.producers[city].recipes = vec![r(None, Some(mail), 1.0)];
        g.producers[mill].recipes = vec![r(Some(coal), Some(steel), 1.0)];
        let wants = |g: &mut Game, good: usize| g.ai_known(&[], true).takes[city] >> good & 1 == 1;
        assert!(wants(&mut g, coal));
        // it grows and takes food: nobody is told, as long as the stores are as they were
        g.producers[city].recipes.push(r(Some(food), None, 0.0));
        (g.ai_check_card(city), g.ai_check_card(mill));
        assert!(!wants(&mut g, food));
        // the steel is all gone
        g.producers[mill].recipes[0].stock_out = 0.0;
        g.ai_check_card(mill);
        let now = g.ai_known(&[], true);
        assert!(now.takes[city] >> food & 1 == 1 && now.makes[city] >> steel & 1 == 0);
        // there is some again
        g.producers[city].recipes.push(r(Some(paper), None, 0.0));
        assert!(!wants(&mut g, paper));
        g.producers[mill].recipes[0].stock_out = 0.1;
        g.ai_check_card(mill);
        assert!(wants(&mut g, paper) && g.ai_known(&[], true).makes[city] >> steel & 1 == 1);
        // a train of the rival calls there as it builds a station somewhere else, though nothing comes of it
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        let home = g.place_of(0);
        let before = g.ai_known(&[], true).takes[home];
        let new = before.trailing_ones() as usize;
        g.producers[home].recipes.push(r(Some(new), None, 0.0));
        g.ai_check_card(home);
        assert_eq!(g.known[0].cards[home][1], before);
        g.ai_add_train(1, 1, None).unwrap();
        assert_eq!((g.known[0].cards[home][1], g.trains.len()), (before | 1 << new, 1));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_by_the_original_s_rules_plays_among_others() {
        let _smart = crate::ways::Smart::on();
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(2);
        g.players[2].brain = super::BY_ORIGINAL;
        assert!(g.clever_for(1) && !g.clever_for(2) && !g.ours_for(2));
        let wants = |g: &mut Game, p: usize, good: usize| {
            g.actor = p;
            g.ai_known(&[], true).takes[0] >> good & 1 == 1
        };
        let paper = g.world.goods.iter().position(|x| x.name == "Paper").unwrap();
        g.producers[0].recipes.iter_mut().for_each(|r| r.input = None);
        assert!(!wants(&mut g, 1, paper) && !wants(&mut g, 2, paper));
        // the one goes by the cards it wrote, whatever the other has seen since
        g.producers[0].recipes[0].input = Some(paper);
        assert!(wants(&mut g, 1, paper) && !wants(&mut g, 2, paper));
        // what a rival is stays with it in a save, and the usual one is not written down
        let [usual, old] = [1, 2].map(|p| serde_json::to_value(&g.players[p]).unwrap());
        assert!(usual.get("brain").is_none() && old["brain"] == super::BY_ORIGINAL);
    }

    /// The numbers of the original itself, from its Northeast.
    #[test]
    fn a_connection_is_as_long_as_in_the_original_to_the_last_digit() {
        for (a, b, far, share) in [
            ([3072.0, -6144.0, 771.50836], [6144.0, -3072.0, 1104.0001], 4357.169, 0.61632353),
            ([3072.0, -6144.0, 771.50836], [4403.2, 1587.2001, 876.6015], 7845.6733, 0.2176373),
            ([1024.0, 4096.0, 1032.0001], [4403.2, 1587.2001, 876.6015], 4211.558, 0.6329648),
            ([-563.2, -2457.6, 682.8029], [-6656.0, -5324.8003, 691.39484], 6733.73, 0.34471655),
        ] {
            let d = super::apart2(a, b).sqrt();
            assert_eq!((d, super::distance_factor(d)), (far, share));
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn the_train_for_a_new_station_is_chosen_by_what_its_city_makes_too() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(2);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        for _ in 0..2 {
            g.buy_train_with(g.engines_for_sale()[0], 0, 1, &[0]).unwrap();
        }
        // four stations at one spot, so that only the goods tell the trains apart
        for _ in 0..2 {
            let s = crate::network::Station { slot: g.net.free_slot(1), ..g.net.stations[0].clone() };
            g.net.stations.push(s);
        }
        let n = g.world.cities.len();
        let rural: Vec<usize> = g.ai_places().into_iter().filter(|&q| q >= n).collect();
        for (s, q) in [(0, rural[0]), (1, rural[0]), (2, rural[1])] {
            g.net.stations[s].serves = super::Serves::Industry(q - n);
        }
        g.net.stations[1] = g.net.stations[0].clone();
        (g.trains[0].stops, g.trains[1].stops) = (vec![0, 1], vec![2, 2]);
        let good = |n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        let (coal, steel, mail, people) = (good("Coal"), good("Steel"), good("Mail"), good("Passengers"));
        let r =
            |input, output| crate::producers::Recipe { input, output, ratio: 1.0, max: 4.0, stock_in: 0.0, stock_out: 1.0, worked: 0.0 };
        let super::Serves::City(city) = g.net.stations[3].serves else { panic!("no city") };
        g.producers.iter_mut().for_each(|p| p.recipes.clear());
        g.producers[rural[0]].recipes = vec![r(None, Some(mail)), r(None, Some(people))];
        g.producers[rural[1]].recipes = vec![r(None, Some(coal))];
        let mut w = vec![0.0; g.world.goods.len()];
        (w[coal], w[steel], w[mail], w[people]) = (10_000.0, 40_000.0, 9_000.0, 9_000.0);
        let chosen = |g: &mut Game, steelworks: bool| {
            g.producers[city].recipes = vec![r(Some(mail), None), r(Some(people), None), r(Some(coal), steelworks.then_some(steel))];
            g.makers.clear();
            g.note_makers(0);
            let card = super::Scale { w: w.clone(), ..g.ai_scale() };
            g.ai_train_for(1, &card, 3)
        };
        assert_eq!(chosen(&mut g, false), Some(0), "two goods for 18, one for 10");
        assert_eq!(chosen(&mut g, true), Some(1), "the coal for the 39 of its steel");
        // it adds nothing to a good dearer than what is made from it
        w[steel] = 12_000.0;
        let card = super::Scale { w, ..g.ai_scale() };
        assert_eq!(g.ai_train_for(1, &card, 3), Some(0));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn above_financier_only_a_full_train_that_would_gain_by_it_gets_a_new_engine() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.set_difficulty(3);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let first = g.engines_for_sale()[0];
        g.buy_train_with(first, 0, 1, &[0]).unwrap();
        g.calendar.year = 1900;
        let newest = g.world.engines[g.newest_engine(true).unwrap()].name.clone();
        g.ai_fleet(1);
        assert_ne!(g.trains[0].engine.name, newest);
        g.trains[0].full = true;
        g.ai_fleet(1);
        assert_ne!(g.trains[0].engine.name, newest, "too young");
        assert!(!g.trains[0].full);
        (g.trains[0].full, g.trains[0].review, g.trains[0].counter) = (true, true, 40 * 16);
        g.ai_fleet(1);
        assert_eq!(g.trains[0].engine.name, newest);
        assert!(g.trains[0].review, "looked over the next time");
        g.ai_fleet(1);
        assert!(!g.trains[0].review);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn only_the_human_lowers_a_rivals_connection() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(2);
        let worth = |g: &Game, a: usize, b: usize| g.route_value(1, &g.ai_scale(), a, b);
        let n = g.world.cities.len();
        let (a, b) = (0..n).flat_map(|a| (0..n).map(move |b| (a, b))).find(|&(a, b)| a != b && worth(&g, a, b) > 1.0).unwrap();
        let alone = worth(&g, a, b);
        g.start_depot(2, b).unwrap();
        assert_eq!(worth(&g, a, b), alone);
        g.net.stations[0].owner = 0;
        // Investor: half of it, and 0.4 as the line heads straight for the human
        assert!((worth(&g, a, b) - alone * 0.1).abs() < alone * 0.001);
        g.difficulty = 3;
        assert_eq!(worth(&g, a, b), alone);
        g.players[1].ai_state.avoid = true;
        assert_eq!(worth(&g, a, b), 0.0);
    }

    /// Rivals know who makes what from the list written as the game began: a city that has grown since
    /// and sends passengers now comes on it only when a saved game is opened.
    #[test]
    #[ignore = "needs the original game"]
    fn a_city_grown_since_is_no_source_until_the_game_is_opened_again() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        let passengers = (0..g.world.goods.len()).find(|&x| g.world.goods[x].class == 1).unwrap();
        let known = g.ai_source(passengers).unwrap().1;
        let c = (0..g.world.cities.len()).find(|&c| !g.producers[c].makes(passengers)).unwrap();
        assert!(!known.is_empty() && !known.contains(&c));
        g.set_city_level(c, 3);
        assert!(g.producers[c].makes(passengers));
        assert_eq!(g.ai_source(passengers).unwrap().1, known);
        let path = std::env::current_exe().unwrap().with_file_name("grown_city.json");
        g.save_game(&path).unwrap();
        let g = Game::load_game(World::load_us_east(&install_dir()).unwrap(), &path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(g.ai_source(passengers).unwrap().1.contains(&c));
    }

    /// What a city works up counts three times on the way there, and on the way out only to the
    /// last place of the list; an industry on its own never does that.
    #[test]
    #[ignore = "needs the original game"]
    fn a_good_worked_up_in_a_city_is_worth_three_times() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        let good = |n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        let (coal, steel) = (good("Coal"), good("Steel"));
        let n = g.world.cities.len();
        let rural: Vec<usize> = g.ai_places().into_iter().filter(|&q| q >= n).collect();
        let (city, mine, last) = (0, rural[0], rural[rural.len() - 1]);
        assert_ne!(mine, last);
        let r =
            |input, output| crate::producers::Recipe { input, output, ratio: 1.0, max: 4.0, stock_in: 0.0, stock_out: 1.0, worked: 0.0 };
        g.producers.iter_mut().for_each(|p| p.recipes.clear());
        g.producers[mine].recipes = vec![r(None, Some(coal))];
        g.producers[last].recipes = vec![r(None, Some(coal))];
        let worth = |g: &Game, a: usize, b: usize| g.route_value(1, &g.ai_scale(), a, b) / super::distance_factor(g.place_distance(a, b));
        g.producers[city].recipes = vec![r(Some(coal), None)];
        let one = worth(&g, mine, city);
        let times = |g: &Game| [(mine, city), (last, city), (city, mine), (city, last)].map(|(a, b)| (worth(g, a, b) / one).round() as u32);
        assert!(one > 0.0);
        assert_eq!(times(&g), [1, 1, 1, 1]);
        // its own, then that of an industry in it
        g.producers[city].recipes = vec![r(Some(coal), Some(steel))];
        assert_eq!(times(&g), [3, 3, 1, 3]);
        g.producers[city].recipes.clear();
        let i = (0..g.world.industries.len()).find(|&i| g.world.industries[i].city == Some(city)).unwrap();
        g.producers[n + i].recipes = vec![r(Some(coal), Some(steel))];
        assert_eq!(times(&g), [3, 3, 1, 3]);
        g.producers[n + i].recipes.clear();
        // the mill out in the country
        g.producers[city].recipes = vec![r(None, Some(coal))];
        g.producers[mine].recipes = vec![r(Some(coal), Some(steel))];
        assert_eq!((worth(&g, city, mine) / one).round() as u32, 1);
    }

    /// As a game saved right after its start has it: half a million, four shares and a Terminal
    /// (version 1.0 took 1/11 off the shares: 1 377 272).
    #[test]
    #[ignore = "needs the original game"]
    fn everybody_starts_with_a_terminal() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        for p in 0..2 {
            let s = &g.net.stations[g.stations_of(p)[0]];
            assert_eq!((s.def.name.as_str(), s.value), ("Terminal", 150_000));
        }
        assert_eq!(g.net_worth(0), 1_450_000);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_line_tried_and_undone_leaves_the_ground_clean() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        g.ai_collect(1, None);
        g.players[1].cash = 0;
        // no share of its own to sell for the money either
        for c in &mut g.companies {
            c.held[1] = 0;
        }
        let pieces = g.net.pieces.len();
        g.terrain_dirty = None;
        for k in 0..12 {
            let Some(c) = g.players[1].ai_state.list.get(k).cloned() else { break };
            g.players[1].ai_state.pending = Some((g.ticks, c));
            g.players[1].ai_state.short = None;
            g.actor = 1;
            g.ai_build(1);
        }
        assert_eq!((g.net.pieces.len(), g.terrain_dirty), (pieces, None), "nothing was built or to redraw");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_with_no_way_left_widens_its_search_and_then_borrows() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        g.players[1].cash = 100_000;
        g.companies[1].held[1] = 0;
        let s = &mut g.players[1].ai_state;
        (s.over, s.list) = (Some(300_000), Vec::new());
        assert!(!g.ai_next_route(1));
        let s = &g.players[1].ai_state;
        assert!(s.wide && s.debt && s.over.is_none());
        assert_eq!(s.track_cap, 350_000);
        assert!(!s.list.is_empty());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_goes_to_new_places_first_and_leaves_hopeless_ones() {
        crate::network::set_shaping(true);
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        let home = g.stations_of(1)[0];
        let own = g.place_of(home);
        let mut near: Vec<usize> = g.ai_places().into_iter().filter(|&q| (0..g.net.stations.len()).all(|s| g.place_of(s) != q)).collect();
        near.sort_by(|&x, &y| g.place_distance(own, x).total_cmp(&g.place_distance(own, y)));
        let (b, a) = (near[0], near[1]);
        let c = |to, score| super::Candidate { score, from: own, to, station: home };
        // the best one leads to a station of its own (not joined to itself by any line)
        g.players[1].ai_state.list = vec![c(own, 9.0), c(a, 5.0), c(b, 3.0)];
        g.net.stations.push(g.net.stations[home].clone());
        let pick = |g: &mut Game| g.ai_pick(1).map(|k| g.players[1].ai_state.list[k].to);
        assert_eq!(pick(&mut g), Some(a));
        g.players[1].ai_state.gave_up.push((home, a, g.ticks + 1));
        assert_eq!(pick(&mut g), Some(b));
        g.ticks += 2;
        assert_eq!(pick(&mut g), Some(a), "tried again later");
        // one it cannot pay for waits for the money, and its price sets the next limit
        g.players[1].cash = 1_000_000;
        g.players[1].ai_state.dear = vec![(home, a, 400_000), (home, b, 300_000)];
        g.players[1].ai_state.list.remove(0);
        assert_eq!((pick(&mut g), g.players[1].ai_state.over), (None, Some(300_000)));
        g.players[1].cash = 4 * 300_000;
        assert_eq!(pick(&mut g), Some(b));
        g.players[1].cash = 4 * 400_000;
        assert_eq!(pick(&mut g), Some(a));
    }

    /// A person pays to have a train moved to stops no track leads to, a rival leaves it where it is.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_does_not_pay_for_a_transfer() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 50_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        g.demo("Baltimore", "Harrisburg").unwrap();
        assert!(g.net.route(0, 2).is_none() && g.net.route(2, 3).is_some());
        // (one that has not left yet may go elsewhere for nothing)
        while g.trains[0].at_first_stop() {
            g.step();
        }
        let cash = g.players[0].cash;
        g.ai_lengthen(0, &[2, 3]).unwrap();
        assert_eq!((g.players[0].cash, &g.trains[0].stops[..]), (cash, &[0, 1][..]));
        // where the track leads it goes, for nothing
        g.ai_lengthen(0, &[0, 1, 0, 1]).unwrap();
        assert_eq!((g.players[0].cash, g.trains[0].stops.len()), (cash, 4));
        g.set_route(0, &[2, 3], &super::no_cars(&[2, 3])).unwrap();
        assert!(g.players[0].cash < cash && g.trains[0].stops == [2, 3]);
    }

    /// A station high above a place or far below it leaves the ground there free.
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_at_another_height_takes_no_room_from_a_depot() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        let s = g.stations_of(1)[0];
        let c = g.net.station_centre(s);
        let high = g.net.pieces[g.net.stations[s].piece].curve.point(0.5)[2];
        let far = |by: f32| (0..8).map(|k| k as f32 * std::f32::consts::FRAC_PI_4).map(move |a| [c[0] + by * a.cos(), c[1] + by * a.sin()]);
        assert!(far(400.0).all(|p| g.ai_spot_taken(s, [p[0], p[1], c[2]])));
        assert!(!far(400.0).any(|p| g.ai_spot_taken(s, [p[0], p[1], high.max(c[2]) + 600.0])));
        // beside its platform's end the track counts, by its own height too
        let k = &g.net.pieces[g.net.stations[s].piece];
        let off = |p: &[f32; 3]| (p[0] - c[0]).hypot(p[1] - c[1]);
        let end = [0.0, 1.0].map(|t| k.curve.point(t)).into_iter().max_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
        assert!(off(&end) > 487.5);
        assert!(g.ai_spot_taken(s, end) && !g.ai_spot_taken(s, [end[0], end[1], end[2] + 100.0]));
    }

    /// Ours: where no line leaves a station any more, one leaves from a depot beside it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_without_room_gets_a_depot_beside_it() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        (g.actor, g.players[1].cash) = (1, 50_000_000);
        let home = g.stations_of(1)[0];
        let tracks = g.net.stations[home].def.tracks();
        g.net.stations[home].extra = vec![g.net.stations[home].piece; tracks];
        g.ai_collect(1, None);
        let list = g.players[1].ai_state.list.clone();
        let built = |g: &mut Game| list.iter().filter(|c| c.score > 0.0).find(|c| g.ai_try(1, c) == Some(true)).cloned();
        let stations = g.net.stations.len();
        assert_eq!(built(&mut g), None, "the original gives it up");
        crate::network::set_shaping(true);
        let c = built(&mut g).expect("a line from a new depot");
        let (a, b) = (stations, stations + 1);
        assert_eq!((g.net.stations.len(), g.place_of(a), g.place_of(b)), (stations + 2, c.from, c.to));
        assert!(g.net.route(a, b).is_some() && g.net.route(home, b).is_none());
        // lines may go on from both
        for s in [a, b] {
            assert!(g.players[1].ai_state.list.iter().any(|c| c.station == s));
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_mission_works_up_the_chain_from_the_raw_good() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        // the depots come while the markets have no room yet, so all prices are middle ones
        let (full, markets) = (g.ai_weights(), g.markets.clone());
        g.markets.iter_mut().for_each(|m| (m.b, m.c) = (0.0, 0.0));
        let middle = g.ai_weights();
        assert_ne!(full, middle);
        g.markets = markets;
        g.start_cities(None);
        assert!(g.players[1].ai_state.missions.iter().any(|m| m.weight == middle[m.good] / 4.0));
        assert_eq!(g.ai_weights(), full);
        let good = |n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        assert_eq!((good("Passengers"), good("Mail")), (0, 1));
        let (coal, steel) = (good("Coal"), good("Steel"));
        assert_eq!(g.ai_chain(steel), vec![coal, steel]);
        g.players[1].ai_state.missions.clear();
        g.ai_add_mission(1, steel, 50_000.0, None, false);
        g.ai_update_missions(1, None);
        let m = &g.players[1].ai_state.missions[0];
        assert_eq!(m.stage, Some(coal));
        assert!(m.places.iter().all(|&q| g.ai_scale().makes[q] >> coal & 1 == 1) && m.home.is_some());
        // the mines are worth more for it; the other places keep their own worth
        let w = g.ai_scale();
        let home = g.place_of(g.stations_of(1)[0]);
        for &q in &m.places {
            assert!(g.ai_score(1, &w, home, q, false) > g.route_value(1, &w, home, q));
        }
        assert!(g.ai_places().into_iter().any(|q| q != home && !m.places.contains(&q) && g.ai_score(1, &w, home, q, false) > 0.0));
        // twice as much towards a place that makes mail and passengers, whatever the mission is about
        let mine = m.places[0];
        let mut w = w;
        let bonus = |w: &super::Scale| g.ai_mission_terms(1, w, home, mine).1;
        w.makes[mine] = 1 << coal;
        let once = bonus(&w);
        w.makes[mine] |= 0b11;
        assert!(once > 0.0 && bonus(&w) == 2.0 * once);

        // a city makes what it and its industries have in stock, and takes all they take
        let n = g.world.cities.len();
        let (i, city) = (0..g.world.industries.len()).find_map(|i| Some((i, g.world.industries[i].city?))).unwrap();
        g.producers[city].recipes.clear();
        for i in (0..g.world.industries.len()).filter(|&i| g.world.industries[i].city == Some(city)) {
            g.producers[n + i].recipes.clear();
        }
        let r = |input, output, stock_out| crate::producers::Recipe {
            input,
            output,
            ratio: 1.0,
            max: 4.0,
            stock_in: 0.0,
            stock_out,
            worked: 0.0,
        };
        for stock in [0.0, 0.5] {
            g.producers[n + i].recipes = vec![r(Some(coal), Some(steel), stock)];
            let w = g.ai_scale();
            assert_eq!(w.makes[city] == 1 << steel, stock > 0.0);
            assert!(w.makes[n + i] == 1 << steel && w.takes[city] == 1 << coal);
            g.producers[n + i].recipes.clear();
            g.producers[city].recipes = vec![r(None, Some(steel), stock)];
            assert_eq!(g.ai_scale().makes[city] == 1 << steel, stock > 0.0);
            g.producers[city].recipes.clear();
        }
        // both stages at one station: the second stays open
        g.producers.iter_mut().for_each(|p| p.recipes.clear());
        g.producers[home].recipes = vec![r(None, Some(coal), 1.0), r(Some(coal), Some(steel), 1.0)];
        g.makers.clear();
        g.note_makers(0);
        g.players[1].ai_state.missions.clear();
        g.ai_add_mission(1, steel, 50_000.0, None, false);
        g.ai_update_missions(1, None);
        let m = &g.players[1].ai_state.missions[0];
        assert_eq!((m.stage, m.done), (Some(steel), false));
    }

    /// A slip of both versions: a further stage of a mission wants two joined stations
    /// at producers of its own good, not one there and one at the stage before.
    #[test]
    #[ignore = "needs the original game"]
    fn a_further_stage_wants_two_joined_stations_of_its_own() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let (a, b) = (g.place_of(0), g.place_of(1));
        let good = |n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        let (coal, steel) = (good("Coal"), good("Steel"));
        let r = |input, output| crate::producers::Recipe {
            input,
            output: Some(output),
            ratio: 1.0,
            max: 4.0,
            stock_in: 0.0,
            stock_out: 1.0,
            worked: 0.0,
        };
        let mut stage = |mills: &[usize]| {
            g.producers.iter_mut().for_each(|p| p.recipes.clear());
            g.producers[a].recipes.push(r(None, coal));
            mills.iter().for_each(|&q| g.producers[q].recipes.push(r(Some(coal), steel)));
            g.makers.clear();
            g.note_makers(0);
            g.players[1].ai_state.missions.clear();
            g.ai_add_mission(1, steel, 50_000.0, None, false);
            g.ai_update_missions(1, None);
            let m = &g.players[1].ai_state.missions[0];
            (m.stage, m.done)
        };
        // the mine at one end of the line and the mill at the other are not enough
        assert_eq!(stage(&[b]), (Some(steel), false));
        assert!(stage(&[a, b]).1);
    }

    /// As in 1.1: the nearest mission weighs by the plain price, a new station is set against the
    /// nearest place so far, and the holes in the list of trains count when a mayor offers.
    #[test]
    #[ignore = "needs the original game"]
    fn missions_go_by_the_new_station_and_the_list_of_trains() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.players[1].ai_state.missions.clear();
        g.ai_nearest_mission(1, None);
        let m = g.players[1].ai_state.missions[0].clone();
        assert_eq!(m.weight, (g.car_price(m.good) / 4) as f32);
        let (aim, home) = (m.aim.unwrap(), m.home.unwrap());
        let place = |g: &Game, near: bool| {
            g.ai_places().into_iter().find(|&q| q != aim && q != home.0 && (g.place_distance(q, aim) < home.1) == near).unwrap()
        };
        let (near, far) = (place(&g, true), place(&g, false));
        g.ai_update_missions(1, Some(far));
        assert_eq!(g.players[1].ai_state.missions[0].home, Some(home));
        g.ai_update_missions(1, Some(near));
        assert_eq!(g.players[1].ai_state.missions[0].home.unwrap().0, near);
        // the mayor
        let e = g.engines_for_sale()[0];
        g.buy_train_with(e, 0, 1, &[0]).unwrap();
        let (target, good) = (0..g.producers.len()).find_map(|q| Some((q, g.producers[q].recipes.iter().find_map(|r| r.input)?))).unwrap();
        g.events.mayor = Some(crate::events::Mayor { target, good, carloads: 5, brought: vec![0.0; 2] });
        let mut offers = |slot: usize| {
            g.trains[0].slot = slot;
            g.ai_review_missions(1);
            g.players[1].ai_state.missions.iter().filter(|m| m.offer).count()
        };
        assert_eq!((offers(1), offers(2)), (0, 1));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn ai_rivals_build_lines_and_run_trains() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(3);
        assert_eq!(g.players.len(), 4);
        g.start_cities(None);
        let t0 = std::time::Instant::now();
        while g.ticks < 4000 {
            g.step();
        }
        for (p, pl) in g.players.iter().enumerate() {
            let st = g.net.stations.iter().filter(|s| s.owner == p).count();
            let tr = g.trains.iter().filter(|t| t.owner == p).count();
            let s = &pl.ai_state;
            let goods: Vec<_> = s
                .missions
                .iter()
                .map(|m| (&g.world.goods[m.good].name, m.stage.map(|g2| &g.world.goods[g2].name), m.places.len()))
                .collect();
            eprintln!(
                "missions {goods:?} list {} top {:?} cap {} wide {} avoid {} debt {} pending {}",
                s.list.len(),
                s.list.first().map(|c| c.score),
                s.track_cap,
                s.wide,
                s.avoid,
                s.debt,
                s.pending.is_some()
            );
            eprintln!(
                "{} ({}, robber {}): cash {} income {} stations {st} trains {tr}",
                pl.railroad, pl.name, pl.robber, pl.cash, pl.income
            );
        }
        eprintln!("news: {:?}\n{:?}", g.news, t0.elapsed());
        for (c, co) in g.companies.iter().enumerate() {
            eprintln!(
                "{}: price {:.2} free {} held {:?} worth {} last profit {}",
                g.players[c].railroad,
                co.price,
                co.free,
                co.held,
                g.net_worth(c),
                g.players[c].last_row[0]
            );
        }
        eprintln!("calendar {:?}", g.calendar);
        let ai_stations = g.net.stations.iter().filter(|s| s.owner > 0).count();
        let ai_trains = g.trains.iter().filter(|t| t.owner > 0).count();
        assert!(ai_stations >= 4, "AI stations {ai_stations}");
        assert!(ai_trains >= 2, "AI trains {ai_trains}");
        // AI consists: at most min(8, 2 + ⌊Power/2⌋) cars
        for t in g.trains.iter().filter(|t| t.owner > 0) {
            let goods: Vec<&str> = t.cars.iter().map(|c| g.world.goods[c.good].name.as_str()).collect();
            eprintln!("{} {}: {goods:?}", g.players[t.owner].railroad, t.engine.name);
            // the cars come one by one at the first stop (none are listed when nothing waits there as
            // a loop begins)
            let cars = &t.plan[0].cars;
            assert!(cars.len() <= (2 + (t.engine.power / 2.0) as usize).min(8), "{cars:?}");
        }
        assert!(g.trains.iter().any(|t| t.owner > 0 && !t.cars.is_empty()));
        // a depot turns its building to what it serves and stands off the two thirds of its platform
        let mut depots = 0;
        for (s, st) in g.net.stations.iter().enumerate().filter(|(_, st)| st.owner > 0 && st.moved.is_some() && st.extra.is_empty()) {
            let (m, h, c) = (g.net.station_centre(s), g.net.station_heading(s), &g.net.pieces[st.piece].curve);
            let to = match st.serves {
                crate::network::Serves::City(c) => g.world.cities[c].pos,
                crate::network::Serves::Industry(i) => g.world.industries[i].at(),
            };
            assert_eq!(st.flip, (to[1] - m[1]) * h.cos() - (to[0] - m[0]) * h.sin() > 0.0, "{}", st.name);
            let (at, on) = (c.point(2.0 / 3.0), if st.flip { -100.0 } else { 100.0 });
            assert!((m[0] - at[0] - on * h.cos()).hypot(m[1] - at[1] - on * h.sin()) < 1.0, "{}: {m:?} {at:?}", st.name);
            depots += 1;
        }
        assert!(depots > 0);
        // every piece of an AI route belongs to the train's owner
        for t in &g.trains {
            for &s in &t.stops {
                assert_eq!(g.net.stations[s].owner, t.owner);
            }
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_sells_one_train_at_a_time() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let old_e = g.engines_for_sale()[0];
        let t0 = g.buy_train_with(old_e, 0, 1, &[0]).unwrap();
        let t1 = g.buy_train_with(old_e, 0, 1, &[0]).unwrap();
        let t2 = g.buy_train_with(old_e, 0, 1, &[0]).unwrap();
        g.calendar.year = 1860;
        let newest = g.newest_engine(true).unwrap();
        assert_ne!(g.world.engines[newest].name, g.trains[t0].engine.name);
        let slot = g.calendar.slot();
        let prev = (slot + 59) % 60;
        // t0: old & profitable -> should upgrade; t1 & t2: unprofitable -> t1 sold, t2 left for the next review
        g.trains[t0].counter = 250 * 16;
        g.trains[t0].stats.earn(prev, 500_000);
        g.trains[t0].stats.upkeep(prev, 10_000);
        g.trains[t0].review = true;
        for t in [t1, t2] {
            (g.trains[t].counter, g.trains[t].review) = (250 * 16, true);
            g.trains[t].stats.upkeep(prev, 50_000);
        }
        g.ai_fleet(1);
        assert_eq!(g.trains.len(), 2, "one sale in a tick");
        assert!(!g.trains[1].review, "the other one waits for its next review");
        assert_eq!(g.trains[0].engine.name, g.world.engines[newest].name, "t0 also upgraded in same pass");
        // where the newest engine is no faster it gets one of its own kind, on credit if need be
        g.calendar.year = 1900;
        let slow = g.newest_engine(true).unwrap();
        assert_ne!(slow, newest);
        g.world.engines[slow].max_speed = 0.1;
        (g.trains[0].counter, g.trains[0].reviewed, g.trains[0].review) = (250 * 16, 0, true);
        g.players[1].cash = 0;
        g.ai_fleet(1);
        assert_eq!((g.trains[0].engine.name.clone(), g.trains[0].counter), (g.world.engines[newest].name.clone(), 0));
        assert!(g.players[1].cash < 0);
    }

    /// With a new engine a train keeps the mark of its last review. One marked for the next a month
    /// before that age is left alone if its owner's turn comes a month later.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_must_still_be_due_when_its_review_comes() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let e = g.engines_for_sale()[0];
        for _ in 0..2 {
            g.buy_train_with(e, 0, 1, &[0]).unwrap();
        }
        let prev = (g.calendar.slot() + 59) % 60;
        let month = g.calendar.turns;
        g.trains[0].stats.upkeep(prev, 50_000);
        (g.trains[0].counter, g.trains[0].reviewed) = (62 * month, 63);
        assert!(g.trains[0].review_due(month));
        for (age, left) in [(63, 2), (62, 1)] {
            (g.trains[0].counter, g.trains[0].review) = (age * month, true);
            g.ai_fleet(1);
            assert_eq!(g.trains.len(), left, "{age} months");
            assert!(!g.trains[0].review);
        }
    }

    /// A rival buys its own shares up to 0.7 less 0.1 a point of its skill. While its first years are
    /// not over it sells them for a line down to 0.6 less 0.1 a point, mostly one more by the
    /// original's rounding.
    #[test]
    #[ignore = "needs the original game"]
    fn a_young_rival_holds_its_own_shares_within_its_limits() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train_with(g.engines_for_sale()[0], 0, 1, &[0]).unwrap();
        for (skill, least) in [5, 4, 4, 2, 1].into_iter().enumerate() {
            g.players[1].robber = skill as u32;
            g.companies.iter_mut().for_each(|c| (c.held.fill(0), c.free = crate::stocks::SHARES).0);
            for _ in 0..12 {
                g.players[1].cash = 50_000_000;
                g.companies[1].cooldown.fill(0);
                g.players[1].ai_state.stock_review = 0;
                g.ticks = 1;
                g.ai_stock_review(1);
                g.companies[0].held.fill(0);
            }
            assert_eq!(g.companies[1].held[1], 7 - skill as u32);
            for _ in 0..12 {
                g.ai_sell_for(1);
            }
            assert_eq!(g.companies[1].held[1], least);
        }
    }

    /// 3 ticks lie between two turns, 20 after a rival's own last one, and the one whose turn it is
    /// holds up the others while it waits.
    #[test]
    #[ignore = "needs the original game"]
    fn rivals_take_turns() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(3);
        g.start_cities(None);
        let turns = |g: &mut Game, ticks: std::ops::Range<u64>| {
            ticks
                .filter_map(|t| {
                    g.ticks = t;
                    g.ai_gate().map(|p| (t, p))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(turns(&mut g, 1..40), [(4, 1), (8, 2), (12, 3), (25, 1), (29, 2), (33, 3)]);
        g.players[1].ai_state.rest = 60;
        assert_eq!(turns(&mut g, 40..70), [(61, 1), (65, 2), (69, 3)]);
        // one bought out is passed over
        g.players[1].out = true;
        assert_eq!(turns(&mut g, 70..100), [(86, 2), (90, 3)]);
    }

    /// Choosing a job takes a turn, and a pause counts neither for its missions nor the market.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_thinks_before_it_builds() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        g.actor = 1;
        let s = &mut g.players[1].ai_state;
        (s.started, s.paused, s.wake, s.review, s.stock_review) = (true, Some(100), 150, 240, 1200);
        for t in 150..152 {
            g.ticks = t;
            assert_eq!(g.players[1].ai_state.paused, Some(100));
            g.ai_step(1);
        }
        let s = &g.players[1].ai_state;
        assert_eq!((s.paused, s.review, s.stock_review, s.job.clone()), (None, 291, 1251, None));
        let laid = g.net.pieces.len();
        g.ai_step(1);
        assert_eq!((g.players[1].ai_state.job.clone(), g.net.pieces.len()), (Some(super::Job::Connect), laid));
        // with nothing worth doing there is no job
        g.players[1].ai_state.list.clear();
        g.players[1].ai_state.missions.clear();
        g.producers.iter_mut().for_each(|p| p.recipes.clear());
        g.known = Default::default();
        assert_eq!(g.ai_choose(1), None);
    }

    /// Saving up: the counter climbs by 10 to 20 over its start and falls after each time, as long
    /// as the income allows; till the cash has doubled, 240 ticks at most.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_saves_up_between_jobs() {
        use super::Job;
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        (g.players[1].robber, g.difficulty) = (1, 2);
        g.players[1].last_row[0] = 1_000_000;
        for _ in 0..3 {
            assert_eq!(g.ai_save_score(1), 0, "too small a railroad");
            g.net.stations.push(g.net.stations[1].clone());
            g.trains.push(g.trains[0].clone());
        }
        assert_eq!([(); 4].map(|_| g.ai_save_score(1)), [40, 50, 60, 60]);
        // ours: not while there is a line to build
        g.players[1].cash = 100_000;
        g.players[1].ai_state.missions.clear();
        g.ai_collect(1, None);
        g.players[1].ai_state.list.iter_mut().for_each(|c| c.score = c.score.min(2.0));
        assert!(matches!(g.ai_choose(1), Some(Job::Save(..))));
        crate::network::set_shaping(true);
        assert_eq!(g.ai_choose(1), Some(Job::Connect));
        crate::network::set_shaping(false);
        let goal = 10_000_000;
        g.ticks = 1000;
        let job = g.ai_work(1, Job::Save(None, goal));
        assert_eq!(job, Some(Job::Save(Some(1000), goal)));
        g.ticks = 1240;
        assert_eq!(g.ai_work(1, job.clone().unwrap()), job);
        g.ticks += 1;
        assert_eq!(g.ai_work(1, job.clone().unwrap()), None);
        assert_eq!(g.ai_save_score(1), 50);
        g.players[1].last_row[0] = 60_000;
        assert_eq!(g.ai_save_score(1), 15);
        g.players[1].cash = goal + 1;
        g.ticks = 1100;
        assert_eq!(g.ai_work(1, job.unwrap()), None, "twice the cash");
        // a Tycoon does something else first
        (g.difficulty, g.players[1].last_row[0]) = (4, 1_000_000);
        assert_eq!([(); 3].map(|_| g.ai_save_score(1)), [0, 10, 20]);
    }

    /// The stations of a railroad bought are looked at one after the other: what one of them changes
    /// in the missions counts for the lines from the next.
    #[test]
    #[ignore = "needs the original game"]
    fn stations_bought_are_looked_at_one_by_one() {
        let start = || {
            let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
            g.add_ai(1);
            g.actor = 1;
            g.players[1].cash = 5_000_000;
            let (a, b, _) = g.demo_freight(None).unwrap();
            let far = (0..g.world.cities.len())
                .max_by(|&x, &y| g.place_distance(g.place_of(a), x).total_cmp(&g.place_distance(g.place_of(a), y)))
                .unwrap();
            let mission = super::Mission { good: 0, weight: 100_000.0, target: Some(far), places: vec![far], ..Default::default() };
            g.players[1].ai_state.missions = vec![mission];
            g.players[1].ai_state.list.clear();
            (g, a, b)
        };
        let lines = |g: &Game, s: usize| {
            g.players[1]
                .ai_state
                .list
                .iter()
                .filter(|c| c.station == s)
                .map(|c| (c.to, c.score.to_bits()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let (mut both, a, b) = start();
        both.stations_bought(1, &[a, b]);
        let (mut one, ..) = start();
        one.stations_bought(1, &[a]);
        assert!(one.players[1].ai_state.missions[0].home.is_some());
        one.players[1].ai_state.list.clear();
        one.stations_bought(1, &[b]);
        assert_eq!(lines(&both, b), lines(&one, b));
        // with nothing before it the same station has other lines in mind
        let (mut alone, ..) = start();
        alone.stations_bought(1, &[b]);
        assert_ne!(lines(&both, b), lines(&alone, b));
    }

    /// A place beyond its reach is listed at once, but worth nothing till the next scoring; one
    /// joined to it already is not worth a line, and that is asked of its first station at each.
    #[test]
    #[ignore = "needs the original game"]
    fn far_places_and_joined_ones_are_worth_no_line() {
        use super::{REACH, REACH_BOUGHT, REACH_FIRST};
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        let home = g.stations_of(1)[0];
        let worth = |g: &Game, reach: f32| {
            let l = &g.players[1].ai_state.list;
            let far = |c: &&super::Candidate| g.place_distance(c.from, c.to) > reach;
            assert_eq!(l.len(), g.ai_places().len() - 1);
            (l.iter().filter(|c| !far(c) && c.score > 0.0).count(), l.iter().filter(|c| far(c) && c.score > 0.0).count())
        };
        for reach in [REACH_FIRST, REACH_BOUGHT] {
            g.players[1].ai_state.list.clear();
            if reach == REACH_BOUGHT {
                g.stations_bought(1, &[home])
            } else {
                g.ai_collect(1, None)
            }
            let (near, far) = worth(&g, reach);
            assert!(near > 0 && far == 0, "{reach}: {near} {far}");
            g.ai_rescore(1);
            assert!(worth(&g, reach).1 > 0);
        }
        // the human's stations make it score them anew
        g.players[1].ai_state.rescore = false;
        g.station_added(g.stations_of(0)[0]);
        assert!(g.players[1].ai_state.rescore);

        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let (a, b) = (g.place_of(0), g.place_of(1));
        // a second station there, on track of its own
        g.start_depot(1, a).unwrap();
        assert!(g.place_of(2) == a && g.net.route(2, 1).is_none());
        let score = |g: &Game, s: usize| g.players[1].ai_state.list.iter().find(|c| (c.station, c.to) == (s, b)).unwrap().score;
        for from in [0, 2] {
            g.players[1].ai_state.missions.clear();
            g.players[1].ai_state.list.clear();
            g.ai_list(1, &[from], REACH);
            assert_eq!(score(&g, from), 0.0);
            g.ai_rescore(1);
            assert_eq!(score(&g, from), 0.0);
        }
        assert!(g.ai_score(1, &g.ai_scale(), a, b, false) > 0.0);
        // when the second one is joined instead, that counts only with our own rules
        g.net.stations.swap(0, 2);
        for on in [false, true] {
            crate::network::set_shaping(on);
            g.ai_rescore(1);
            assert_eq!(score(&g, 2) > 0.0, !on);
        }
    }

    /// A rival's list moves as the original's, so of several connections worth the same both build the
    /// same one. From a game played there (Midwest, ticks 264 to 306): scored again, the best one
    /// built, scored again, and those of the new station added.
    #[test]
    fn of_equal_connections_the_same_comes_first_as_in_the_original() {
        use super::{Candidate, heap};
        let worth = |s, to| match (s, to) {
            (0, 7) => 56.349,
            (1, 3) => 47.903,
            (0, 8) => 33.136,
            (0, 3) => 30.217,
            (0, 52) => 19.915,
            (0, 47) => 9.675,
            (1, 60) => 8.985,
            (0, 49) => 2.657,
            _ => 0.0,
        };
        let c = |s: usize, to: usize| Candidate { score: worth(s, to), from: 0, to, station: s };
        let order = |l: &[Candidate]| l.iter().map(|c| (c.station, c.to)).collect::<Vec<_>>();
        let mut list = [7, 8, 3, 52, 63, 47, 48, 49, 1, 58, 46].map(|q| c(0, q)).to_vec();
        heap::make(&mut list);
        assert_eq!(order(&list), [7, 8, 3, 52, 46, 47, 48, 49, 1, 58, 63].map(|q| (0, q)));
        assert_eq!(heap::take(&mut list, 0).to, 7);
        heap::make(&mut list);
        [0, 3, 46, 48, 52, 58, 60, 63].into_iter().for_each(|q| heap::push(&mut list, c(1, q)));
        let first = [(1, 3), (0, 52), (0, 8), (1, 60), (0, 58), (0, 3), (0, 48), (0, 49), (0, 1)];
        let then = [(0, 46), (1, 0), (0, 47), (1, 46), (1, 48), (1, 52), (1, 58), (0, 63), (1, 63)];
        assert_eq!(order(&list), [first, then].concat());
        // from any place on the list, and the best is always on top
        heap::take(&mut list, 5);
        let scores: Vec<f32> = (0..list.len()).map(|_| heap::take(&mut list, 0).score).collect();
        assert!(scores.is_sorted_by(|a, b| a >= b), "{scores:?}");
    }

    /// How far a rival looks goes by the places on its list of trains: one that sold
    /// its first train and has another looks as far as one with two.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_looks_as_far_as_its_list_of_trains_is_long() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        let far = |g: &mut Game| {
            g.players[1].ai_state.list.clear();
            g.ai_collect(1, None);
            g.players[1].ai_state.list.iter().any(|c| c.score > 0.0 && g.place_distance(c.from, c.to) > super::REACH_FIRST)
        };
        assert!(!far(&mut g));
        g.trains[0].slot = 1;
        assert!(far(&mut g));
    }

    /// A new platform lies on that side of the line already there which the next place is on, and
    /// the line is taken to lead to the end of its piece, however it sets out.
    #[test]
    #[ignore = "needs the original game"]
    fn a_platform_goes_on_the_side_of_the_next_place() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        (g.actor, g.players[1].cash) = (1, super::RICH);
        let s = g.stations_of(1)[0];
        let (net, mut sides) = (g.net.clone(), [0, 0]);
        for (b, turn) in [(false, -0.7f32), (false, 0.7), (true, -0.7), (true, 0.7)] {
            g.net = net.clone();
            let e = g.ai_ends(s)[b as usize];
            let p = g.net.nodes[e.node].pos;
            let to = |h: f32, d: f32| [p[0] + h.cos() * d, p[1] + h.sin() * d];
            let Ok(n) = g.build_track(e.node, crate::network::Target::Point(to(e.out + turn, 5000.0))) else { continue };
            let q = g.net.nodes[n].pieces[0];
            if g.net.pieces.len() != net.pieces.len() + 1 {
                continue;
            }
            // it bends: 2000 along it is not yet as far aside
            let k = g.net.pieces[q].curve.point_at(2000.0);
            let off = (k[1] - p[1]).atan2(k[0] - p[0]) - e.out;
            assert!((crate::network::turn(off, turn)) > 0.2, "{off}");
            let laid = g.net.clone();
            for aside in [-0.1f32, 0.1] {
                g.net = laid.clone();
                let Ok((from, _)) = g.ai_start(s, b, to(e.out + turn + aside, 9000.0)) else { continue };
                let f = g.net.nodes[from].pos;
                let left = e.out.cos() * (f[1] - p[1]) - e.out.sin() * (f[0] - p[0]);
                assert!((left.abs() - super::CLEAR).abs() < 1.0 && (left > 0.0) == (aside > 0.0), "{b} {turn} {aside}: {left}");
                sides[(aside > 0.0) as usize] += 1;
            }
        }
        assert!(sides[0] > 0 && sides[1] > 0, "{sides:?}");
    }

    /// The free track of a railroad lies past the last blocks of its city, and those are wider in Europe.
    #[test]
    #[ignore = "needs the original game"]
    fn the_free_track_keeps_its_distance_from_a_city() {
        for (map, block) in [("US_East", 80.0), ("UK", 105.0)] {
            let mut g = Game::new(World::load_scenario(&install_dir(), map).unwrap());
            let c = (0..g.world.cities.len()).find(|&c| g.world.cities[c].start).unwrap();
            g.start_depot(0, c).unwrap();
            let (m, c) = (g.net.pieces[0].curve.point(0.5), &g.world.cities[c]);
            let far = (m[0] - c.pos[0]).hypot(m[1] - c.pos[1]);
            assert!((far - ((c.level + 3) / 2 + 4) as f32 * block).abs() < 1.0, "{map}: {far}");
        }
    }

    /// A joint is laid however it lies. The first one here is the original's.
    #[test]
    #[ignore = "needs the original game"]
    fn a_joint_is_laid_without_a_question() {
        use crate::network::{Curve, Serves, Target};
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        (g.actor, g.players[1].cash, g.net.builder) = (1, super::RICH, 1);
        let (h, up) = (5.9821467, 0.09459601);
        let track = |g: &mut Game, places: &[([f32; 3], f32)]| -> Vec<(usize, usize)> {
            let nodes: Vec<usize> = places.iter().map(|&(p, h)| g.net.add_node(p, h)).collect();
            let curve = |k: usize| Curve::new(places[k].0, places[k].1, places[k + 1].0, places[k + 1].1).unwrap();
            (1..places.len()).map(|k| (g.net.add_piece(nodes[k - 1], nodes[k], curve(k - 1)), nodes[k])).collect()
        };
        let first = track(&mut g, &[([3253.3855, 1211.3595, 920.46606], h), ([4208.4146, 914.84705, 920.46606], h)])[0];
        let line = [
            ([3282.2954, 1304.4749, 900.0], h),
            ([4237.3247, 1007.9624, 900.0], h),
            ([4853.652, 957.3293, 1083.2155], up),
            ([5129.469, 983.4986, 1083.2155], up),
        ];
        let line = track(&mut g, &line);
        let s = g.net.add_station(&g.world, first.0, Serves::City(0), false);
        g.net.stations[s].extra.push(line[0].0);
        g.net.settle(s);
        let before = g.net.pieces.len();
        g.ai_join(s, line[0].1, line[0].0, 5000.0);
        assert_eq!(g.net.pieces.len(), before + 2, "the line cut, and the joint");
        let joint = &g.net.pieces[before + 1].curve;
        let end = joint.point(1.0);
        assert!(
            (joint.length - 779.40247).abs() < 0.1 && (end[0] - 4979.912).hypot(end[1] - 969.30884) < 0.1,
            "{} long to {end:?}",
            joint.length
        );
        // and one that turns more sharply than other track may
        assert!(g.quote(first.1, Target::Piece(line[1].0, 20.0)).is_err());
        let before = g.net.pieces.len();
        g.ai_join(s, line[0].1, line[0].0, 20.0);
        assert_eq!(g.net.pieces.len(), before + 2, "laid all the same");
    }

    /// A line is priced without the building at its end. Without the money the rival waits, plans
    /// it anew once it is there, and gives it up after 180 s. The next one from the same station
    /// starts at a platform beside the first.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_waits_for_the_money_and_builds_a_platform() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        g.actor = 1;
        let home = g.stations_of(1)[0];
        g.ai_collect(1, None);
        g.companies.iter_mut().for_each(|c| c.held[1] = 0);
        let start = |g: &mut Game| {
            g.players[1].cash = 0;
            g.players[1].ai_state.list.retain(|c| c.station == home);
            while let Some(c) = g.players[1].ai_state.list.first().cloned() {
                g.players[1].ai_state.list.remove(0);
                g.players[1].ai_state.pending = Some((g.ticks, c));
                if g.ai_build(1).is_none() {
                    return g.players[1].ai_state.short.unwrap();
                }
            }
            panic!("no line can be laid");
        };
        let stations = g.net.stations.len();
        for line in 1..3 {
            let price = start(&mut g);
            assert!(price <= super::TRACK_CAP && price % 1000 == 0, "{price}");
            g.ticks += 720;
            assert_eq!(g.ai_build(1), None);
            g.players[1].cash = price;
            assert_eq!(g.ai_build(1), None, "planned anew on the next turn");
            assert_eq!(g.ai_build(1), Some(true));
            assert!(g.players[1].cash < 0, "the building came on top");
            assert_eq!((g.net.stations.len(), g.net.station_tracks(home).len()), (stations + line, line));
            // the depot stands on one straight piece of 1000
            let depot = g.net.stations.last().unwrap();
            assert_eq!(depot.turned, Some(g.net.building_turned(depot.piece, depot.flip)));
            let k = &g.net.pieces[depot.piece].curve;
            assert!((k.length - 1000.0).abs() < 1.0 && (k.heading(0.0) - k.heading(1.0)).abs() < 0.01, "{}", k.length);
        }
        let mid = |q: usize| g.net.pieces[q].curve.point(0.5);
        let t = g.net.station_tracks(home);
        let (a, b) = (mid(t[0]), mid(t[1]));
        assert!(((a[0] - b[0]).hypot(a[1] - b[1]) - super::CLEAR).abs() < 1.0);
        let b_end = g.net.nodes[g.net.pieces[t[0].max(t[1])].b].pos;
        assert!((b_end[2] - 12.0 - g.world.base_at([b_end[0], b_end[1]]).0).abs() < 0.01, "on the map's own ground");
        start(&mut g);
        g.ticks += 721;
        assert_eq!(g.ai_build(1), Some(false));
    }

    /// A second line to the station that the first one leads to starts on its left.
    #[test]
    #[ignore = "needs the original game"]
    fn a_second_line_to_the_same_station_goes_on_the_left() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let first = g.net.station_tracks(0)[0];
        let b_end = g.net.nodes[g.ai_platform_ends(0, first)[1]].pieces.len() > 1;
        let far = g.ai_line_to(0, b_end).unwrap();
        let (_, new) = g.ai_start(0, b_end, [far[0], far[1]]).unwrap();
        let [a, b] = [first, new].map(|q| g.net.pieces[q].curve.point(0.5));
        let h = g.net.pieces[first].curve.heading(0.0);
        let left = (b[1] - a[1]) * h.cos() - (b[0] - a[0]) * h.sin();
        assert!((left - super::CLEAR).abs() < 1.0, "{left}");
        // other track across the place for a third is no hindrance
        let [from, to] = [1.5, 12.0].map(|k| [a[0] - h.sin() * super::CLEAR * k, a[1] + h.cos() * super::CLEAR * k, a[2]]);
        let out = h + std::f32::consts::FRAC_PI_2;
        let ends = (g.net.add_node(from, out + std::f32::consts::PI), g.net.add_node(to, out));
        g.net.add_piece(ends.0, ends.1, crate::network::Curve::new(from, out, to, out).unwrap());
        let (at, crossed) = (g.net.pieces.len(), [2.0 * super::CLEAR * -h.sin(), 2.0 * super::CLEAR * h.cos()]);
        let k = g.net.pieces[first].curve.clone();
        let place = [k.point(0.0), k.point(1.0)].map(|p| [p[0] + crossed[0], p[1] + crossed[1]]);
        assert_eq!(g.ai_platform(place, [h, h]).unwrap(), at);
        assert_eq!(g.net.pieces.len(), at + 1);
    }

    /// A further platform steps aside square to the building as it was put up, whatever has become of
    /// the first platform since.
    #[test]
    #[ignore = "needs the original game"]
    fn a_further_platform_steps_aside_as_the_building_stands() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let (first, flip) = (g.net.station_tracks(0)[0], g.net.stations[0].flip);
        let stands = g.net.building_turned(first, flip) + 0.1;
        g.net.stations[0].turned = Some(stands);
        let b_end = g.net.nodes[g.ai_platform_ends(0, first)[1]].pieces.len() > 1;
        let far = g.ai_line_to(0, b_end).unwrap();
        let (_, new) = g.ai_start(0, b_end, [far[0], far[1]]).unwrap();
        let [a, b] = [first, new].map(|q| g.net.pieces[q].curve.point(0.5));
        let left = if flip { stands } else { stands + std::f32::consts::PI };
        let aside = crate::network::heading_of(b[0] - a[0], b[1] - a[1]);
        assert!((aside - left).cos() > 0.999_999, "{aside} {left}");
    }

    /// Of a line shorter than 750 the first joint goes on to its far end. The second one then starts
    /// from where two ways lead on, and is laid to the left one, the first joint, not to
    /// the line, though that is the older one.
    #[test]
    #[ignore = "needs the original game"]
    fn the_second_joint_of_a_short_line_goes_on_the_first() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        (g.actor, g.players[1].cash) = (1, 10_000_000);
        let (side, over) = (2.326_956, 4.468_036);
        let [near, far] = [[5806.369, 4030.449, 984.0], [6336.358, 3719.7236, 996.0]];
        let track = |g: &mut Game, a: ([f32; 3], f32), b: ([f32; 3], f32), ends: [Option<usize>; 2]| {
            let ends = [
                ends[0].unwrap_or_else(|| g.net.add_node(a.0, a.1 + std::f32::consts::PI)),
                ends[1].unwrap_or_else(|| g.net.add_node(b.0, b.1)),
            ];
            let k = g.net.add_piece(ends[0], ends[1], crate::network::Curve::new(a.0, a.1, b.0, b.1).unwrap());
            g.net.pieces[k].owner = 1;
            (k, ends)
        };
        let (old, _) = track(&mut g, ([5735.44, 3963.551, 995.1658], side), ([5049.307, 4691.0273, 828.0], side), [None; 2]);
        let (new, at) = track(&mut g, (near, side), ([5120.2363, 4757.9253, 816.0], side), [None; 2]);
        let (line, on) = track(&mut g, (near, side + std::f32::consts::PI), (far, over), [Some(at[0]), None]);
        let (there, _) = track(&mut g, (far, over), ([5973.465, 2264.2825, 1044.0], over), [Some(on[1]), None]);
        let (first, _) = track(&mut g, ([6430.9614, 3696.1355, 1013.3193], over), ([6068.068, 2240.694, 1061.3], over), [None; 2]);
        for (platform, extra) in [(old, new), (first, there)] {
            let mut s = crate::network::Station::new("", platform, crate::network::Serves::City(0));
            (s.owner, s.extra) = (1, vec![extra]);
            g.net.stations.push(s);
        }
        let long = g.net.pieces[line].curve.length;
        g.ai_join(0, at[0], new, long);
        assert_eq!((g.net.pieces.len(), g.net.pieces[5].b), (6, on[1]));
        g.ai_join(1, on[1], there, long);
        assert_eq!(g.net.pieces.len(), 8);
        let end = g.net.nodes[g.net.pieces[7].b].pos;
        assert!((end[0] - 5769.66).hypot(end[1] - 3935.1) < 1.0, "{end:?}");
    }

    /// What a line costs is asked before whether it can be laid: a rival without the
    /// money saves up for one that cannot be, and gives it up only once it has it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_line_that_cannot_be_laid_is_found_out_with_the_money() {
        use crate::network::Curve;
        use crate::structures::{Kind, Span};
        let world = World::load_us_east(&install_dir()).unwrap();
        // a rival at the start of a game, and a bridge of another railroad across the middle of `way`
        let fresh = |cash: i64, way: Option<&Curve>| {
            let mut g = Game::new(world.clone());
            g.add_ai(1);
            g.start_cities(None);
            g.actor = 1;
            g.ai_collect(1, None);
            g.companies.iter_mut().for_each(|c| c.held[1] = 0);
            g.players[1].cash = cash;
            if let Some(c) = way {
                let (p, h) = (c.point(0.5), c.heading(0.5) + std::f32::consts::FRAC_PI_2);
                let [a, b] = [-1000.0, 1000.0].map(|k| [p[0] + k * h.cos(), p[1] + k * h.sin(), p[2]]);
                let ends = (g.net.add_node(a, h + std::f32::consts::PI), g.net.add_node(b, h));
                let k = g.net.add_piece(ends.0, ends.1, Curve::new(a, h, b, h).unwrap());
                (g.net.pieces[k].owner, g.net.pieces[k].spans) =
                    (0, vec![Span { kind: Kind::Bridge, ty: 0, start: 0.0, pieces: vec![0; 100], cost: 0, side: 0 }]);
            }
            g
        };
        let list = fresh(0, None).players[1].ai_state.list.clone();
        let blocked = |c: &super::Candidate| {
            let mut g = fresh(super::RICH, None);
            let track = g.net.pieces.len();
            (g.ai_try(1, c) == Some(true)).then_some(())?;
            let way = g.net.pieces[track..].iter().map(|p| p.curve.clone()).max_by(|a, b| a.length.total_cmp(&b.length))?;
            (fresh(super::RICH, Some(&way)).ai_try(1, c) == Some(false)).then_some(way)
        };
        let (c, way) = list.iter().find_map(|c| Some((c, blocked(c)?))).expect("a line with a bridge in its way");
        let mut g = fresh(0, Some(&way));
        assert_eq!(g.ai_try(1, c), None);
        let price = g.players[1].ai_state.short.unwrap();
        assert!(price > 0 && price <= super::TRACK_CAP);
        let track = g.net.pieces.len();
        g.players[1].cash = price - 1;
        assert_eq!((g.ai_try(1, c), g.players[1].ai_state.short), (None, Some(price)));
        g.players[1].cash = price;
        assert_eq!((g.ai_try(1, c), g.players[1].ai_state.short), (None, None));
        assert_eq!(g.ai_try(1, c), Some(false));
        assert_eq!(g.net.pieces.len(), track);
        // one that runs into debt for it does not wait: with the money it asks and gives up, without
        // it builds the line as it is
        for (cash, built) in [(price, false), (0, true)] {
            let mut g = fresh(cash, Some(&way));
            g.players[1].ai_state.debt = true;
            assert_eq!(g.ai_try(1, c), Some(built), "{cash} of {price}");
            assert_eq!(g.net.pieces.len() > track, built);
        }
    }

    /// A place where no track can lie will do for the depot of a rival that has not the money for that
    /// track.
    #[test]
    #[ignore = "needs the original game"]
    fn a_place_too_steep_for_a_depot_will_do_without_the_money() {
        let mut world = World::load_us_east(&install_dir()).unwrap();
        let fresh = |world: &World, cash: i64, debt: bool| {
            let mut g = Game::new(world.clone());
            g.add_ai(1);
            g.start_cities(None);
            g.actor = 1;
            g.ai_collect(1, None);
            g.companies.iter_mut().for_each(|c| c.held[1] = 0);
            (g.players[1].cash, g.players[1].ai_state.debt) = (cash, debt);
            g
        };
        let depot = |g: &Game| {
            let k = &g.net.pieces[g.net.stations.last().unwrap().piece].curve;
            [k.point(0.0), k.point(1.0)]
        };
        let list = fresh(&world, 0, false).players[1].ai_state.list.clone();
        let (c, [a, b]) = list
            .iter()
            .find_map(|c| {
                let mut g = fresh(&world, super::RICH, false);
                let before = g.net.stations.len();
                (g.ai_try(1, c) == Some(true) && g.net.stations.len() > before).then(|| (c.clone(), depot(&g)))
            })
            .unwrap();
        // a hill at one end of it
        let (top, grid) = (world.to_grid([b[0], b[1]]), world.grid);
        for (col, row) in (0..grid).flat_map(|c| (0..grid).map(move |r| (c, r))) {
            if (col as f32 - top[0]).hypot(row as f32 - top[1]) < 5.0 {
                let k = world.index(col, row);
                world.source[k] = (a[2] / 12.0) as u8 + 70;
            }
        }
        let same = |g: &Game| {
            let d = depot(g);
            [(d[0], a), (d[1], b)].iter().all(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]) < 1.0)
        };
        let mut rich = fresh(&world, super::RICH, false);
        assert!(rich.ai_try(1, &c) == Some(false) || !same(&rich), "too steep");
        let mut poor = fresh(&world, 0, true);
        assert_eq!(poor.ai_try(1, &c), Some(true));
        assert!(same(&poor), "{:?} beside {a:?} {b:?}", depot(&poor));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn ai_nearest_mission_completes_once_target_connected() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let a = g.place_of(0);
        let b = g.place_of(1);
        let good = g.ai_known(&[], true).makes[a].trailing_zeros() as usize;
        g.players[1].ai_state.missions.clear();
        g.ai_add_mission(1, good, 10_000.0, Some(b), false);
        assert_ne!(a, b);
        g.ai_update_missions(1, None);
        assert!(!g.players[1].ai_state.missions[0].done, "no train is meant for it yet");
        g.ai_reached(1, 0, 1);
        assert!(g.players[1].ai_state.missions[0].done);
    }
}
