//! What a train brings a railroad in a year: the forecasts our smarter rivals go by (`ways::smart`).
//! The original's look at the dearest good two places trade and buy the newest engine (`ai.rs`);
//! here a round is reckoned the way it will run: what its stops make that nobody fetches yet, how
//! many cars the engine pulls and how fast, how long the stops take, how full the track is, what is
//! worked up on the way and sold on, where the prices go, and the upkeep. By that a rival weighs a
//! train, a line, a second track and a bigger station against each other, and looks its trains over.

use crate::economy::CAR_LOAD;
use crate::game::Game;
use crate::network::Network;
use crate::train::{MAX_STOPS, StopPlan};
use crate::ways::{Rail, Run, back, run_of};
use crate::world::Engine;

/// Ticks in a year.
const YEAR: f32 = 192.0;
/// Part of an engine's price that a year of its service wears off.
const WEAR: f32 = 0.067;
/// What a rival's money has to bring in a year at least, as a part of it.
const RETURN: f32 = 0.08;
/// Part of the year others may be on a section of track for one more train to find room there.
const FULL: f32 = 0.6;
/// Cash with which a rival is well off, and content with less.
const WELL_OFF: f32 = 300_000.0;
/// Ticks a train has to show what its round is worth.
const TRIAL: u32 = 480;
/// Years a rival waits for the money for its plan; for more it borrows.
const PATIENCE: f32 = 5.0;
/// Years a rival looks for a line that pays. After them it takes the least bad one for its first
/// train, and goes so far into debt for it.
const TRIES: f32 = 3.0;
const CREDIT: f32 = 1_000_000.0;
/// Stations a rival thinks of for one more stop of a round.
const NEAR: usize = 8;
/// Rounds a rival looks at in one go for lines yet to be built.
const LOOKS: usize = 1_500;
/// Steps a train takes at 60 mph for a unit of a line yet to be built, bends counted in, and how
/// much such a line climbs.
const PACE: f32 = 1.15 / (60.0 * crate::ways::PER_STEP);
const RISE: f32 = 0.02;

/// What there is to trade at a place: a city with its industries, or an industry on its own.
#[derive(Clone, Debug, Default)]
struct Place {
    /// What it makes out of nothing: the good, loads a year, and how many it stores.
    raw: Vec<(usize, f32, f32)>,
    /// What it works up: the good, what comes of it, how much of that a load gives, and the loads
    /// a year it gets through at most.
    works: Vec<(usize, usize, f32, f32)>,
    /// What came of the goods brought there in the last year: the good, loads, and how many it
    /// stores.
    made: Vec<(usize, f32, f32)>,
    /// A bit for each good it takes.
    takes: u64,
    /// Goods the railroad is paid a share for, as it holds the industry they go to.
    shares: Vec<(usize, f32)>,
}

/// A stop of a round as the forecast sees it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Halt {
    place: usize,
    /// Its station; none where that is yet to be built.
    station: Option<usize>,
    at: [f32; 3],
    /// Ticks each car takes there, those that the loader of an industry works on one besides, and
    /// what the station adds for passengers and mail.
    turn: f32,
    loader: f32,
    more: f32,
    /// What the railroad's other trains lose for a tick a year that one stands there.
    harm: f32,
}

/// The way from a stop to the next one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Leg {
    /// Steps a train takes at 60 mph, bends and waiting for others counted in; endless where no
    /// track leads there.
    long: f32,
    /// How much it climbs, by what slows a train (`Train::step`).
    rise: f32,
    /// What the railroad's other trains lose when one goes there once a year at 60 mph.
    harm: f32,
}

/// A line yet to be built, `far` units long.
fn line(far: f32) -> Leg {
    Leg { long: far * PACE, rise: RISE, harm: 0.0 }
}

impl Leg {
    /// One way after the other.
    fn and(self, o: Leg) -> Leg {
        let long = self.long + o.long;
        Leg { long, rise: (self.rise * self.long + o.rise * o.long) / long.max(0.01), harm: self.harm + o.harm }
    }
}

/// The track of a railroad by sections, on which no train can pass another one: how much of the
/// year some train of its own is there, and what those trains earn while they are.
#[derive(Clone, Debug, Default)]
struct Lines {
    /// Section of each piece.
    section: Vec<usize>,
    /// Steps at 60 mph and climb of each run.
    flat: Vec<f32>,
    rise: Vec<f32>,
    busy: Vec<f32>,
    stake: Vec<f32>,
}

impl Lines {
    fn new(net: &Network, rail: &Rail, p: usize) -> Self {
        let n = net.pieces.len();
        let mut platform = vec![false; n];
        for s in (0..net.stations.len()).filter(|&s| net.stations[s].owner == p) {
            net.station_tracks(s).into_iter().for_each(|q| platform[q] = true);
        }
        let mut of: Vec<usize> = (0..n).collect();
        fn root(of: &mut [usize], mut q: usize) -> usize {
            while of[q] != q {
                of[q] = of[of[q]];
                q = of[q];
            }
            q
        }
        for node in &net.nodes {
            if let [a, b] = node.pieces[..]
                && net.pieces[a].owner == p
                && !platform[a]
                && !platform[b]
            {
                let (a, b) = (root(&mut of, a), root(&mut of, b));
                of[a] = b;
            }
        }
        let section = (0..n).map(|q| root(&mut of, q)).collect();
        let (mut flat, mut rise) = (vec![0.0; 2 * n], vec![0.0; 2 * n]);
        for q in (0..n).filter(|&q| net.pieces[q].owner == p) {
            for (r, k) in [(run_of((q, true)), 1.0), (run_of((q, false)), -1.0)] {
                flat[r] = rail.steps(net, r, |_| 60.0);
                let lies = &rail.lies[q];
                rise[r] = lies.iter().map(|l| (k * l.pitch).clamp(-0.02, 0.5)).sum::<f32>() / lies.len().max(1) as f32;
            }
        }
        Self { section, flat, rise, busy: vec![0.0; n], stake: vec![0.0; n] }
    }

    /// Part of the year section `s` is free of others: for a train that is there already for `own`
    /// of it, or for a new one, which finds no room where little is left.
    fn free(&self, s: usize, own: Option<&[(usize, f32)]>) -> f32 {
        match own {
            Some(own) => 1.0 - (self.busy[s] - own.iter().find(|o| o.0 == s).map_or(0.0, |o| o.1)).clamp(0.0, 0.9),
            None if self.busy[s] > FULL => 0.0,
            None => 1.0 - self.busy[s],
        }
    }

    /// Time for run `r`, waiting for others counted in.
    fn time(&self, r: Run, own: Option<&[(usize, f32)]>) -> f32 {
        self.flat[r].max(0.001) / self.free(self.section[r / 2], own)
    }

    /// The way over `runs` for a new train, or for one with its `own` part of the traffic.
    fn leg(&self, runs: &[Run], own: Option<&[(usize, f32)]>) -> Leg {
        let mut leg = Leg { long: 0.0, rise: 0.0, harm: 0.0 };
        let mut all = 0.0;
        for &r in runs {
            let s = self.section[r / 2];
            leg.long += self.time(r, own);
            all += self.flat[r];
            leg.rise += self.flat[r] * self.rise[r];
            leg.harm += self.flat[r] / YEAR * self.stake[s] / self.free(s, own).max(0.05);
        }
        leg.rise /= all.max(0.01);
        leg
    }
}

/// A train on its round: the ways between its stops, and the part of the year it is on each
/// section.
struct Runner {
    train: usize,
    stops: Vec<Halt>,
    ways: Vec<Vec<Run>>,
    flows: Vec<Flow>,
    /// Its cars at each stop; none for a rival's, which takes what there is.
    plan: Option<Vec<StopPlan>>,
    own: Vec<(usize, f32)>,
    outlook: Outlook,
}

/// Loads of a good that go from one stop to another in a year.
#[derive(Clone, Copy, Debug)]
struct Flow {
    from: usize,
    to: usize,
    good: usize,
    loads: f32,
    /// The most that lies there for one visit.
    store: f32,
    /// Pay for a load, and what comes of it for other trains and shares.
    price: f32,
    beside: f32,
}

impl Flow {
    /// Whether it is on the train between stop `m` of `n` and the next.
    fn aboard(&self, m: usize, n: usize) -> bool {
        (m + n - self.from) % n < (self.to + n - self.from) % n
    }
}

/// What an engine would do with a train on a route that is being planned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    /// Miles an hour with all its cars full, on the flat.
    pub speed: f32,
    /// What it takes and costs in a year, and what that leaves when the price is spread over its life.
    pub income: f32,
    pub upkeep: f32,
    pub leaves: f32,
    /// How much of what there is to carry it takes.
    pub part: f32,
}

/// What a train makes in a year.
#[derive(Clone, Debug, Default)]
pub(crate) struct Outlook {
    /// Pay for its loads, and what comes of them for the others and the shares.
    pub income: f32,
    pub beside: f32,
    pub upkeep: f32,
    /// What the others lose by its being in their way.
    pub harm: f32,
    pub rounds: f32,
    /// Loads it brings of each flow, and its time on each leg and at each stop.
    loads: Vec<f32>,
    run: [f32; MAX_STOPS],
    stand: [f32; MAX_STOPS],
}

/// What the forecasts for railroad `p` go by, worked out once for all of them.
pub(crate) struct Trade {
    p: usize,
    price: Vec<f32>,
    /// The market of each good: what its price goes by (`Trade::later`).
    market: Vec<Demand>,
    class: Vec<usize>,
    places: Vec<Place>,
    /// The trains that call at each place: number, owner, and the goods they can bring on from there.
    calls: Vec<Vec<(usize, usize, u64)>>,
    /// What the railroad's trains carry off from each place in a year: train, good, loads.
    carried: Vec<Vec<(usize, usize, f32)>>,
    lines: Lines,
    runners: Vec<Runner>,
    /// Factor of its patents on power and uphill, of the upkeep and of the price of engines.
    power: f32,
    uphill: f32,
    keep: f32,
    buy: f32,
    /// Loads a year by which the demand for each good grows over the whole map.
    demand: f32,
}

/// Demand for a good over the whole map, and how much of it is brought in a year.
#[derive(Clone, Copy, Debug)]
struct Demand {
    supply: f32,
    demand: f32,
    most: f32,
    brought: f32,
    /// The dearest price as a part of the cheapest.
    range: f32,
}

/// What the pay for passengers and mail is multiplied by for the way and the time (`receipt`).
fn haste(class: usize, far: f32, steps: f32) -> f32 {
    let rate = far / steps.max(1.0);
    if class == 0 { 1.1 * 0.045 * rate } else { (far * 0.001 + rate * 0.1) * 0.2 }
}

impl Trade {
    /// Price of good `g` over the years to come when `more` loads a year are brought besides what
    /// is brought now: demand for each good grows by 3.2 loads a year over the whole map, so what
    /// everybody carries gets cheap.
    fn later(&self, g: usize, more: f32) -> f32 {
        let m = &self.market[g];
        if m.most <= 0.0 {
            return self.price[g];
        }
        let pace = self.demand - m.brought - more;
        let at = |years: f32| {
            let demand = (m.demand + pace * years).clamp(0.0, m.most);
            1.0 + (m.range - 1.0) * (0.5 + (demand - m.supply) / m.most).clamp(0.0, 1.0)
        };
        self.price[g] * (at(2.0) + at(5.0) + at(10.0)) / (3.0 * at(0.0))
    }

    /// How much of good `g` made at place `q` waits for a train of the railroad: what others leave
    /// it, less what its own trains carry off; for a train that runs its share. Number `but` is
    /// that train, or one that would leave its round.
    fn left(&self, q: usize, g: usize, but: Option<usize>, runs: bool) -> f32 {
        let (mut mine, mut others) = (0, 0);
        for c in self.calls[q].iter().filter(|c| c.2 >> g & 1 == 1 && Some(c.0) != but) {
            if c.1 == self.p {
                mine += 1;
            } else {
                others += 1;
            }
        }
        if runs {
            return 1.0 / (1 + mine + others) as f32;
        }
        let here = &self.places[q];
        let all: f32 = here.raw.iter().chain(&here.made).filter(|x| x.0 == g).map(|x| x.1).sum();
        let own: f32 = self.carried[q].iter().filter(|x| x.1 == g && Some(x.0) != but).map(|x| x.2).sum();
        (1.0 / (1 + others) as f32 - own / all.max(0.01)).max(0.0)
    }

    /// What goes round with a train that calls at `stops`, the dearest first: one that runs there
    /// already (number `but`), or a new one.
    fn flows(&self, stops: &[Halt], but: Option<usize>, runs: bool) -> Vec<Flow> {
        let n = stops.len();
        let visits = |q: usize| stops.iter().filter(|s| s.place == q).count() as f32;
        let mut open: Vec<(usize, usize, f32, f32, u32)> = Vec::new();
        for (k, s) in stops.iter().enumerate() {
            let here = &self.places[s.place];
            for &(g, loads, store) in here.raw.iter().chain(&here.made) {
                open.push((k, g, loads * self.left(s.place, g, but, runs) / visits(s.place), store, 0));
            }
        }
        let mut flows: Vec<Flow> = Vec::new();
        while let Some((k, g, loads, store, depth)) = open.pop() {
            let taker =
                (1..n).map(|m| (k + m) % n).find(|&m| stops[m].place != stops[k].place && self.places[stops[m].place].takes >> g & 1 == 1);
            let Some(to) = taker.filter(|_| loads > 0.02) else { continue };
            let there = &self.places[stops[to].place];
            let price = if runs { self.price[g] } else { self.later(g, loads) };
            let mut beside = there.shares.iter().find(|s| s.0 == g).map_or(0.0, |s| s.1 * price);
            if let Some(&(_, made, ratio, most)) = there.works.iter().find(|w| w.0 == g) {
                let already = there.made.iter().find(|m| m.0 == made).map_or(0.0, |m| m.1);
                // what the works have time for beside what is brought there now
                let most = if runs { most } else { (most - already / ratio.max(0.01)).max(0.0) };
                let on = ratio * (most / loads).min(1.0);
                let fetched = self.calls[stops[to].place].iter().any(|c| c.1 == self.p && Some(c.0) != but && c.2 >> made & 1 == 1);
                if fetched {
                    // another train of its own takes it on
                    beside += 0.5 * on * self.price[made];
                } else if depth < 4 && !(runs && already > 0.3 * loads * on) {
                    open.push((to, made, loads * on, f32::INFINITY, depth + 1));
                }
            }
            flows.push(Flow { from: k, to, good: g, loads, store, price, beside });
        }
        flows.sort_by(|a, b| (b.price + b.beside).total_cmp(&(a.price + a.beside)));
        flows
    }

    /// Upkeep of an engine in a year, over some 15 of them.
    fn upkeep(&self, e: &Engine) -> f32 {
        YEAR / 40.0 * (e.maintenance as f32 + 700.0 * e.wear) * self.keep
    }

    /// A year of a train with engine `e` that carries `flows` round `stops`, `legs` steps apart for
    /// an ordinary train, in the cars of its `plan`, or in as many as are good for it.
    fn year(&self, e: &Engine, stops: &[Halt], legs: &[Leg], flows: &[Flow], plan: Option<&[StopPlan]>) -> Outlook {
        let n = stops.len();
        let most = (2 + (e.power / 2.0) as usize).min(8) as f32;
        let floor = (3.4 + 2.1 * ((e.power - 2.0) * 0.2).min(1.0)) * e.max_speed;
        let speed = |load: f32| crate::train::engine_speed_with(e, 500, load, 0.0, self.power).max(5.0);
        let on_way = |load: f32, rise: f32| {
            let drag = 10.0 * rise * load * if rise > 0.0 { self.uphill } else { 1.0 };
            crate::train::engine_speed_with(e, 500, load, drag, self.power).max(5.0)
        };
        let mut out = Outlook { upkeep: self.upkeep(e), rounds: 1.0, ..Default::default() };
        let mut took: Vec<(usize, f32)> = Vec::with_capacity(flows.len());
        let mut next = 1.0f32;
        // a train that waits for its cars to fill gets round no more often than that takes
        let mut often = f32::INFINITY;
        for _ in 0..5 {
            let rounds = next;
            let (mut cars, mut load) = ([0.0f32; MAX_STOPS], [0.0f32; MAX_STOPS]);
            let (mut moved, mut put) = ([0.0f32; MAX_STOPS], [0.0f32; MAX_STOPS]);
            took.clear();
            for (f, x) in flows.iter().enumerate() {
                let class = self.class[x.good].min(4);
                if e.passengers_and_mail_only && class > 1 {
                    continue;
                }
                let span = || (0..n).map(|m| (x.from + m) % n).take_while(|&m| m != x.to);
                let each = (x.loads / rounds).min(x.store);
                if let Some(plan) = plan {
                    // the cars of that good, less those dearer loads of it are in
                    let full =
                        |m: usize| took.iter().filter(|t| flows[t.0].good == x.good && flows[t.0].aboard(m, n)).map(|t| t.1).sum::<f32>();
                    let room = span().map(|m| plan[m].with_good(x.good) as f32 - full(m)).fold(f32::INFINITY, f32::min);
                    if room < 0.01 {
                        continue;
                    }
                    let part = if plan[x.from].wait_full { room } else { each.min(room) };
                    if plan[x.from].wait_full {
                        often = often.min(x.loads / room);
                    }
                    let c = (part + 0.4).min(room);
                    span().for_each(|m| load[m] += part * CAR_LOAD[class]);
                    moved[x.from] += c;
                    moved[x.to] += c;
                    put[x.from] += c;
                    took.push((f, part));
                    continue;
                }
                let room = span().map(|m| most - cars[m]).fold(most, f32::min);
                let heavy = span().map(|m| load[m]).fold(0.0, f32::max);
                let mut c = (each + 0.4).max(1.0).min(room);
                while c >= 1.0 && speed(heavy + c.min(each) * CAR_LOAD[class]) < floor {
                    c -= 1.0;
                }
                if c < 1.0 {
                    continue;
                }
                let part = each.min(c);
                for m in span() {
                    cars[m] += c;
                    load[m] += part * CAR_LOAD[class];
                }
                moved[x.from] += c;
                moved[x.to] += c;
                took.push((f, part));
            }
            for m in 0..n {
                let v = on_way(load[m], legs[m].rise);
                let slow = 60.0 / v;
                if let Some(plan) = plan {
                    // each car that is unloaded, dropped, coupled or loaded, one after another
                    let cars = moved[m] + changed(&plan[(m + n - 1) % n], &plan[m]) as f32;
                    out.run[m] = legs[m].long * slow + 4.0 + 0.04 * v;
                    out.stand[m] = (stops[m].turn + 1.0) * cars + stops[m].loader * put[m] + if put[m] > 0.0 { 5.0 } else { 2.0 };
                    continue;
                }
                out.run[m] = legs[m].long * if slow < 1.0 { slow.powf(0.8) } else { slow } + 4.0 + 0.1 * v;
                // each car is unloaded or loaded, and coupled or dropped where the next goods are others
                out.stand[m] = 1.7 * moved[m] * (stops[m].turn + 2.0) + 8.0;
            }
            out.rounds = rounds;
            next = (0.5 * (rounds + YEAR / (0..n).map(|m| out.run[m] + out.stand[m]).sum::<f32>())).min(often).max(0.01);
        }
        let rounds = out.rounds;
        out.loads = vec![0.0; flows.len()];
        for &(f, part) in &took {
            let x = &flows[f];
            let class = self.class[x.good];
            let pay = if class > 1 {
                1.0
            } else {
                let legs = (0..n).map(|m| (x.from + m) % n).take_while(|&m| m != x.to);
                let steps = legs.map(|m| out.run[m] + if m == x.from { 0.5 * out.stand[m] } else { out.stand[m] }).sum();
                let (a, b) = (stops[x.from].at, stops[x.to].at);
                let far = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                haste(class, far, steps) * stops[x.to].more
            };
            out.income += part * rounds * x.price * pay;
            out.beside += part * rounds * x.beside;
            out.loads[f] = part * rounds;
        }
        out.harm = rounds * (0..n).map(|m| legs[m].harm * out.run[m] / legs[m].long.max(1.0) + stops[m].harm * out.stand[m]).sum::<f32>();
        out
    }
}

/// What a dollar a year is worth now for so many years, when money has to bring `RETURN`.
fn years_worth(years: f32) -> f32 {
    (1.0 - (1.0 + RETURN).powf(-years)) / RETURN
}

impl Game {
    /// Whether a train of railroad `p` calls where industry `i` stands.
    pub(crate) fn calls_at_industry(&self, p: usize, i: usize) -> bool {
        let at = self.world.industries[i].city.unwrap_or(self.world.cities.len() + i);
        self.trains.iter().any(|t| t.owner == p && t.stops.iter().any(|&s| self.place_of(s) == at))
    }

    /// The most rival `p` should give in auction `a`: what the thing brings it over the years, less
    /// the more others bid, for the winner is mostly the one that thought too well of it.
    pub(crate) fn auction_worth(&mut self, p: usize, a: &crate::game::Auction) -> f32 {
        let end = self.goals.end_year;
        let left = if end > self.calendar.year { (end - self.calendar.year) as f32 } else { f32::MAX };
        let (own, doubt) = match a.patent {
            Some(k) => (self.patent_gain(p, k) * years_worth(left.min(crate::events::PATENT_MONTHS as f32 / 12.0)), 0.1),
            None => {
                let yearly = self.producers[self.world.cities.len() + a.industry].yearly(self.calendar.month) as f32;
                (self.industry_value(a.industry) as f32 + yearly * years_worth(left.min(10.0)), 0.25)
            }
        };
        let bidders = (0..self.players.len())
            .filter(|&q| !self.players[q].out && (!self.players[q].ai || self.trains.iter().any(|t| t.owner == q)))
            .count()
            .max(1) as f32;
        own * (1.0 - doubt * (bidders - 1.0) / (bidders + 1.0))
    }

    /// What patent `k` would bring rival `p` in a year: by the forecast for its trains with it and
    /// without, and by what it lays in a year.
    fn patent_gain(&mut self, p: usize, k: usize) -> f32 {
        use crate::events::{BRIDGE_COST, Held, TRACK_COST, TUNNEL_COST};
        let patent = &self.world.patents[k];
        if [TRACK_COST, BRIDGE_COST, TUNNEL_COST].contains(&patent.kind) {
            let kind = patent.kind;
            let raw = |x: &crate::network::Piece| -> f32 {
                let of = |k| x.spans.iter().filter(|s| s.kind == k).map(|s| s.cost as f32).sum::<f32>();
                match kind {
                    TRACK_COST => x.curve.length * 30.0,
                    BRIDGE_COST => of(crate::structures::Kind::Bridge),
                    _ => of(crate::structures::Kind::Tunnel),
                }
            };
            let laid: f32 = self.net.pieces.iter().filter(|x| x.owner == p).map(raw).sum();
            return laid / (self.ticks as f32 / YEAR).max(3.0) * (1.0 - patent.modifier).max(0.0);
        }
        let earns =
            |g: &Self| -> f32 { g.trade(p, None).runners.iter().map(|r| r.outlook.income + r.outlook.beside - r.outlook.upkeep).sum() };
        let without = earns(self);
        self.events.held.push(Held { patent: k, owner: p, left: 1 });
        let with = earns(self);
        self.events.held.pop();
        // (it goes on growing while it has the patent)
        1.5 * (with - without).max(0.0)
    }
}

impl Game {
    /// What railroad `p` goes by for its forecasts, as if train `without` were not there.
    pub(crate) fn trade(&self, p: usize, without: Option<usize>) -> Trade {
        let (mut places, calls) = self.trade_places(p, without);
        let level = self.level_of(p);
        let goods = 0..self.world.goods.len();
        let market = |g: usize| {
            let (m, good) = (&self.markets[g], &self.world.goods[g]);
            Demand { supply: m.a, demand: m.b, most: m.c, brought: m.brought, range: (good.max_price / good.min_price.max(1.0)).max(1.0) }
        };
        let mut market: Vec<Demand> = goods.clone().map(market).collect();
        // without the train neither what it brings is brought, nor what comes of that made
        if let Some(r) = without.and_then(|i| self.trade(p, None).runners.into_iter().find(|r| r.train == i)) {
            let since = self.settled(r.train) as f32;
            for (x, &loads) in r.flows.iter().zip(&r.outlook.loads) {
                let (m, there) = (&mut market[x.good], &mut places[r.stops[x.to].place]);
                m.brought = (m.brought - loads * (1.0 - (-since / 384.0).exp())).max(0.0);
                for &(_, made, ratio, _) in there.works.iter().filter(|w| w.0 == x.good) {
                    let less = loads * ratio * (1.0 - (-since / YEAR).exp());
                    there.made.iter_mut().filter(|m| m.0 == made).for_each(|m| m.1 = (m.1 - less).max(0.0));
                }
            }
        }
        let mut trade = Trade {
            p,
            price: goods.clone().map(|g| self.price_for(p, g) as f32).collect(),
            market,
            class: goods.map(|g| self.world.goods[g].class as usize).collect(),
            carried: vec![Vec::new(); places.len()],
            places,
            calls,
            lines: Lines::new(&self.net, &self.net.rail(), p),
            runners: Vec::new(),
            power: self.patent_mod(p, crate::events::LOCO_POWER),
            uphill: self.uphill(p),
            keep: level.train_maint * self.patent_mod(p, crate::events::MAINTENANCE),
            buy: level.train_cost,
            demand: crate::economy::DEMAND_PER_TICK * YEAR * self.rules.demand,
        };
        self.run_trains(&mut trade, without);
        trade
    }

    /// Ticks since train `i` got its round.
    fn settled(&self, i: usize) -> u32 {
        self.trains[i].counter.saturating_sub(self.trains[i].reviewed * self.calendar.turns)
    }

    /// What train `i` took in a year over the last two; of 192 ticks, however long the months are.
    fn took(&self, i: usize) -> f32 {
        let months = (2 * YEAR as u32 / self.calendar.turns).clamp(1, 59);
        let (took, _) = self.trains[i].stats.last_months(self.calendar.slot(), months as usize);
        took as f32 / (months * self.calendar.turns) as f32 * YEAR
    }

    /// What train `i` took in the last year, when that is less than a quarter of what it did before:
    /// it is stuck, or there is nothing left to carry.
    fn sank(&self, i: usize) -> Option<f32> {
        if self.settled(i) < TRIAL {
            return None;
        }
        let year = (YEAR as usize / self.calendar.turns as usize).clamp(1, 20);
        let took = |months: usize| self.trains[i].stats.last_months(self.calendar.slot(), months).0;
        let (last, before) = (took(year), (took(3 * year) - took(year)) / 2);
        (before > 10_000 && 4 * last < before).then_some(last as f32)
    }

    /// What the places make and take, and who calls there.
    fn trade_places(&self, p: usize, without: Option<usize>) -> (Vec<Place>, Vec<Vec<(usize, usize, u64)>>) {
        let n = self.world.cities.len();
        let years = self.calendar.year.saturating_sub(self.world.first_year);
        let boost = crate::economy::production_multiplier(years) * self.rules.production;
        let mut places = vec![Place::default(); self.producers.len()];
        for (q, pr) in self.producers.iter().enumerate() {
            let at = q.checked_sub(n).and_then(|i| self.world.industries[i].city).unwrap_or(q);
            let place = &mut places[at];
            let rate = (pr.level as f32 / 3.0 * 0.25 + 0.2) * boost * 0.05 * YEAR;
            let share = ((pr.level as f32 + 1.0) * 0.15 + 0.05) * self.rules.shares[self.side(pr.holder.unwrap_or(0))];
            let worked = pr.recipes.iter().filter(|r| r.input.is_some() && r.output.is_some()).count().max(1) as f32;
            // what was brought there in the last year, by what the industry was credited for it: an
            // older game has not counted what the works made
            let paid = if q < n {
                0.0
            } else {
                pr.yearly(self.calendar.month) as f32 / (12.0 * self.calendar.turns as f32) * YEAR / share.max(0.01) / worked
            };
            for r in &pr.recipes {
                if let Some(g) = r.input {
                    place.takes |= 1 << g;
                    if pr.holder == Some(p) && !place.shares.iter().any(|s| s.0 == g) {
                        place.shares.push((g, share));
                    }
                }
                match (r.input, r.output) {
                    (None, Some(g)) => place.raw.push((g, rate * r.ratio, r.max)),
                    (Some(g), Some(made)) => {
                        place.works.push((g, made, r.ratio, rate));
                        // (what lies there still to be worked up counts too)
                        let loads = (r.worked.max(paid / self.price_for(p, g).max(1) as f32) + r.stock_in / 3.0).min(rate) * r.ratio;
                        if loads > 0.05 {
                            place.made.push((made, loads, r.max));
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut calls = vec![Vec::new(); places.len()];
        for (i, t) in self.trains.iter().enumerate().filter(|t| Some(t.0) != without) {
            let mut at: Vec<usize> = t.stops.iter().map(|&s| self.place_of(s)).collect();
            at.sort_unstable();
            at.dedup();
            for &q in &at {
                let goods = at.iter().filter(|&&o| o != q).fold(0, |m, &o| m | places[o].takes);
                calls[q].push((i, t.owner, goods));
            }
        }
        (places, calls)
    }

    /// The trains of the railroad on their rounds: what they carry, and how much they are in each
    /// other's way. Each takes the way that is quickest with those before it on theirs.
    fn run_trains(&self, trade: &mut Trade, without: Option<usize>) {
        let rail = self.net.rail();
        let size = trade.lines.section.len();
        let mut runners: Vec<Runner> = Vec::new();
        for (i, t) in self.trains.iter().enumerate().filter(|&(i, t)| t.owner == trade.p && Some(i) != without) {
            let n = t.stops.len();
            let time: Vec<f32> =
                (0..2 * size).map(|r| trade.lines.time(r, Some(&[])) * (1.0 + 6.0 * trade.lines.rise[r].max(0.0))).collect();
            let ways: Option<Vec<Vec<Run>>> = (0..n)
                .map(|k| {
                    let (at, from) = self.spread_from(&rail, &time, t.stops[k]);
                    self.way_to(&at, &from, t.stops[(k + 1) % n]).map(|w| w.1)
                })
                .collect();
            let Some(ways) = ways else { continue };
            let stops = self.halts(&t.stops, None);
            let flows = trade.flows(&stops, Some(i), true);
            // (the player chooses the cars of a train)
            let plan = Some(t.plan.clone()).filter(|p| t.owner == 0 && p.len() == n);
            let mut r = Runner { train: i, stops, ways, flows, plan, own: Vec::new(), outlook: Outlook::default() };
            trade.run(&mut r, &t.engine);
            r.own.iter().for_each(|&(s, part)| trade.lines.busy[s] += part);
            runners.push(r);
        }
        for _ in 0..5 {
            for r in &mut runners {
                trade.run(r, &self.trains[r.train].engine);
            }
            let (mut busy, mut stake) = (vec![0.0f32; size], vec![0.0f32; size]);
            for r in &runners {
                let o = &r.outlook;
                let all = r.own.iter().map(|x| x.1).sum::<f32>().max(0.01);
                for &(s, part) in &r.own {
                    busy[s] += part;
                    stake[s] += (o.income + o.beside) * part / all;
                }
            }
            (trade.lines.busy, trade.lines.stake) = (busy, stake);
        }
        for r in &runners {
            for (x, &loads) in r.flows.iter().zip(&r.outlook.loads) {
                trade.carried[r.stops[x.from].place].push((r.train, x.good, loads));
            }
        }
        trade.runners = runners;
    }

    /// The stops of a round as the forecast sees them, on the platform of each with most room.
    fn halts(&self, round: &[usize], lines: Option<&Lines>) -> Vec<Halt> {
        let halt = |&s: &usize| {
            let def = &self.net.stations[s].def;
            let loss = |l: &Lines| {
                let of = |q: usize| l.stake[l.section[q]].max(1.0) / YEAR / l.free(l.section[q], None);
                self.net.station_tracks(s).into_iter().map(of).fold(f32::INFINITY, f32::min)
            };
            Halt {
                place: self.place_of(s),
                station: Some(s),
                at: self.station_xyz(s),
                turn: self.turn_time(def.turn_time) as f32,
                loader: self.loader_at(self.place_of(s)),
                more: def.multiplier,
                harm: lines.map_or(0.0, loss),
            }
        };
        round.iter().map(halt).collect()
    }

    /// Times from station `s` over the track, `time` for each run, and the runs before.
    fn spread_from(&self, rail: &Rail, time: &[f32], s: usize) -> (Vec<f32>, Vec<u32>) {
        let starts: Vec<_> = self
            .net
            .station_tracks(s)
            .into_iter()
            .flat_map(|p| [run_of((p, false)), run_of((p, true))])
            .map(|r| (r, time[r] * self.net.past_stop(s, r)))
            .collect();
        rail.spread_by(time, &starts, |_, _| false)
    }

    /// The quickest way to station `s` of those [`Game::spread_from`] has found, and its time.
    fn way_to(&self, time: &[f32], from: &[u32], s: usize) -> Option<(f32, Vec<Run>)> {
        let ends =
            self.net.station_tracks(s).into_iter().flat_map(|p| [run_of((p, false)), run_of((p, true))]).filter(|&r| from[r] != u32::MAX);
        let r = ends.min_by(|&a, &b| time[a].total_cmp(&time[b]))?;
        Some((time[r], back(from, r).into_iter().map(run_of).collect()))
    }

    /// The stations `mine` of a railroad for new rounds.
    fn net_of(&self, t: &Trade, mine: &[usize]) -> Net {
        let rail = self.net.rail();
        let time: Vec<f32> = (0..t.lines.flat.len()).map(|r| t.lines.time(r, None) * (1.0 + 6.0 * t.lines.rise[r].max(0.0))).collect();
        let none = Leg { long: f32::INFINITY, rise: 0.0, harm: 0.0 };
        let legs = mine.iter().map(|&s| {
            let (at, from) = self.spread_from(&rail, &time, s);
            mine.iter().map(|&o| if o == s { none } else { self.way_to(&at, &from, o).map_or(none, |w| t.lines.leg(&w.1, None)) }).collect()
        });
        Net { halts: self.halts(mine, Some(&t.lines)), legs: legs.collect() }
    }

    /// What each of `engines` would do for the railroad that acts, with cars as planned at the
    /// `stops` of a route, or with as many as are good for it while none are chosen; None when no
    /// track leads round. Train `own` is the one to change, if any.
    pub fn fits(&self, stops: &[usize], plan: &[StopPlan], own: Option<usize>, engines: &[usize]) -> Option<Vec<Fit>> {
        let n = stops.len();
        if n < 2 {
            return None;
        }
        let t = self.trade(self.actor, own);
        let (halts, legs) = (self.halts(stops, None), self.legs_there(&t, stops)?);
        let flows = t.flows(&halts, None, false);
        let all: f32 = flows.iter().map(|f| f.loads * f.price).sum();
        let plan = Some(plan).filter(|p| p.len() == n && p.iter().any(|s| !s.cars.is_empty()));
        let weight = |s: &StopPlan| s.cars.iter().map(|&g| CAR_LOAD[t.class[g].min(4)]).sum::<f32>();
        let fit = |&e: &usize| {
            let e = &self.world.engines[e];
            let own = if plan.is_none() { cars_for(&flows, &t.year(e, &halts, &legs, &flows, None), n) } else { Vec::new() };
            let plan = plan.unwrap_or(&own);
            let load = plan.iter().map(weight).fold(0.0, f32::max);
            let o = t.year(e, &halts, &legs, &flows, Some(plan));
            let took: f32 = flows.iter().zip(&o.loads).map(|(f, l)| l * f.price).sum();
            let income = (o.income + o.beside) * sure(n);
            Fit {
                speed: crate::train::engine_speed_with(e, 0, load, 0.0, t.power),
                income,
                upkeep: o.upkeep,
                leaves: income - o.upkeep - WEAR * self.train_price(e) as f32,
                part: took / all.max(0.01),
            }
        };
        Some(engines.iter().map(fit).collect())
    }

    /// What train `i` should take and cost in a year, and its rounds, then what it took and cost a
    /// year in the last two; and the loads it should carry between its stops.
    pub fn train_outlook(&self, i: usize) -> ([f32; 5], String) {
        let t = &self.trains[i];
        let trade = self.trade(t.owner, None);
        let Some(r) = trade.runners.iter().find(|r| r.train == i) else { return Default::default() };
        let o = &r.outlook;
        let (took, paid) = t.stats.last_months(self.calendar.slot(), 24);
        let what = r
            .flows
            .iter()
            .zip(&o.loads)
            .filter(|x| *x.1 > 0.0)
            .map(|(x, l)| format!("{l:.1} {} {}>{}", self.world.goods[x.good].name, x.from, x.to));
        ([o.income, o.upkeep, o.rounds, took as f32 / 2.0, paid as f32 / 2.0], what.collect::<Vec<_>>().join(", "))
    }
}

/// A round for a train (stations as the forecast numbers them), the engine that serves it best,
/// what that leaves in a year, wear counted, and the engine's price.
#[derive(Clone, Debug)]
struct Offer {
    round: Vec<usize>,
    engine: usize,
    gain: f32,
    price: f32,
}

impl Offer {
    /// What it leaves beyond what the money for the engine has to bring.
    fn net(&self) -> f32 {
        self.gain - RETURN * self.price
    }
}

/// Something a rival could do with its money.
#[derive(Clone, Debug)]
enum Step {
    /// A train with this engine for a round.
    Train(Vec<usize>, usize),
    /// A line from a station to a place, and the most it may cost.
    Line(usize, usize, i64),
    Upgrade(usize),
}

/// The same with what it brings in a year and costs once.
#[derive(Clone, Debug)]
struct Plan {
    step: Step,
    gain: f32,
    price: f32,
}

/// What a rival has made up its mind to do, and for what it needs money it has to borrow; the
/// places to look at next.
struct Choice {
    plan: Option<Plan>,
    borrows: bool,
    found: Vec<usize>,
    scan: usize,
}

/// The stations a railroad could send a train to: how they are and the way from each to each.
struct Net {
    halts: Vec<Halt>,
    legs: Vec<Vec<Leg>>,
}

impl Net {
    fn round(&self, round: &[usize]) -> (Vec<Halt>, Vec<Leg>) {
        let n = round.len();
        (round.iter().map(|&k| self.halts[k]).collect(), (0..n).map(|k| self.legs[round[k]][round[(k + 1) % n]]).collect())
    }

    /// A station more, on a line of its own from station `k`.
    fn add(&mut self, new: Halt, k: usize, line: Leg) {
        let there = |row: &Vec<Leg>| if row[k].long.is_finite() { row[k].and(line) } else { row[k] };
        let mut into: Vec<Leg> = self.legs.iter().map(there).collect();
        into[k] = line;
        let mut out: Vec<Leg> = self.legs[k].iter().map(|&l| if l.long.is_finite() { line.and(l) } else { l }).collect();
        out[k] = line;
        out.push(Leg { long: f32::INFINITY, ..line });
        self.legs.iter_mut().zip(into).for_each(|(row, l)| row.push(l));
        self.legs.push(out);
        self.halts.push(new);
    }

    fn drop_last(&mut self) {
        self.halts.pop();
        self.legs.pop();
        self.legs.iter_mut().for_each(|row| {
            row.pop();
        });
    }
}

/// The cars with which a train carries `flows` round `n` stops as `o` says.
fn cars_for(flows: &[Flow], o: &Outlook, n: usize) -> Vec<StopPlan> {
    let mut plan = vec![StopPlan { cars: Vec::new(), wait_full: false }; n];
    for (x, loads) in flows.iter().zip(&o.loads).filter(|x| *x.1 > 0.0) {
        let cars = ((loads / o.rounds + 0.4).round() as usize).max(1);
        for m in (0..n).filter(|&m| x.aboard(m, n)) {
            let room = 8 - plan[m].cars.len();
            plan[m].cars.extend(vec![x.good; cars.min(room)]);
        }
    }
    plan
}

/// Cars that a train drops and couples when it leaves with those of `b` instead of `a`.
fn changed(a: &StopPlan, b: &StopPlan) -> usize {
    let mut new = b.cars.clone();
    let mut gone = 0;
    for g in &a.cars {
        match new.iter().position(|x| x == g) {
            Some(k) => drop(new.swap_remove(k)),
            None => gone += 1,
        }
    }
    gone + new.len()
}

/// How much rival `p` likes an engine, −1 to 1: always the same for the same one, so that of two
/// much alike not all rivals take the same.
fn liking(p: usize, name: &str) -> f32 {
    let h = name.bytes().fold(0x811c_9dc5_u32 ^ (p as u32).wrapping_mul(0x9e37_79b9), |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    let h = (h ^ h >> 15).wrapping_mul(0x85eb_ca6b);
    ((h ^ h >> 13) & 0xffff) as f32 / 32_767.5 - 1.0
}

/// A round between two stops on which an engine is tried: so many cars at most of such a weight,
/// people both ways or goods one way, and the most loads there are in a year.
#[derive(Clone, Copy, Debug)]
struct Trial {
    cars: f32,
    weight: f32,
    far: f32,
    rise: f32,
    pay: f32,
    people: bool,
    most: f32,
    /// Steps for a car at a stop, and what the railroad's engines pull, climb and cost.
    turn: f32,
    power: f32,
    uphill: f32,
    keep: f32,
    buy: f32,
}

impl Trial {
    /// What engine `e` would leave in a year (`Trade::year` in short), for a rival as `fond` of it.
    fn of(&self, e: &Engine, fond: f32) -> f32 {
        if e.passengers_and_mail_only && !self.people {
            return f32::NEG_INFINITY;
        }
        let floor = (3.4 + 2.1 * ((e.power - 2.0) * 0.2).min(1.0)) * e.max_speed;
        let speed = |load: f32, drag: f32| crate::train::engine_speed_with(e, 500, load, drag, self.power).max(5.0);
        let mut cars = self.cars.min((2 + (e.power / 2.0) as usize) as f32);
        while cars > 1.0 && speed(cars * self.weight, 0.0) < floor {
            cars -= 1.0;
        }
        let load = cars * self.weight;
        let steps = |load: f32, rise: f32| {
            let v = speed(load, 10.0 * rise * load * if rise > 0.0 { self.uphill } else { 1.0 }) * (1.0 + 0.02 * fond);
            let slow = 60.0 / v;
            self.far * PACE * if slow < 1.0 { slow.powf(0.8) } else { slow } + 4.0 + 0.1 * v
        };
        let there = steps(load, self.rise);
        let back = if self.people { steps(load, 0.0) } else { steps(0.0, 0.0) };
        let handled = if self.people { 4.0 } else { 2.0 } * cars;
        let stand = 1.7 * handled * self.turn + 16.0;
        let ways = if self.people { 2.0 } else { 1.0 };
        let loads = (YEAR / (there + back + stand) * cars * ways).min(self.most);
        let pay = self.pay * if self.people { haste(1, self.far, 0.5 * (there + back) + 0.75 * 0.5 * stand) } else { 1.0 };
        let upkeep = YEAR / 40.0 * (e.maintenance as f32 + 700.0 * e.wear) * self.keep;
        loads * pay - (upkeep + WEAR * self.buy * e.cost as f32) * (1.0 - 0.1 * fond)
    }
}

/// How much of a forecast comes true: the more stops, the more of it goes wrong.
fn sure(stops: usize) -> f32 {
    1.0 / (1.0 + 0.4 * stops.saturating_sub(2) as f32)
}

impl Trade {
    /// Whether anything goes between two places.
    fn trades(&self, a: usize, b: usize) -> bool {
        let out =
            |q: usize| self.places[q].raw.iter().map(|r| r.0).chain(self.places[q].works.iter().map(|w| w.1)).fold(0u64, |m, g| m | 1 << g);
        out(a) & self.places[b].takes != 0 || out(b) & self.places[a].takes != 0
    }

    /// A year of a train on its round, and the part of it it is on each section.
    fn run(&self, r: &mut Runner, e: &Engine) {
        let legs: Vec<Leg> = r.ways.iter().map(|w| Leg { harm: 0.0, ..self.lines.leg(w, Some(&r.own)) }).collect();
        let o = self.year(e, &r.stops, &legs, &r.flows, r.plan.as_deref());
        let mut own = std::collections::BTreeMap::<usize, f32>::new();
        let n = r.ways.len();
        for (k, way) in r.ways.iter().enumerate() {
            let flat: f32 = way.iter().map(|&x| self.lines.flat[x]).sum::<f32>().max(0.01);
            let moves = o.run[k] * (flat / legs[k].long.max(0.01)).min(1.0);
            let mut add = |x: Option<&Run>, t: f32| {
                if let Some(&x) = x {
                    *own.entry(self.lines.section[x / 2]).or_default() += t * o.rounds / YEAR;
                }
            };
            way.iter().for_each(|x| add(Some(x), moves * self.lines.flat[*x] / flat));
            // it stands at the end of the way, and waits where it starts till that is free
            add(way.last(), o.stand[(k + 1) % n]);
            add(r.ways[(k + n - 1) % n].last(), o.run[k] - moves);
        }
        let new: Vec<(usize, f32)> = own.into_iter().collect();
        // by halves, as each goes by what the others did before
        r.own = if r.own.is_empty() { new } else { new.iter().zip(&r.own).map(|(a, b)| (a.0, 0.5 * (a.1 + b.1))).collect() };
        r.outlook = o;
    }

    /// The same for a round between two stops yet to be connected, if anything goes there.
    fn quick(&self, e: &Engine, stops: &[Halt; 2], legs: &[Leg; 2]) -> Option<(f32, f32)> {
        crate::tally::count(|w| w.quick += 1);
        let flows = self.flows(stops, None, false);
        (!flows.is_empty() && legs.iter().all(|l| l.long.is_finite())).then(|| self.gain(e, stops, legs, &flows))
    }

    /// What a train with engine `e` leaves in a year on a new round, and what its engine costs.
    fn gain(&self, e: &Engine, stops: &[Halt], legs: &[Leg], flows: &[Flow]) -> (f32, f32) {
        let (o, price) = (self.year(e, stops, legs, flows, None), self.buy * e.cost as f32);
        ((o.income + o.beside) * sure(stops.len()) - o.upkeep - o.harm - WEAR * price, price)
    }
}

/// How a rival weighs its plans: what its money has to bring in a year at least, and how much
/// the price counts beside the gain. One with little money takes what brings most for each dollar;
/// one with plenty has only its time to spend.
#[derive(Clone, Copy, Debug)]
struct Taste {
    least: f32,
    thrift: f32,
    cash: f32,
    /// What its trains bring it in a year; nothing where it has none: then its money brings
    /// nothing where it lies.
    earns: Option<f32>,
    /// It has looked for years and still has no train: the least bad plan will do.
    tired: bool,
}

impl Taste {
    /// The same with other cash.
    fn with(self, cash: f32) -> Self {
        let rich = (cash / WELL_OFF).max(0.0);
        let least = if self.earns.is_none() { 0.02 } else { (RETURN / (1.0 + rich * rich)).max(0.02) };
        Self { least, thrift: (1.0 - rich / 3.0).clamp(0.0, 1.0), cash, ..self }
    }

    /// Years it would have to wait for so much money.
    fn wait(&self, price: f32) -> f32 {
        ((price - self.cash) / self.earns.unwrap_or(0.0).max(20_000.0)).max(0.0)
    }

    /// Whether it borrows for something of this price: without a train there is nothing to wait
    /// for, and one that would wait for years does so once, or while its trains bring nothing.
    fn borrows(&self, price: f32) -> bool {
        price > self.cash
            && self.earns.is_none_or(|e| self.wait(price) > PATIENCE && (self.cash >= 0.0 || e < 5_000.0 && self.cash > -1_000_000.0))
    }

    /// The same for a plan: a player can owe for trains alone, so a rival owes for track and
    /// stations only while it has nothing that earns.
    fn owes_for(&self, x: &Plan) -> bool {
        (matches!(x.step, Step::Train(..)) || self.earns.is_none_or(|e| e < 5_000.0)) && self.borrows(x.price)
    }

    /// What it would spend of its own on something of this price, before it has a train; the rest
    /// it borrows.
    fn own(&self, price: f32) -> f32 {
        if self.earns.is_none() { price.min(self.cash.max(0.0)) } else { price }
    }

    /// How good a plan is; one that has to wait for its money is the worse for it.
    fn likes(&self, x: &Plan) -> f32 {
        if self.tired {
            return x.gain - self.least * x.price;
        }
        let (wait, own) = (self.wait(x.price).min(PATIENCE), self.own(x.price));
        (x.gain - self.least * own - RETURN * (x.price - own)) / (x.price * 1e-5).max(0.01).powf(self.thrift) / (1.0 + 0.5 * wait)
    }

    /// Whether it would do that at all.
    fn wants(&self, x: &Plan) -> bool {
        self.tired || self.likes(x) > 0.0
    }

    /// The most to pay for so much a year.
    fn most(&self, gain: f32) -> f32 {
        if self.tired {
            return self.cash + CREDIT;
        }
        let own = self.own(gain / self.least);
        own + (gain - self.least * own) / RETURN
    }
}

impl Game {
    /// The engines rival `p` chooses from, the best for most work first: by the way the rules want
    /// it to choose, or those that no other is better than on some round.
    pub(crate) fn engines_to_choose(&self, p: usize) -> Vec<usize> {
        match self.liked.get(p) {
            Some((by, list)) if *by == self.chosen_by(p) => list.clone(),
            _ => self.like_engines(p),
        }
    }

    /// Rival `p` makes up its mind about the engines there are, once a year.
    pub(crate) fn know_engines(&mut self, p: usize) {
        let by = self.chosen_by(p);
        if self.liked.get(p).is_none_or(|l| l.0 != by) {
            let list = self.like_engines(p);
            self.liked.resize_with(self.players.len().max(p + 1), Default::default);
            self.liked[p] = (by, list);
        }
    }

    /// What the choice of rival `p` goes by: the year, and what its trains pull, climb and cost.
    fn chosen_by(&self, p: usize) -> [u32; 5] {
        let level = self.level_of(p);
        let keep = self.patent_mod(p, crate::events::MAINTENANCE) * level.train_maint;
        let [a, b, c, d] = [self.patent_mod(p, crate::events::LOCO_POWER), self.uphill(p), keep, level.train_cost].map(f32::to_bits);
        [self.calendar.year, a, b, c, d]
    }

    fn like_engines(&self, p: usize) -> Vec<usize> {
        use crate::rules::{CHEAPEST, FASTEST, FAVOURITES, NEWEST, STRONGEST};
        let all = &self.world.engines;
        let whole = |e: &usize| !all[*e].passengers_and_mail_only;
        let mut sale = self.engines_for(p);
        // of two alike the newer
        sale.reverse();
        // the best that takes everything, and one for passengers and mail that is better still
        let top = |of: &dyn Fn(&Engine) -> f32| {
            let best = |only: &dyn Fn(&usize) -> bool| {
                sale.iter().copied().filter(only).reduce(|a, b| if of(&all[b]) > of(&all[a]) { b } else { a })
            };
            let (any, some) = (best(&whole), best(&|_| true));
            any.into_iter().chain(some.filter(|&s| any.is_none_or(|a| of(&all[s]) > of(&all[a])))).collect::<Vec<usize>>()
        };
        match self.rules.choice {
            NEWEST => return sale.iter().copied().find(whole).or(sale.first().copied()).into_iter().collect(),
            FASTEST => return top(&|e| e.max_speed),
            STRONGEST => return top(&|e| e.power),
            CHEAPEST => return top(&|e| -(e.cost as f32)),
            FAVOURITES => {
                let mut liked = sale.clone();
                liked.sort_by(|&a, &b| liking(p, &all[b].name).total_cmp(&liking(p, &all[a].name)));
                liked.truncate((sale.len() / 4).max(4));
                // one at least that takes everything
                let one = sale.iter().copied().find(whole).filter(|_| !liked.iter().any(whole));
                sale.retain(|e| liked.contains(e) || one == Some(*e));
            }
            _ => {}
        }
        let trials = self.trials(p);
        let tried: Vec<Vec<f32>> = sale
            .iter()
            .map(|&e| (&all[e], liking(p, &all[e].name)))
            .map(|(e, fond)| trials.iter().map(|t| t.of(e, fond)).collect())
            .collect();
        let mut sum = vec![0.0f32; sale.len()];
        let mut best = vec![false; sale.len()];
        for k in 0..trials.len() {
            let Some(top) = (0..sale.len()).filter(|&x| tried[x][k] > 0.0).reduce(|a, b| if tried[b][k] > tried[a][k] { b } else { a })
            else {
                continue;
            };
            best[top] = true;
            (0..sale.len()).for_each(|x| sum[x] += (tried[x][k] / tried[top][k]).max(-1.0));
        }
        let mut list: Vec<usize> = (0..sale.len()).filter(|&x| best[x]).collect();
        list.sort_by(|&a, &b| sum[b].total_cmp(&sum[a]));
        if list.is_empty() {
            return sale.into_iter().take(1).collect();
        }
        list.into_iter().map(|x| sale[x]).collect()
    }

    /// Rounds on which rival `p` tries engines to see what they are good for.
    fn trials(&self, p: usize) -> Vec<Trial> {
        let level = self.level_of(p);
        let side = self.side(p);
        let mean = |of: &dyn Fn(usize) -> bool| {
            let all: Vec<f32> =
                self.world.goods.iter().filter(|g| of(g.class as usize)).map(|g| 0.5 * (g.min_price + g.max_price) as f32).collect();
            all.iter().sum::<f32>() / all.len().max(1) as f32 * level.delivery_earn
        };
        let fare = mean(&|c| c == 1) * self.rules.fares[side];
        let freight = mean(&|c| c > 1) * self.rules.freight[side];
        let base = Trial {
            cars: 0.0,
            weight: 0.0,
            far: 0.0,
            rise: 0.0,
            pay: 0.0,
            people: false,
            most: 0.0,
            turn: self.turn_time(4) as f32 + 2.0,
            power: self.patent_mod(p, crate::events::LOCO_POWER),
            uphill: self.uphill(p),
            keep: self.patent_mod(p, crate::events::MAINTENANCE) * level.train_maint,
            buy: level.train_cost,
        };
        let mut all = Vec::new();
        for cars in [1.0, 2.0, 4.0, 8.0] {
            for (far, rise) in [(4_000.0, 0.0), (10_000.0, RISE), (10_000.0, 3.0 * RISE)] {
                // next to nothing to carry, so that the cheapest will do, or more than a train can
                for most in [cars, 4.0 * cars, f32::INFINITY] {
                    if most == cars && rise > 0.0 {
                        continue;
                    }
                    all.push(Trial { cars, weight: CAR_LOAD[1], far, rise, pay: fare, people: true, most, ..base });
                    all.push(Trial { cars, weight: CAR_LOAD[3], far, rise, pay: freight, people: false, most, ..base });
                }
            }
        }
        all
    }

    /// The engine of `engines` for a first look at a round: the first that takes everything.
    fn usual_of(&self, engines: &[usize]) -> Option<usize> {
        engines.iter().copied().find(|&e| !self.world.engines[e].passengers_and_mail_only).or(engines.first().copied())
    }

    /// The best of `engines` for a new train on a round.
    fn look(&self, t: &Trade, net: &Net, engines: &[usize], round: &[usize]) -> Option<Offer> {
        let (stops, legs) = net.round(round);
        self.look_at(t, engines, round, &stops, &legs)
    }

    /// The same for a round with these stops and ways.
    fn look_at(&self, t: &Trade, engines: &[usize], round: &[usize], stops: &[Halt], legs: &[Leg]) -> Option<Offer> {
        crate::tally::count(|w| w.looks += 1);
        if legs.iter().any(|l| !l.long.is_finite()) {
            return None;
        }
        let flows = t.flows(stops, None, false);
        let all = engines.iter().map(|&e| {
            let (gain, price) = t.gain(&self.world.engines[e], stops, legs, &flows);
            Offer { round: round.to_vec(), engine: e, gain, price }
        });
        all.filter(|_| !flows.is_empty()).max_by(|a, b| a.net().total_cmp(&b.net()))
    }

    /// The best round among the stations of `net` for a train more with one of `engines`, through
    /// `with` if that is given.
    fn best_round(&self, t: &Trade, net: &Net, engines: &[usize], with: Option<usize>) -> Option<Offer> {
        let n = net.halts.len();
        let look = |round: &[usize], engines: &[usize]| self.look(t, net, engines, round);
        // from the platform where it comes in a train may not get to the stop after the next
        let runs = |round: &[usize]| {
            let stops: Option<Vec<usize>> = round.iter().map(|&k| net.halts[k].station).collect();
            stops.is_none_or(|s| self.net.whole_loop(&s).is_some())
        };
        // two stops first, by the look of one engine
        let usual = [self.usual_of(engines)?];
        let mut best: Vec<Offer> = Vec::new();
        for a in 0..n {
            for b in a + 1..n {
                if with.is_none_or(|w| a == w || b == w) && t.trades(net.halts[a].place, net.halts[b].place) {
                    best.extend(look(&[a, b], &usual));
                }
            }
        }
        best.sort_by(|a, b| b.net().total_cmp(&a.net()));
        best.truncate(4);
        // then a stop more wherever that is better, up to six: at one not far off with something to
        // trade, as there may be many
        for k in 0..best.len().min(3) {
            let mut now = best[k].clone();
            while now.round.len() < 6 {
                let far = |s: usize| now.round.iter().map(|&x| net.legs[x][s].long + net.legs[s][x].long).fold(f32::INFINITY, f32::min);
                let trades = |s: usize| now.round.iter().any(|&x| t.trades(net.halts[x].place, net.halts[s].place));
                let mut near: Vec<(f32, usize)> = (0..n)
                    .filter(|&s| now.round.contains(&s) || trades(s))
                    .map(|s| (if now.round.contains(&s) { 0.0 } else { far(s) }, s))
                    .filter(|x| x.0.is_finite())
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                near.truncate(now.round.len() + NEAR);
                let mut next: Option<Offer> = None;
                for (_, s) in near {
                    for at in 1..=now.round.len() {
                        if now.round[at - 1] == s || now.round[at % now.round.len()] == s {
                            continue;
                        }
                        let mut more = now.round.clone();
                        more.insert(at, s);
                        next = next.into_iter().chain(look(&more, &usual)).max_by(|a, b| a.net().total_cmp(&b.net()));
                    }
                }
                match next {
                    Some(o) if o.net() > now.net() + 3_000.0 && runs(&o.round) => now = o,
                    _ => break,
                }
            }
            best.push(now);
        }
        let mut best: Vec<Offer> = best.iter().filter_map(|o| look(&o.round, engines)).collect();
        best.sort_by(|a, b| b.net().total_cmp(&a.net()));
        best.into_iter().find(|o| runs(&o.round))
    }

    /// How railroad `p` weighs its plans: by its cash and what its trains bring, those that have
    /// shown it by what they took as much as by what they should.
    fn taste(&self, p: usize, t: &Trade) -> Taste {
        let of = |r: &Runner| match r.outlook.income {
            should if self.settled(r.train) < TRIAL => should - r.outlook.upkeep,
            should => 0.5 * (should + self.took(r.train)) - r.outlook.upkeep,
        };
        let earns = (!t.runners.is_empty()).then(|| t.runners.iter().map(of).sum());
        Taste { least: 0.0, thrift: 0.0, cash: 0.0, earns, tired: false }.with(self.players[p].cash as f32)
    }

    /// The best thing rival `p` can do with its money, by what that brings in a year for its price;
    /// nothing when none brings enough. One that has found nothing for years and has no train is
    /// content with less, as it would never earn anything.
    fn best_plan(&self, p: usize) -> Choice {
        crate::tally::count(|w| w.plans += 1);
        let t = self.trade(p, None);
        let taste = self.taste(p, &t);
        let best = self.best_plan_for(p, &t, taste);
        let tired = taste.earns.is_none() && self.ticks as f32 > (self.rules.head_start + TRIES) * YEAR;
        if best.plan.is_some() || !tired { best } else { self.best_plan_for(p, &t, Taste { tired, ..taste }) }
    }

    fn best_plan_for(&self, p: usize, t: &Trade, taste: Taste) -> Choice {
        let mine: Vec<usize> = (0..self.net.stations.len()).filter(|&s| self.net.stations[s].owner == p).collect();
        let engines = self.engines_to_choose(p);
        let mut net = self.net_of(t, &mine);
        let mut plans: Vec<Plan> = Vec::new();
        // (a rival may be told how many trains and stations to have)
        let (more, lines) = (!self.enough_trains(p), !self.enough_stations(p));
        if more && let Some(o) = self.best_round(t, &net, &engines, None) {
            plans.push(Plan { step: Step::Train(o.round.iter().map(|&k| mine[k]).collect(), o.engine), gain: o.gain, price: o.price });
        }
        let (line, found, scan) = if more { self.best_line(p, t, &mine, &mut net, &engines, taste) } else { Default::default() };
        plans.extend(line);
        plans.extend(self.best_upgrade(t, taste));
        plans.retain(|x| taste.wants(x));
        if plans.is_empty() && more && lines {
            plans.extend(self.best_two_lines(p, t, &mine, &engines, taste));
        }
        let plan = plans.into_iter().max_by(|a, b| taste.likes(a).total_cmp(&taste.likes(b)));
        Choice { borrows: plan.as_ref().is_some_and(|x| taste.owes_for(x)), plan, found, scan }
    }

    /// Where no line pays by itself, as from a village, which has nothing to trade: the first of two,
    /// to the best two places not far off that trade with each other.
    fn best_two_lines(&self, p: usize, t: &Trade, mine: &[usize], engines: &[usize], taste: Taste) -> Option<Plan> {
        let usual = &self.world.engines[self.usual_of(engines)?];
        let here: Vec<usize> = mine.iter().map(|&x| self.place_of(x)).collect();
        let free: Vec<usize> = self.ai_places().into_iter().filter(|q| !here.contains(q) && !self.ai_crowded(*q)).collect();
        for humans in [false, true] {
            let nearest = |far: &dyn Fn(usize) -> Option<(f32, usize)>, most: usize| {
                let mut all: Vec<(f32, usize, usize)> =
                    free.iter().filter(|&&x| humans || !self.humans(p, x)).filter_map(|&x| far(x).map(|(d, s)| (d, s, x))).collect();
                all.retain(|x| x.0 <= crate::ai::REACH);
                all.sort_by(|a, b| a.0.total_cmp(&b.0));
                all.truncate(most);
                all
            };
            // the first place from the station of its own that is nearest to it
            let from = |x: usize| {
                let can = |&k: &usize| (self.net.takes_track(mine[k]) || !self.ai_crowded(here[k])) && !self.hopeless(p, mine[k], x);
                (0..mine.len()).filter(can).map(|k| (self.place_distance(here[k], x), mine[k])).min_by(|a, b| a.0.total_cmp(&b.0))
            };
            let mut plans: Vec<Plan> = Vec::new();
            for (far, s, a) in nearest(&from, 24) {
                let first = self.track_price(p, Some(s), a, far) + self.station_price(p, a) + self.start_price(s);
                for (on, _, b) in nearest(&|x| (x != a && t.trades(a, x)).then(|| (self.place_distance(a, x), a)), 12) {
                    let Some((gain, engine)) = t.quick(usual, &[self.new_halt(a), self.new_halt(b)], &[line(on); 2]) else { continue };
                    let then = self.track_price(p, None, b, on) + self.station_price(p, b) + engine;
                    // (the second has to be worth it with what the first leaves)
                    if taste.with(taste.cash - first).wants(&Plan { step: Step::Upgrade(s), gain, price: then }) {
                        let most = (taste.most(gain) - then - self.station_price(p, a) - self.start_price(s)).max(0.0) as i64;
                        plans.push(Plan { step: Step::Line(s, a, most), gain, price: first + then });
                    }
                }
            }
            let best = plans.into_iter().filter(|x| taste.wants(x)).max_by(|a, b| taste.likes(a).total_cmp(&taste.likes(b)));
            if best.is_some() {
                return best;
            }
        }
        None
    }

    /// Whether the human has a station at place `q` and rival `p` keeps clear of them for now:
    /// below Tycoon in the first years.
    fn humans(&self, p: usize, q: usize) -> bool {
        self.players[p].ai_state.avoid
            && (0..self.net.stations.len()).any(|x| !self.players[self.net.stations[x].owner].ai && self.place_of(x) == q)
    }

    /// Whether rival `p` has found that no line can be laid from station `s` to place `q`.
    fn hopeless(&self, p: usize, s: usize, q: usize) -> bool {
        self.players[p].ai_state.gave_up.iter().any(|g| (g.0, g.1) == (s, q) && g.2 > self.ticks)
    }

    /// The price of `far` units of track from station `s` to place `q`: the real one where rival
    /// `p` has tried, or slopes, bridges and platforms counted in as measured over all the maps.
    fn track_price(&self, p: usize, s: Option<usize>, q: usize, far: f32) -> f32 {
        let rate = self.patent_mod(p, crate::events::TRACK_COST) * self.level_of(p).track_cost;
        s.and_then(|s| self.known_price(p, s, q)).unwrap_or((far * 57.0 - 20_000.0).max(60_000.0) * rate)
    }

    /// The real price of that track, where rival `p` has tried and found it too dear.
    fn known_price(&self, p: usize, s: usize, q: usize) -> Option<f32> {
        self.players[p].ai_state.dear.iter().find(|d| (d.0, d.1) == (s, q)).map(|d| d.2 as f32)
    }

    /// What railroad `p` pays for a station at place `q`, and for joining the track to it.
    fn station_price(&self, p: usize, q: usize) -> f32 {
        let city = q < self.world.cities.len();
        20_000.0 * self.level_of(p).track_cost
            + self.station_cost(p, if city { self.world.depots.sized(1).map_or(50_000, |d| d.build_cost) } else { 25_000 }) as f32
    }

    /// What it costs to leave station `s`: from one without room a line goes out of a new one beside it.
    fn start_price(&self, s: usize) -> f32 {
        if self.net.takes_track(s) { 0.0 } else { self.station_cost(self.net.stations[s].owner, 50_000) as f32 }
    }

    /// A stop at a station yet to be built at place `q`.
    /// Ticks a car stands under the loader at place `q`.
    fn loader_at(&self, q: usize) -> f32 {
        if q < self.world.cities.len() { 0.0 } else { 11.0 * self.rules.loading }
    }

    fn new_halt(&self, q: usize) -> Halt {
        Halt {
            place: q,
            station: None,
            at: self.producers[q].pos,
            turn: self.turn_time(if q < self.world.cities.len() { 4 } else { 0 }) as f32,
            loader: self.loader_at(q),
            more: 1.0,
            harm: 0.0,
        }
    }

    /// The best line to a place where the railroad has no station yet, or a second track between two
    /// it has. Of the places it looks at some in each go, and once more at those it liked best
    /// before; the ones to look at next come with it.
    fn best_line(
        &self,
        p: usize,
        t: &Trade,
        mine: &[usize],
        net: &mut Net,
        engines: &[usize],
        taste: Taste,
    ) -> (Option<Plan>, Vec<usize>, usize) {
        let s = &self.players[p].ai_state;
        let n = mine.len();
        let Some(usual) = self.usual_of(engines).map(|e| &self.world.engines[e]) else { return (None, Vec::new(), 0) };
        let here: Vec<usize> = mine.iter().map(|&x| self.place_of(x)).collect();
        let mut all: Vec<(Plan, f32, (Halt, usize, Leg))> = Vec::new();
        for a in (0..n).filter(|&a| self.net.takes_track(mine[a])) {
            for b in (a + 1..n).filter(|&b| t.trades(here[a], here[b]) && self.net.takes_track(mine[b])) {
                let far = self.station_distance(mine[a], mine[b]);
                // only where the way there is long or full by now
                if net.legs[a][b].long < 1.5 * far * PACE
                    || far > crate::ai::REACH
                    || self.hopeless(p, mine[a], here[b])
                    || self.ai_station_at(p, here[b]) != Some(mine[b])
                {
                    continue;
                }
                let (from, new) = (Halt { harm: 0.0, ..net.halts[a] }, Halt { harm: 0.0, ..net.halts[b] });
                if let Some((gain, price)) = t.quick(usual, &[from, new], &[line(far); 2]) {
                    let track = self.track_price(p, Some(mine[a]), here[b], far);
                    all.push((
                        Plan { step: Step::Line(mine[a], here[b], 0), gain, price: track + 10_000.0 + price },
                        track,
                        (new, a, line(far)),
                    ));
                }
            }
        }
        let lines = !self.enough_stations(p);
        let places = self.ai_places().into_iter().filter(|q| lines && !here.contains(q) && !self.ai_crowded(*q));
        // below Tycoon a rival keeps clear of the human for some years, unless nothing else pays
        let (theirs, places): (Vec<usize>, Vec<usize>) = places.partition(|&q| self.humans(p, q));
        let part = (LOOKS / (2 * n.max(1))).max(4).min(places.len());
        let mut look: Vec<usize> =
            places.iter().copied().cycle().skip(s.scan).take(part).chain(s.found.iter().copied().filter(|q| places.contains(q))).collect();
        look.sort_unstable();
        look.dedup();
        for (last, look) in [(false, look), (true, theirs)] {
            if last && all.iter().any(|x| taste.wants(&x.0)) {
                break;
            }
            for q in look {
                // from the two nearest stations a line can leave
                let mut near: Vec<(f32, usize)> =
                    (0..n).map(|k| (self.place_distance(here[k], q), k)).filter(|x| x.0 <= crate::ai::REACH).collect();
                near.retain(|&(_, k)| (self.net.takes_track(mine[k]) || !self.ai_crowded(here[k])) && !self.hopeless(p, mine[k], q));
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                for &(far, k) in near.iter().take(2) {
                    let (new, line) = (self.new_halt(q), line(far));
                    let to = |x: usize| if x == k { [line, line] } else { [net.legs[x][k].and(line), line.and(net.legs[k][x])] };
                    // (where it leaves from it gets a platform of its own)
                    let from = |x: usize| if x == k { Halt { harm: 0.0, ..net.halts[x] } } else { net.halts[x] };
                    let best = (0..n)
                        .filter(|&x| t.trades(here[x], q))
                        .filter_map(|x| t.quick(usual, &[from(x), new], &to(x)))
                        .max_by(|a, b| a.0.total_cmp(&b.0));
                    let Some((gain, price)) = best else { continue };
                    let more = self.station_price(p, q) + self.start_price(mine[k]);
                    let track = self.track_price(p, Some(mine[k]), q, far);
                    if taste.tired && self.known_price(p, mine[k], q).is_some_and(|dear| dear + more + price > taste.most(0.0)) {
                        continue;
                    }
                    all.push((Plan { step: Step::Line(mine[k], q, 0), gain, price: track + more + price }, track, (new, k, line)));
                }
            }
        }
        all.sort_by(|a, b| taste.likes(&b.0).total_cmp(&taste.likes(&a.0)));
        let mut found: Vec<usize> = Vec::new();
        for (_, _, (new, ..)) in &all {
            if found.len() < 6 && !found.contains(&new.place) && !here.contains(&new.place) {
                found.push(new.place);
            }
        }
        all.truncate(4);
        // the best few once more with all engines and rounds of more stops
        for (plan, track, (new, k, line)) in &mut all {
            net.add(*new, *k, *line);
            let harm = std::mem::take(&mut net.halts[*k].harm);
            if let Some(o) = self.best_round(t, net, engines, Some(n)) {
                let besides = plan.price - usual.cost as f32 * t.buy - *track + o.price;
                (plan.gain, plan.price) = (o.gain, *track + besides);
                if let Step::Line(_, _, most) = &mut plan.step {
                    *most = (taste.most(o.gain) - besides).max(0.0) as i64;
                }
            }
            net.drop_last();
            net.halts[*k].harm = harm;
        }
        let best = all.into_iter().map(|a| a.0).max_by(|a, b| taste.likes(a).total_cmp(&taste.likes(b)));
        (best, found, (s.scan + part) % places.len().max(1))
    }

    /// The city station whose next size would bring most: quicker stops, and more for passengers
    /// and mail, for all the trains that call there.
    fn best_upgrade(&self, t: &Trade, taste: Taste) -> Option<Plan> {
        let mut gains = std::collections::BTreeMap::<usize, f32>::new();
        let next = |s: usize| {
            let st = &self.net.stations[s];
            matches!(st.serves, crate::network::Serves::City(_)).then(|| self.world.depots.sized(st.size + 1)).flatten()
        };
        for r in &t.runners {
            let tr = &self.trains[r.train];
            let mut seen = tr.stops.clone();
            seen.sort_unstable();
            seen.dedup();
            let legs: Vec<Leg> = r.ways.iter().map(|w| Leg { harm: 0.0, ..t.lines.leg(w, Some(&r.own)) }).collect();
            let now = t.year(&tr.engine, &r.stops, &legs, &r.flows, r.plan.as_deref());
            for (s, def) in seen.into_iter().filter_map(|s| Some((s, next(s)?))) {
                let mut stops = r.stops.clone();
                for (h, _) in stops.iter_mut().zip(&tr.stops).filter(|x| *x.1 == s) {
                    (h.turn, h.more) = (self.turn_time(def.turn_time) as f32, def.multiplier);
                }
                let then = t.year(&tr.engine, &stops, &legs, &r.flows, r.plan.as_deref());
                *gains.entry(s).or_default() += then.income + then.beside - now.income - now.beside;
            }
        }
        let plan = |(s, gain): (usize, f32)| {
            Some(Plan { step: Step::Upgrade(s), gain, price: self.station_cost(t.p, next(s)?.build_cost) as f32 })
        };
        gains.into_iter().filter_map(plan).max_by(|a, b| taste.likes(a).total_cmp(&taste.likes(b)))
    }

    /// What rival `p` does next: the plan that brings most for its money, when the money is there.
    /// One that would wait for years borrows, as it does without a train.
    pub(crate) fn ai_choose_well(&mut self, p: usize) -> Option<crate::ai::Job> {
        use crate::ai::{Candidate, Job};
        let (now, cash) = (self.ticks, self.players[p].cash);
        let s = &mut self.players[p].ai_state;
        if now < s.plan_after && s.wanted.is_none_or(|w| cash < w) {
            return None;
        }
        s.gave_up.retain(|g| g.2 > now);
        let to = self.best_plan(p);
        let pace = self.rules.pace.max(0.1);
        let s = &mut self.players[p].ai_state;
        (s.plan_after, s.wanted, s.debt, s.found, s.scan) = (now + (96.0 / pace) as u64, None, to.borrows, to.found, to.scan);
        let plan = to.plan?;
        // its money is meant for that until the work is done
        s.wanted = Some(plan.price as i64);
        if plan.price as i64 > cash && !to.borrows {
            return None;
        }
        s.plan_after = now;
        Some(match plan.step {
            Step::Train(round, e) => Job::Round(round, e),
            Step::Upgrade(s) => Job::Upgrade(s),
            Step::Line(station, to, most) => {
                let c = Candidate { score: plan.gain, from: self.place_of(station), to, station };
                let s = &mut self.players[p].ai_state;
                (s.pending, s.short, s.most, s.line_to) = (Some((now, c)), None, Some(most), Some(to));
                Job::Connect
            }
        })
    }

    /// A train for the line rival `p` has just built, if one pays there.
    pub(crate) fn ai_serve_well(&mut self, p: usize) -> Option<()> {
        let to = self.players[p].ai_state.line_to.take()?;
        let t = self.trade(p, None);
        let mine: Vec<usize> = (0..self.net.stations.len()).filter(|&s| self.net.stations[s].owner == p).collect();
        let net = self.net_of(&t, &mine);
        let at = mine.iter().rposition(|&s| self.place_of(s) == to)?;
        let new = self.best_round(&t, &net, &self.engines_to_choose(p), Some(at)).filter(|o| o.net() > 0.0)?;
        let round: Vec<usize> = new.round.iter().map(|&k| mine[k]).collect();
        self.ai_buy(p, new.engine, &round)
    }

    /// Rival `p` looks over one of its trains, each in its turn: another engine, another round or a
    /// sale, whatever leaves more in a year. A train has some years to show what its round is worth.
    pub(crate) fn ai_fleet_well(&mut self, p: usize) {
        let trains: Vec<usize> = (0..self.trains.len()).filter(|&i| self.trains[i].owner == p).collect();
        let s = &mut self.players[p].ai_state;
        // (the job in hand goes by the trains there are)
        if trains.is_empty() || s.job.is_some() || self.ticks < s.fleet_after {
            return;
        }
        s.fleet_after = self.ticks + ((2 * YEAR as u64 / trains.len() as u64).clamp(4, 48) as f32 / self.rules.pace.max(0.1)) as u64;
        s.fleet = (s.fleet + 1) % trains.len();
        let next = trains[s.fleet];
        // every other time one that has nothing to do any more goes first
        let first = self.ticks / 64 % 2 == 0;
        let sunk = trains.iter().filter(|_| first).find_map(|&i| self.sank(i).map(|took| (i, took)));
        let i = sunk.map_or(next, |x| x.0);
        if self.settled(i) < TRIAL {
            return;
        }
        let t = self.trade(p, Some(i));
        let mine: Vec<usize> = (0..self.net.stations.len()).filter(|&s| self.net.stations[s].owner == p).collect();
        let net = self.net_of(&t, &mine);
        let engines = self.engines_to_choose(p);
        let tr = &self.trains[i];
        let Some(round) = tr.stops.iter().map(|s| mine.iter().position(|x| x == s)).collect::<Option<Vec<usize>>>() else { return };
        let Some(now) = self.world.engines.iter().position(|e| e.name == tr.engine.name) else { return };
        let old = &self.world.engines[now];
        // what the engine it has costs more to keep for its age than a new one of the kind, on
        // average, and what a new one is thought to lose in worth
        let aged = YEAR / 40.0 * t.keep * old.wear * (500.0 * (tr.counter as f32 / 1000.0 + 0.5) - 700.0);
        let spent = WEAR * t.buy * old.cost as f32;
        // its own round, however full the track is, and what it really took there counts as much as
        // what it should
        // (of the last year alone, once that is next to nothing)
        let (n, took) = (round.len(), sunk.map_or_else(|| self.took(i), |x| x.1));
        let stops = self.halts(&tr.stops, Some(&t.lines));
        let legs = self.legs_there(&t, &tr.stops);
        let mut off = 0.0;
        let (mut keep, mut change) = (took - t.upkeep(old), None);
        if let Some(legs) = &legs
            && let Some(o) = self.look_at(&t, &[now], &round, &stops, legs)
        {
            off = 0.5 * (took - sure(n) * t.year(old, &stops, legs, &t.flows(&stops, None, false), None).income);
            keep = o.gain + spent + off;
            change = self.look_at(&t, &engines, &round, &stops, legs);
        }
        let keep = keep - aged;
        let back = self.trade_in(tr) as f32;
        let cash = self.players[p].cash as f32;
        let change = change.map(|o| (o.gain + off - RETURN * (o.price - back), o));
        let same = |o: &Offer| o.round.len() == n && (0..n).any(|d| (0..n).all(|k| o.round[(k + d) % n] == round[k]));
        let other = self.best_round(&t, &net, &[now], None).filter(|o| !same(o)).map(|o| {
            let to: Vec<usize> = o.round.iter().map(|&k| mine[k]).collect();
            (o.gain + spent - aged - RETURN * self.transfer_cost(i, &to) as f32, to)
        });
        let more = 0.03 * keep.abs() + 2_000.0;
        let best = change.as_ref().map_or(f32::NEG_INFINITY, |c| c.0).max(other.as_ref().map_or(f32::NEG_INFINITY, |c| c.0));
        if best.max(keep) < RETURN * 0.5 * back && trains.len() > 1 {
            let _ = self.sell_train(i);
        } else if best < keep + more {
            // it stays as it is
        } else if let Some((_, to)) = other.filter(|o| o.0 >= best) {
            if self.set_route(i, &to, &vec![crate::train::StopPlan::default(); to.len()]).is_ok() {
                self.trains[i].reviewed = self.calendar.months(self.trains[i].counter);
            }
        } else if let Some((_, o)) = change.filter(|c| c.1.price - back < cash) {
            if self.upgrade_train(i, o.engine).is_ok() {
                self.trains[i].reviewed = 0;
            }
        }
    }

    /// The ways of a round for a train that is on it already: however full they are, it has its
    /// part of them.
    fn legs_there(&self, t: &Trade, stops: &[usize]) -> Option<Vec<Leg>> {
        let rail = self.net.rail();
        let time: Vec<f32> = (0..t.lines.flat.len()).map(|r| t.lines.time(r, Some(&[])) * (1.0 + 6.0 * t.lines.rise[r].max(0.0))).collect();
        let leg = |k: usize| {
            let (at, from) = self.spread_from(&rail, &time, stops[k]);
            self.way_to(&at, &from, stops[(k + 1) % stops.len()]).map(|w| t.lines.leg(&w.1, Some(&[])))
        };
        (0..stops.len()).map(leg).collect()
    }

    /// Engine `e` for a round of stations, whether the cash is there or not.
    pub(crate) fn ai_buy(&mut self, p: usize, e: usize, round: &[usize]) -> Option<()> {
        let plan = vec![crate::train::StopPlan::default(); round.len()];
        self.ai_lent(p, |g| g.buy_train_plan(e, round, &plan)).ok()?;
        self.players[p].ai_state.look = true;
        Some(())
    }

    /// What rival `p` does with all the money it takes; what is missing it owes.
    pub(crate) fn ai_lent<R>(&mut self, p: usize, work: impl FnOnce(&mut Self) -> R) -> R {
        let cash = std::mem::replace(&mut self.players[p].cash, crate::ai::RICH);
        let r = work(self);
        self.players[p].cash -= crate::ai::RICH - cash;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ways::Smart;
    use crate::world::{World, install_dir};

    /// Rival 1, rich, with a line between two towns.
    fn rival() -> Option<(Smart, Game)> {
        let install = install_dir();
        if !install.exists() {
            return None;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        Some((Smart::on(), g))
    }

    fn offer(g: &Game) -> Option<Offer> {
        let t = g.trade(1, None);
        let net = g.net_of(&t, &[0, 1]);
        g.best_round(&t, &net, &g.engines_to_choose(1), None).filter(|o| o.gain > RETURN * o.price)
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_line_gets_the_trains_it_has_work_and_room_for() {
        let Some((_on, mut g)) = rival() else { return };
        let first = offer(&g).expect("the first train pays");
        assert_eq!(first.round.len(), 2);
        while let Some(o) = offer(&g) {
            g.ai_buy(1, o.engine, &o.round).unwrap();
            assert!(g.trains.len() < 4, "one after another for the same loads");
        }
        // what it has carries nearly all there is
        let t = g.trade(1, None);
        let carried: f32 = t.carried.iter().flatten().map(|c| c.2).sum();
        let (a, b) = (g.place_of(0), g.place_of(1));
        let goes = |a: usize, b: usize| t.places[a].raw.iter().filter(|r| t.places[b].takes >> r.0 & 1 == 1).map(|r| r.1).sum::<f32>();
        assert!(carried > 0.7 * (goes(a, b) + goes(b, a)), "{carried} of {} and {}", goes(a, b), goes(b, a));
        // on a track where others stand most of the year there is no room for one more
        let mut full = g.trade(1, None);
        full.lines.busy.iter_mut().for_each(|b| *b = FULL + 0.1);
        let net = g.net_of(&full, &[0, 1]);
        assert!(net.legs[0][1].long.is_infinite());
        assert!(g.look(&full, &net, &g.engines_to_choose(1), &[0, 1]).is_none());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn the_engines_a_rival_chooses_from_are_nearly_as_good_as_all() {
        let Some((_on, mut g)) = rival() else { return };
        let mut kinds = std::collections::BTreeSet::new();
        for year in [1845, 1870, 1900, 1935, 1960, 1990] {
            g.calendar.year = year;
            let t = g.trade(1, None);
            let net = g.net_of(&t, &[0, 1]);
            let (stops, legs) = net.round(&[0, 1]);
            let (few, all) = (g.engines_to_choose(1), g.engines_for(1));
            assert!(few.len() <= all.len().min(20), "{} of {}", few.len(), all.len());
            // from next to nothing to more than one can take
            for much in [0.1, 0.4, 1.0, 4.0] {
                let flows: Vec<Flow> = t.flows(&stops, None, false).into_iter().map(|f| Flow { loads: much * f.loads, ..f }).collect();
                let best = |of: &[usize]| {
                    of.iter()
                        .map(|&e| t.gain(&g.world.engines[e], &stops, &legs, &flows))
                        .map(|(gain, price)| gain - RETURN * price)
                        .fold(f32::MIN, f32::max)
                };
                let (few, all) = (best(&few), best(&all));
                assert!(all - few < (0.1 * all.abs()).max(3_000.0), "{year}, {much}: {few} of {all}");
            }
            kinds.insert(few[0]);
        }
        assert!(kinds.len() > 3, "another for most work in each age");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn an_engine_fits_a_route_by_the_cars_it_has_there() {
        let Some((_on, mut g)) = rival() else { return };
        g.calendar.year = 1960;
        g.actor = 1;
        let sale = g.engines_for_sale();
        let plan = |cars: Vec<usize>, wait_full| vec![StopPlan { cars, wait_full }; 2];
        let (people, coal) = [1, 4].map(|c| g.world.goods.iter().position(|x| x.class == c).unwrap()).into();
        let fit = |g: &Game, p: &[StopPlan]| g.fits(&[0, 1], p, None, &sale).unwrap();
        let top = |f: &[Fit]| (0..f.len()).max_by(|&a, &b| f[a].leaves.total_cmp(&f[b].leaves)).unwrap();
        let light = fit(&g, &plan(vec![people], false));
        let heavy = fit(&g, &plan(vec![coal; 8], false));
        // eight cars of coal are pulled slower by every engine, and nobody there makes any
        assert!(
            light.iter().zip(&heavy).all(|(l, h)| l.speed >= h.speed) && light.iter().zip(&heavy).any(|(l, h)| l.speed > 1.5 * h.speed)
        );
        assert!(heavy.iter().all(|h| h.income == 0.0 && h.leaves < 0.0) && light[top(&light)].leaves > 0.0);
        // more cars take more of them, up to what there is
        let many = fit(&g, &plan(vec![people; 4], false));
        let k = top(&many);
        assert!(many[k].part > light[k].part && many[k].income > light[k].income && many[k].part <= 1.0);
        // one that waits for full cars gets round less often than one that does not
        let wait = fit(&g, &plan(vec![people; 8], true));
        assert!(wait.iter().all(|w| w.income.is_finite()) && wait[k].income < 1.3 * many[k].income);
        // without cars it takes those that are good for it
        let free = fit(&g, &plan(Vec::new(), false));
        assert!(free[top(&free)].leaves >= 0.9 * light[top(&light)].leaves);
        assert!(g.fits(&[0], &plan(Vec::new(), false)[..1], None, &sale).is_none());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn what_an_engine_should_leave_comes_true() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let _on = Smart::on();
        let world = World::load_scenario(&install, "Germany").unwrap();
        let good = |c| world.goods.iter().position(|x| x.class == c).unwrap();
        for freight in [false, true] {
            let start = || {
                let mut g = Game::new(world.clone());
                g.set_start(1, 1950);
                g.players[0].cash = 50_000_000;
                let cars = if freight {
                    vec![g.demo_freight(None).unwrap().2; 2]
                } else {
                    g.demo("Frankfurt am Main", "Berlin").unwrap();
                    vec![good(1), good(1), good(1), good(0)]
                };
                (g, vec![StopPlan { cars, wait_full: false }; 2])
            };
            let (g, plan) = start();
            let sale = g.engines_for_sale();
            let fits = g.fits(&[0, 1], &plan, None, &sale).unwrap();
            let mut order: Vec<usize> = (0..sale.len()).collect();
            order.sort_by(|&a, &b| fits[b].leaves.total_cmp(&fits[a].leaves));
            // the first of that list, some of the others and the last, each on its own for some years
            let left: Vec<f32> = order
                .iter()
                .step_by(order.len() / 6)
                .chain(order.last())
                .map(|&k| {
                    let mut g = start().0;
                    let t = g.buy_train_plan(sale[k], &[0, 1], &plan).unwrap();
                    let price = g.train_price(&g.world.engines[sale[k]]) as f32;
                    (0..192 * 6).for_each(|_| g.step());
                    let (took, paid) = g.trains[t].stats.last_months(g.calendar.slot(), 60);
                    (took - paid) as f32 / 5.0 - WEAR * price
                })
                .collect();
            let most = left.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            assert!(left[0] > 0.9 * most && left[0] > left[left.len() - 1], "{left:?}");
            assert!((left[0] / fits[order[0]].leaves - 1.0).abs() < 0.3, "{left:?} {:?}", fits[order[0]]);
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_good_brought_by_many_gets_cheaper() {
        let Some((_on, g)) = rival() else { return };
        let t = g.trade(1, None);
        let good = (0..g.world.goods.len()).find(|&x| g.world.goods[x].class > 1 && t.market[x].most > 0.0 && t.price[x] > 0.0).unwrap();
        let price = [0.0, 8.0, 20.0].map(|more| t.later(good, more));
        assert!(price[0] > price[1] && price[1] > price[2], "{price:?}");
        let g = &g.world.goods[good];
        assert!(price[2] >= t.price[good] * g.min_price / g.max_price * 0.9, "{price:?}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_train_that_stopped_earning_is_seen_to_first() {
        let Some((_on, mut g)) = rival() else { return };
        let o = offer(&g).unwrap();
        (0..3).for_each(|_| g.ai_buy(1, o.engine, &o.round).unwrap());
        let year = (YEAR / g.calendar.turns as f32) as usize;
        let slot = g.calendar.slot();
        for t in &mut g.trains {
            t.counter = 6 * YEAR as u32;
            t.stats.revenue = [5_000; 60].to_vec().try_into().unwrap();
        }
        assert!((0..3).all(|i| g.sank(i).is_none()));
        (1..=year).for_each(|k| g.trains[2].stats.revenue[(slot + 60 - k) % 60] = 100);
        assert_eq!(g.sank(2), Some(100.0 * year as f32));
        // the turn is another's, and yet that one is sold or sent elsewhere
        (g.players[1].ai_state.fleet, g.players[1].ai_state.fleet_after, g.ticks) = (0, 0, 128);
        let (id, stops) = (g.trains[2].id, g.trains[2].stops.clone());
        g.ai_fleet_well(1);
        assert!(g.trains.iter().find(|t| t.id == id).is_none_or(|t| t.stops != stops || t.reviewed > 0));
        // a new round has its time to show what it is worth
        g.trains[0].reviewed = g.calendar.months(g.trains[0].counter);
        (1..=year).for_each(|k| g.trains[0].stats.revenue[(slot + 60 - k) % 60] = 100);
        assert!(g.sank(0).is_none());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_patent_is_worth_what_it_brings() {
        let Some((_on, mut g)) = rival() else { return };
        let kind = |g: &Game, kind: u8| g.world.patents.iter().position(|x| x.kind == kind).unwrap();
        let ask =
            |k: usize| crate::game::Auction { industry: 0, bid: 50_000, leader: 0, ticks: 120, patent: Some(k), led: false, since: 0 };
        let keep = kind(&g, crate::events::MAINTENANCE);
        assert_eq!(g.auction_worth(1, &ask(keep)), 0.0, "nothing without a train");
        let o = offer(&g).unwrap();
        g.ai_buy(1, o.engine, &o.round).unwrap();
        let one = g.auction_worth(1, &ask(keep));
        g.ai_buy(1, o.engine, &o.round).unwrap();
        let two = g.auction_worth(1, &ask(keep));
        assert!(one > 0.0 && two > 1.5 * one, "{one} {two}");
        assert!(g.events.held.is_empty());
        let track = kind(&g, crate::events::TRACK_COST);
        assert!(g.auction_worth(1, &ask(track)) > 0.0);
        g.goals.end_year = g.calendar.year + 2;
        assert!(g.auction_worth(1, &ask(keep)) < 0.4 * two, "for two years only");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn freight_is_not_given_to_an_engine_for_passengers() {
        let Some((_on, mut g)) = rival() else { return };
        g.calendar.year = 1950;
        let engines = g.engines_to_choose(1);
        g.world.engines[engines[0]].passengers_and_mail_only = true;
        let mut t = g.trade(1, None);
        let (a, b) = (g.place_of(0), g.place_of(1));
        let coal = g.world.goods.iter().position(|x| x.name == "Coal").unwrap();
        for q in [a, b] {
            (t.places[q].raw, t.places[q].works, t.places[q].made) = (Vec::new(), Vec::new(), Vec::new());
        }
        t.places[a].raw = vec![(coal, 6.0, 8.0)];
        t.places[b].takes = 1 << coal;
        let net = g.net_of(&t, &[0, 1]);
        let o = g.best_round(&t, &net, &engines, None).unwrap();
        assert!(!g.world.engines[o.engine].passengers_and_mail_only && o.gain > 0.0);
        let gain = |g: &Game| g.look(&t, &net, &engines[..1], &[0, 1]).unwrap().gain;
        assert!(gain(&g) < 0.0);
        g.world.engines[engines[0]].passengers_and_mail_only = false;
        assert!(gain(&g) > 0.0, "it is the engine that can't");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_round_no_train_can_run_is_left_alone() {
        let Some((_on, mut g)) = rival() else { return };
        g.demo("Baltimore", "Washington").unwrap();
        let t = g.trade(1, None);
        let mut net = g.net_of(&t, &[0, 1, 2]);
        assert!(net.legs[0][2].long.is_infinite() && net.legs[2][1].long.is_infinite());
        let round = |net: &Net| g.best_round(&t, net, &g.engines_to_choose(1), None).unwrap().round;
        assert_eq!(round(&net), [0, 1]);
        // as if a way led from each to each, only not from the platform a train comes to
        for (a, b) in [(0, 2), (2, 0), (1, 2), (2, 1)] {
            net.legs[a][b] = Leg { long: 0.5 * net.legs[0][1].long, rise: 0.0, harm: 0.0 };
        }
        assert_eq!(round(&net), [0, 1]);
        // nobody knows it of a station yet to be built
        net.halts[2].station = None;
        assert!(round(&net).contains(&2));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_new_line_does_not_stand_in_the_way_of_the_old_one() {
        let Some((_on, mut g)) = rival() else { return };
        while let Some(o) = offer(&g) {
            g.ai_buy(1, o.engine, &o.round).unwrap();
        }
        let line = |g: &Game, stake: f32| {
            let mut t = g.trade(1, None);
            t.lines.stake.iter_mut().for_each(|s| *s *= stake);
            let mut net = g.net_of(&t, &[0, 1]);
            g.best_line(1, &t, &[0, 1], &mut net, &g.engines_to_choose(1), g.taste(1, &t)).0
        };
        // from the station where the trains of the other line earn a fortune just as well
        let gain = [1.0, 1_000.0].map(|stake| line(&g, stake).expect("a line pays").gain);
        assert!(gain[0] > 0.0 && gain[1] > 0.5 * gain[0], "{gain:?}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn from_a_village_a_rival_looks_two_lines_ahead() {
        let Some((_on, mut g)) = rival() else { return };
        let mine = [g.place_of(0), g.place_of(1)];
        let n = g.world.cities.len();
        for q in 0..g.producers.len() {
            let at = q.checked_sub(n).and_then(|i| g.world.industries[i].city).unwrap_or(q);
            if mine.contains(&at) {
                g.producers[q].recipes.clear();
            }
        }
        g.players[1].cash = 100_000;
        let Some(crate::ai::Job::Connect) = g.ai_choose_well(1) else { panic!("it does not start") };
        // without a train it borrows, and heads for a place that has something to trade
        let s = &g.players[1].ai_state;
        assert!(s.debt && s.wanted.is_some_and(|w| w > 100_000));
        let to = s.pending.as_ref().unwrap().1.to;
        let t = g.trade(1, None);
        assert!(!mine.contains(&to) && (0..g.producers.len()).any(|q| !mine.contains(&q) && t.trades(to, q)));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn what_failed_is_tried_again_after_some_years() {
        let Some((_on, mut g)) = rival() else { return };
        g.ticks = 1_000;
        g.players[1].ai_state.gave_up = vec![(0, 5, 1_001), (1, 5, 1_000)];
        assert!(g.hopeless(1, 0, 5) && !g.hopeless(1, 1, 5) && !g.hopeless(1, 0, 6));
        g.ai_choose_well(1);
        assert_eq!(g.players[1].ai_state.gave_up, [(0, 5, 1_001)]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_keeps_clear_of_the_humans_towns_for_some_years() {
        let Some((_on, mut g)) = rival() else { return };
        let to = |g: &mut Game| {
            g.ai_choose_well(1);
            g.players[1].ai_state.plan_after = 0;
            g.players[1].ai_state.pending.take().map(|c| c.1.to)
        };
        while let Some(o) = offer(&g) {
            g.ai_buy(1, o.engine, &o.round).unwrap();
        }
        g.players[1].cash = 5_000_000;
        let first = to(&mut g).expect("a line pays");
        let mut s = g.net.stations[0].clone();
        s.owner = 0;
        s.serves = match first.checked_sub(g.world.cities.len()) {
            None => crate::network::Serves::City(first),
            Some(i) => crate::network::Serves::Industry(i),
        };
        g.net.stations.push(s);
        g.players[1].ai_state.avoid = true;
        assert!(to(&mut g).is_some_and(|q| q != first));
        // as long as anything else pays
        let others = g.ai_places().into_iter().filter(|&q| q != first);
        g.players[1].ai_state.gave_up = others.flat_map(|q| [(0, q, u64::MAX), (1, q, u64::MAX)]).collect();
        assert_eq!(to(&mut g), Some(first));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_looks_its_trains_over() {
        let Some((_on, mut g)) = rival() else { return };
        // an engine of forty years costs more than it is worth
        g.ai_buy(1, g.engines_for_sale()[0], &[0, 1]).unwrap();
        g.trains[0].counter = 40 * 192;
        g.calendar.year += 40;
        g.ai_fleet_well(1);
        assert_eq!(g.trains[0].counter, 0);
        // of five trains for the work of one or two the others go, one at a time
        for _ in 0..4 {
            g.ai_buy(1, g.engines_for_sale()[0], &[0, 1]).unwrap();
        }
        g.trains.iter_mut().for_each(|t| t.counter = 500);
        for _ in 0..12 {
            let before = g.trains.len();
            g.players[1].ai_state.fleet_after = 0;
            g.ai_fleet_well(1);
            assert!(before - g.trains.len() <= 1);
        }
        assert!((1..4).contains(&g.trains.len()), "{}", g.trains.len());
        // and not all of them on one turn
        let n = g.trains.len();
        g.ai_fleet_well(1);
        assert_eq!(g.trains.len(), n);
        assert!(g.players[1].ai_state.fleet_after > g.ticks);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_train_is_judged_by_what_it_took() {
        let Some((_on, mut g)) = rival() else { return };
        for _ in 0..5 {
            g.ai_buy(1, g.engines_for_sale()[0], &[0, 1]).unwrap();
        }
        let look = |g: &mut Game| {
            for _ in 0..5 {
                g.players[1].ai_state.fleet_after = 0;
                g.ai_fleet_well(1);
            }
            g.trains.len()
        };
        // not before it has had its time, on this round
        g.trains.iter_mut().for_each(|t| t.counter = TRIAL - 1);
        assert_eq!(look(&mut g), 5);
        g.trains.iter_mut().for_each(|t| (t.counter, t.reviewed) = (TRIAL + 160, 11));
        assert_eq!(look(&mut g), 5);
        // nor while a job that goes by the trains there are is in hand
        g.trains.iter_mut().for_each(|t| (t.counter, t.reviewed) = (TRIAL, 0));
        g.players[1].ai_state.job = Some(crate::ai::Job::Upgrade(0));
        assert_eq!(look(&mut g), 5);
        g.players[1].ai_state.job = None;
        // and what takes well stays, whatever it should
        g.trains.iter_mut().for_each(|t| t.stats.revenue = vec![20_000; 60]);
        assert_eq!(look(&mut g), 5);
        g.trains.iter_mut().for_each(|t| t.stats.revenue = vec![0; 60]);
        assert!(look(&mut g) < 5);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn what_a_train_brings_does_not_count_against_itself() {
        let Some((_on, mut g)) = rival() else { return };
        g.ai_buy(1, g.engines_for_sale()[0], &[0, 1]).unwrap();
        g.trains[0].counter = 10_000;
        let t = g.trade(1, None);
        let r = &t.runners[0];
        let (x, loads) = r.flows.iter().zip(&r.outlook.loads).map(|(x, l)| (*x, *l)).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        g.markets[x.good].brought = loads;
        let brought = |g: &Game, but: Option<usize>| g.trade(1, but).market[x.good].brought;
        assert_eq!(brought(&g, None), loads);
        assert!(brought(&g, Some(0)) < 0.05 * loads);
        // while it is new little of it is there yet
        g.trains[0].counter = 20;
        assert!(brought(&g, Some(0)) > 0.9 * loads);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_waits_for_the_money_of_its_plan() {
        let Some((_on, mut g)) = rival() else { return };
        while let Some(o) = offer(&g) {
            g.ai_buy(1, o.engine, &o.round).unwrap();
        }
        // with the money there it goes to work at once
        assert!(matches!(g.ai_choose_well(1), Some(crate::ai::Job::Connect | crate::ai::Job::Upgrade(_))));
        assert!(g.players[1].ai_state.wanted.is_some_and(|w| w > 0) && !g.players[1].ai_state.debt);
        // its trains bring enough to wait for more of it
        g.trains.iter_mut().for_each(|t| (t.counter, t.stats.revenue) = (TRIAL, vec![15_000; 60]));
        g.players[1].cash = 30_000;
        assert_eq!(g.ai_choose_well(1), None);
        let s = &g.players[1].ai_state;
        let wanted = s.wanted.expect("it saves for something");
        assert!(wanted > 30_000 && s.plan_after > g.ticks);
        // it does not think again till then, unless the money comes
        g.players[1].ai_state.scan = 1_000;
        assert_eq!((g.ai_choose_well(1), g.players[1].ai_state.scan), (None, 1_000));
        g.players[1].cash = wanted + 400_000;
        assert!(g.ai_choose_well(1).is_some());
    }

    #[test]
    fn a_rival_that_would_wait_for_years_borrows_once() {
        let of = |cash: f32, earns: Option<f32>| Taste { least: 0.0, thrift: 0.0, cash: 0.0, earns, tired: false }.with(cash);
        // three years' wait, ten years', and in debt already
        assert!(!of(100_000.0, Some(100_000.0)).borrows(400_000.0));
        assert!(of(100_000.0, Some(30_000.0)).borrows(400_000.0));
        assert!(!of(-10_000.0, Some(30_000.0)).borrows(400_000.0));
        // while its trains bring nothing it has no other way out, up to a point
        assert!(of(-10_000.0, Some(-5_000.0)).borrows(400_000.0));
        assert!(!of(-1_100_000.0, Some(-5_000.0)).borrows(400_000.0));
        // nor has one without any
        assert!(of(100_000.0, None).borrows(400_000.0) && !of(500_000.0, None).borrows(400_000.0));
        // track waits for the money once something earns, a train does not
        let owes = |earns, step| of(100_000.0, earns).owes_for(&Plan { step, gain: 1.0, price: 400_000.0 });
        assert!(!owes(Some(30_000.0), Step::Upgrade(0)) && owes(Some(30_000.0), Step::Train(vec![0, 1], 0)));
        assert!(owes(Some(1_000.0), Step::Upgrade(0)) && owes(None, Step::Upgrade(0)));
    }

    #[test]
    fn after_years_without_a_train_the_least_bad_plan_will_do() {
        let of = |tired: bool| Taste { least: 0.0, thrift: 0.0, cash: 0.0, earns: None, tired }.with(500_000.0);
        let line = |gain: f32, price: f32| Plan { step: Step::Upgrade(0), gain, price };
        let (bad, worse) = (line(-5_000.0, 1_200_000.0), line(-40_000.0, 1_000_000.0));
        assert!(!of(false).wants(&bad) && of(false).wants(&line(100_000.0, 400_000.0)));
        assert!(of(true).wants(&bad) && of(true).likes(&bad) > of(true).likes(&worse));
        assert_eq!(of(true).most(bad.gain), 500_000.0 + CREDIT);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn rivals_build_where_no_line_pays() {
        let _smart = Smart::on();
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        let dear = |x: f32| [1.0, x];
        g.set_rules(crate::rules::Rules {
            track: dear(3.0),
            stations: dear(1.5),
            engines: dear(1.5),
            upkeep: dear(5.0),
            fares: dear(0.75),
            freight: dear(0.75),
            ..Default::default()
        });
        g.add_ai(5);
        g.start_cities(None);
        let with_trains = |g: &Game| (1..=5).filter(|&p| g.trains.iter().any(|t| t.owner == p)).count();
        let mut early = 0;
        while (g.ticks as f32) < (TRIES + 4.0) * YEAR {
            g.step();
            if (g.ticks as f32) < TRIES * YEAR {
                early = with_trains(&g);
            }
        }
        assert!(early == 0 && with_trains(&g) >= 4, "{early}, then {}", with_trains(&g));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn what_a_train_took_goes_by_ticks_not_by_months() {
        let Some((_on, mut g)) = rival() else { return };
        g.ai_buy(1, g.engines_for_sale()[0], &[0, 1]).unwrap();
        // 100 a tick, months of 16 ticks and of 48
        for turns in [16, 48] {
            g.calendar.turns = turns;
            g.trains[0].stats.revenue = vec![100 * turns as i64; 60];
            assert!((g.took(0) - 19_200.0).abs() < 1.0, "{}", g.took(0));
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_new_line_gets_a_train_if_one_pays() {
        let Some((_on, mut g)) = rival() else { return };
        let mut serve = |to: Option<usize>| {
            g.players[1].ai_state.line_to = to;
            let bought = g.ai_serve_well(1).is_some();
            assert_eq!(g.players[1].ai_state.line_to, None);
            (bought, g.trains.len(), g.place_of(1))
        };
        let (.., to) = serve(None);
        assert_eq!(serve(Some(to)).1, 1);
        // until there is no work for one more
        while serve(Some(to)).0 {}
        assert!(serve(Some(to)).1 < 4);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn an_industry_is_worth_what_it_brings() {
        let Some((_on, mut g)) = rival() else { return };
        let n = g.world.cities.len();
        g.ai_buy(1, g.engines_for_sale()[0], &[0, 1]).unwrap();
        let i = (0..g.world.industries.len()).find(|&i| g.producers[n + i].in_city && g.producers[n + i].holder.is_none()).unwrap();
        g.players[0].cash = 1_000_000;
        g.actor = 0;
        let (value, yearly) = (g.industry_value(i), 70_000);
        g.producers[n + i].share = [yearly, 0, 0];
        g.start_auction(i).unwrap();
        g.step();
        let mut bids = std::collections::BTreeSet::new();
        for seed in 0..40 {
            g.rng = seed * 7_919;
            g.players[1].ai_state.bidding = None;
            g.ai_tick();
            bids.insert(g.players[1].ai_state.bidding.as_ref().expect("it takes part").value);
        }
        // the book price and ten years, never quite the same and never much more than it is worth
        let worth = value as f32 + yearly as f32 * years_worth(10.0);
        assert!(bids.len() > 3 && bids.iter().all(|&b| (0.75..1.05).contains(&(b as f32 / worth))), "{bids:?} for {worth}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn what_a_works_makes_is_known_whoever_holds_it() {
        let Some((_on, mut g)) = rival() else { return };
        let n = g.world.cities.len();
        let (q, k) = (n..g.producers.len())
            .find_map(|q| Some((q, g.producers[q].recipes.iter().position(|r| r.input.is_some() && r.output.is_some())?)))
            .unwrap();
        let made = |g: &Game| {
            let at = g.world.industries[q - n].city.unwrap_or(q);
            g.trade(1, None).places[at].made.iter().map(|m| m.1).sum::<f32>()
        };
        let before = made(&g);
        g.producers[q].recipes[k].worked = 1.0;
        // a new holder begins with no receipts
        g.producers[q].share = [0; 3];
        assert!(made(&g) > before);
    }
}
