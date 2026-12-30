//! Our own control of the trains (this branch only). In the original a train takes its way for
//! granted, waits in front of the first block another one is in and after a while runs through it.
//! Here every train has a plan of its way in time, to its next stop and the one after: the search
//! runs through the gaps the plans of the others leave in each block, so it takes the parallel
//! track, another platform or a place where the oncoming train can pass, whichever gets it there
//! first. On the way only the order counts in which the plans go through a block: a late train
//! holds the next one up, but no two ever stand in each other's way.
//!
//! All times are world ticks (4 a second).

use crate::game::Game;
use crate::network::{PieceId, Serves};
use crate::train::Train;
use crate::ways::{Rail, Run, piece_of, run_of};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

type Way = Vec<(PieceId, bool)>;

/// What setting off costs, and how long before a train comes to a block that has to be free for it
/// not to slow down (or, standing there, to be under way again).
const START: f32 = 8.0;
const LEAD: f32 = 12.0;
/// Turning round at a stop.
const TURN: f32 = 4.0;
/// How long a train stands at a stop until it has been seen to.
const PAUSE: u32 = 60;
/// A train that is held looks for something better this often.
const LOOK: u32 = 20;
/// Legs ahead in a plan: as a rule, and at most where others need it to go on from a stop.
const LEGS: usize = 2;
const MOST: usize = 4;
/// Later than any plan: the order of those that cannot be reckoned as things stand.
const LATE: f32 = 500_000.0;
const NEVER: f32 = f32::INFINITY;
/// Some time after all that can be reckoned.
const BEYOND: f32 = 1e8;
const NONE: usize = usize::MAX;
/// Where no way is found that keeps to the blocks a train goes as far as it can, and through what
/// is in its way when it has stood there for so long.
const YIELD: f32 = crate::train::STUCK_TICKS as f32;
/// When plans are weighed whoever stands at the end of its own goes on this long after it has been
/// seen to: it has a way by then as a rule, and nobody is held up for good.
const ONWARD: f32 = 100.0;

/// What a search takes the others for.
#[derive(Clone, Copy, PartialEq)]
enum Others {
    /// As they are planned; where a plan ends its train stays.
    Planned,
    /// Those at the end of their plans go on in time.
    GoOn,
    /// And those that cannot be reckoned are out of the way some time.
    GiveWay,
}

/// What slowing down for a stop costs a train that takes `rate` ticks a unit (as measured).
fn brake(rate: f32) -> f32 {
    const COSTS: [(f32, f32); 5] = [(10.0, 0.0), (35.0, 5.0), (60.0, 7.0), (90.0, 13.0), (160.0, 16.0)];
    let mph = 1.0 / (rate * crate::ways::PER_STEP).max(1e-6);
    let k = COSTS.iter().position(|c| c.0 > mph).unwrap_or(COSTS.len());
    if k == 0 || k == COSTS.len() {
        return COSTS[k.min(COSTS.len() - 1)].1;
    }
    let [(v0, c0), (v1, c1)] = [COSTS[k - 1], COSTS[k]];
    c0 + (c1 - c0) * (mph - v0) / (v1 - v0)
}

fn round(t: f32) -> f32 {
    (t * 16.0).round() / 16.0
}

/// A train's plan, kept with it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Plan {
    /// When it comes to each piece of the leg it is on (at a stop: of the next one), and of those
    /// after that.
    pub legs: Vec<Vec<(Run, f32)>>,
    /// Ticks it has stood at this stop, and as a rule stands at one.
    pub stood: u32,
    pub pause: u32,
    /// Ready to leave its stop, but it has to wait there.
    pub shut: bool,
    /// Its turn will come: the plan can be reckoned to its end.
    pub hope: bool,
    /// When it was to come to the last stop of its plan when that was made, and whether it is to be
    /// later by now.
    pub due: f32,
    pub late: bool,
}

impl Plan {
    /// Piece `p` was split: its second part is piece `new`.
    pub fn split(&mut self, p: PieceId, new: PieceId) {
        for leg in self.legs.iter_mut().filter(|l| l.iter().any(|d| d.0 / 2 == p)) {
            let parts = |&(r, t): &(Run, f32)| match piece_of(r) {
                (q, true) if q == p => vec![(r, t), (run_of((new, true)), t)],
                (q, false) if q == p => vec![(run_of((new, false)), t), (r, t)],
                _ => vec![(r, t)],
            };
            *leg = leg.iter().flat_map(parts).collect();
        }
    }

    /// Piece `removed` is gone and piece `moved` has its number.
    pub fn renumber(&mut self, removed: PieceId, moved: PieceId) {
        if let Some(k) = self.legs.iter().position(|l| l.iter().any(|d| d.0 / 2 == removed)) {
            self.legs.truncate(k);
        }
        for d in self.legs.iter_mut().flatten().filter(|d| d.0 / 2 == moved) {
            d.0 = run_of((removed, piece_of(d.0).1));
        }
    }
}

/// What the control keeps between the steps.
#[derive(Default)]
pub struct Traffic {
    /// Per block the trains that are to come through, each with its time.
    board: Vec<Vec<(f32, usize)>>,
}

/// One leg of a plan: the stop it leads to (its number in the train's list) and the way there with
/// the times. The first one begins with the piece the head is on, or at a stop with the platform.
#[derive(Clone)]
struct Leg {
    stop: usize,
    way: Vec<(Run, f32)>,
}

/// A halt at a stop: where the head comes to a stand and sets out again, and how long it stands.
#[derive(Clone, Copy)]
struct Halt {
    come: f32,
    go: f32,
    wait: f32,
}

const NO_HALT: Halt = Halt { come: NEVER, go: NEVER, wait: 0.0 };

/// A piece of track on the way of a train.
#[derive(Clone, Copy)]
struct Cell {
    run: Run,
    block: usize,
    /// Which leg it is on; `NONE` for the track behind the train.
    leg: usize,
    /// The platform a leg begins on. The train may have turned round for it: a new axis, with the
    /// head at `head`; its `halt.come` is still on the axis before.
    begins: bool,
    turned: bool,
    /// The axis began with a turn: the head sets out from where it stood.
    stood: bool,
    head: f32,
    x: f32,
    len: f32,
    time: f32,
    /// Length of the train.
    long: f32,
    /// The halt in it or further on.
    halt: Halt,
}

/// When the head comes to a cell, comes to a stand in it, goes on and is out of it.
#[derive(Clone, Copy)]
struct Times {
    at: f32,
    came: f32,
    went: f32,
    out: f32,
}

impl Cell {
    fn end(&self) -> f32 {
        self.x + self.len
    }

    fn from(&self) -> f32 {
        self.x.max(self.head.min(self.end()))
    }

    fn rate(&self) -> f32 {
        self.time / self.len.max(1.0)
    }

    fn halts(&self) -> bool {
        !self.turned && self.halt.go <= self.end()
    }

    fn start(&self) -> f32 {
        if self.stood && self.x <= self.head && self.head < self.end() { START } else { 0.0 }
    }

    /// When the head stands at `pos`, having come to this cell at `at`.
    fn arrives(&self, at: f32, pos: f32) -> f32 {
        let way = pos - self.from();
        if way > 1.0 { at + self.start() + self.rate() * way + brake(self.rate()) } else { at }
    }

    fn times(&self, at: f32) -> Times {
        let (from, end) = (self.from(), self.end());
        if self.halts() {
            let came = self.arrives(at, self.halt.come);
            let went = came + self.halt.wait;
            return Times { at, came, went, out: went + START + self.rate() * (end - self.halt.go.max(from)).max(0.0) };
        }
        Times { at, came: NEVER, went: NEVER, out: at + self.start() + self.rate() * (end - from) }
    }

    /// When the head is at `pos` in it.
    fn passes(&self, t: &Times, pos: f32) -> f32 {
        if self.halts() && pos > self.halt.come {
            if pos <= self.halt.go { t.went } else { t.out - self.rate() * (self.end() - pos).max(0.0) }
        } else {
            (t.at + self.start() + self.rate() * (pos - self.from()).max(0.0)).min(t.out)
        }
    }
}

/// Of the cells `behind` a train, the last one first, the one in `block` that is still under it as
/// its head comes to `x`.
fn still_in<'a>(behind: impl Iterator<Item = (usize, &'a Cell)>, block: usize, x: f32) -> Option<usize> {
    let mut long = None;
    // on the axis before a turn: where it halted, then the end of the train
    let (mut halted, mut tail) = (None, None);
    for (k, c) in behind {
        let l = *long.get_or_insert(c.long);
        if let Some(come) = halted.take() {
            tail = Some(come - c.long);
        }
        let there = tail.map_or(c.end() + l > x, |t| c.end() > t);
        if !there {
            return None;
        }
        if c.block == block {
            return Some(k);
        }
        if c.turned {
            if tail.is_some() || x >= c.head {
                return None;
            }
            halted = Some(c.halt.come);
        }
    }
    None
}

/// The way of a train as planned.
#[derive(Clone)]
struct Trip {
    train: usize,
    /// How far from a closed block it halts.
    stand: f32,
    /// It goes regardless of the blocks; it is left out.
    free: bool,
    gone: bool,
    /// Under way, not at a stop.
    running: bool,
    /// How long it would stand where its plan ends.
    pause: f32,
    /// Legs of the plan it goes by: none where the plan does not begin where it stands.
    legs: usize,
    cells: Vec<Cell>,
    keys: Vec<f32>,
    visit: Vec<usize>,
    /// How many of the cells it is on or past now.
    under: usize,
    /// As far as reckoned.
    times: Vec<Times>,
    open: Vec<(usize, f32)>,
}

#[derive(Clone)]
struct Visit {
    train: usize,
    /// On the leg its train is under way on.
    first: bool,
    key: f32,
    enter: f32,
    leave: f32,
}

/// The ways of all the trains of a railroad in time.
#[derive(Clone)]
struct Picture {
    trips: Vec<Trip>,
    visits: Vec<Visit>,
    /// Per block its visits in the order of their keys.
    order: Vec<Vec<usize>>,
    /// Those at the end of their plans go on in time.
    onward: bool,
}

/// A way a train could take: what it comes to for all of them, how they all go by their plans then,
/// and how if everyone goes on from the end of its own.
struct Offer {
    all: f64,
    found: Found,
    planned: Picture,
    onward: Picture,
}

/// How a train stands now.
struct Base {
    under: Vec<Cell>,
    /// At a stop or coming to stand there, with the way it leaves still open: the platform.
    open: Option<usize>,
    halt: Halt,
    /// Where the head is once it has turned round there.
    back: f32,
}

/// What a search needs to know of its train.
struct Seek {
    train: usize,
    base: Base,
    /// The stops ahead (numbers in its list) with their tracks, and its length on the way to each.
    stops: Vec<usize>,
    tracks: Vec<Vec<PieceId>>,
    longs: Vec<f32>,
    pause: f32,
    stand: f32,
    /// Ticks it takes for each run.
    time: Vec<f32>,
    /// Per leg the time from the start of each run to the end of it all, by the track alone, and
    /// what comes after each platform.
    left: Vec<Vec<f32>>,
    after: Vec<Vec<(Run, f32)>>,
}

struct Found {
    legs: Vec<Leg>,
    /// What each leg comes to, with the time to the last stop as far as known.
    cost: Vec<f32>,
    /// The blocks it goes through.
    through: Vec<(usize, f32)>,
    /// Those it waits for, the first one first: until when, and how long.
    waits: Vec<(usize, f32, f32)>,
}

impl Train {
    /// The stop after stop `k` of its list, past any at the station it stands at.
    pub(crate) fn follows(&self, k: usize, station: usize) -> Option<usize> {
        let n = self.stops.len();
        (1..=n).map(|j| (k + j) % n).find(|&m| self.stops[m] != station)
    }

    /// At its stop or on the platform's track, not yet on the way of the next leg.
    fn opens(&self, end: usize) -> bool {
        !self.turned && (self.serving.is_some() || self.route_index(self.dist) >= end)
    }

    /// How long it stands at a stop as a rule.
    fn pause(&self) -> f32 {
        if self.table.pause == 0 { PAUSE as f32 } else { self.table.pause as f32 }
    }

    /// How much longer it will stand at this one: when it has been there for longer than it stands
    /// as a rule, as much again as it is late.
    fn left_to_stand(&self) -> f32 {
        if self.departing() && self.table.shut {
            return 0.0;
        }
        let left = self.pause() - self.table.stood as f32;
        if left < 0.0 { 8.0 - left } else { left.max(4.0) }
    }

    /// The times of its plan as they fit the track it has ahead now: a leg may be over, or its way
    /// have been changed.
    fn settle_plan(&mut self, end: usize) {
        let fits = |leg: &[(Run, f32)], way: &[(PieceId, bool)]| {
            leg.len() >= way.len() && leg.iter().rev().zip(way.iter().rev()).all(|(d, w)| d.0 == run_of(*w))
        };
        let opens = self.opens(end);
        let way: &[(PieceId, bool)] =
            if opens { self.loop_plan.front().map_or(&[], |l| &l.1) } else { &self.route()[self.route_index(self.dist).min(end)..=end] };
        let first = if way.is_empty() { None } else { self.table.legs.iter().position(|l| fits(l, way)) };
        let later = usize::from(opens || self.turned);
        let keep = first.map_or(0, |f| {
            1 + self.table.legs[f + 1..]
                .iter()
                .zip(self.loop_plan.iter().skip(later))
                .take_while(|(l, p)| l.len() == p.1.len() && fits(l, &p.1))
                .count()
        });
        let long = way.len();
        self.table.legs.drain(..first.unwrap_or(self.table.legs.len()));
        self.table.legs.truncate(keep);
        // (where the platform was cut in two under it the way begins on the part that is left)
        if opens && let Some(leg) = self.table.legs.first_mut() {
            leg.drain(..leg.len() - long);
        }
    }

    /// When it comes to piece `k` of its route, whose platform is piece `end`.
    fn due_at(&self, k: usize, end: usize) -> Option<f32> {
        let (leg, j) = if self.opens(end) {
            (0, k.checked_sub(end)?)
        } else if k <= end {
            (0, (self.table.legs.first()?.len() + k).checked_sub(end + 1)?)
        } else {
            (1, k - end)
        };
        self.table.legs.get(leg)?.get(j).filter(|d| d.0 == run_of(self.route()[k])).map(|d| d.1)
    }
}

/// When the block of visit `v` is left by all that go before it.
fn gate(order: &[usize], visits: &[Visit], v: usize, stays: Option<usize>) -> Option<f32> {
    let mine = visits[v].train;
    let mut free = f32::NEG_INFINITY;
    for u in order.iter().take_while(|&&u| u != v).map(|&u| &visits[u]) {
        if u.train == mine || (u.enter == NEVER && stays == Some(u.train)) {
            continue;
        }
        if u.leave == NEVER {
            return None;
        }
        free = free.max(u.leave);
    }
    Some(free)
}

fn stretch(open: &mut Vec<(usize, f32)>, v: usize, end: f32) {
    match open.iter_mut().find(|o| o.0 == v) {
        Some(o) => o.1 = end,
        None => open.push((v, end)),
    }
}

impl Trip {
    /// One step further: on to the next piece, or away from a stop the other way round; at the end of
    /// it all what it leaves behind, with `onward` where it stands as well.
    fn advance(&mut self, visits: &mut [Visit], order: &[Vec<usize>], stays: Option<usize>, onward: bool) -> bool {
        let on = self.times.len();
        let (c, now) = (self.cells[on - 1], self.times[on - 1]);
        let Some(&n) = self.cells.get(on) else {
            let had = self.open.len();
            self.open.retain(|&(u, e)| {
                let gone = c.passes(&now, e + c.long);
                if e + c.long <= c.end() && gone < NEVER {
                    visits[u].leave = gone;
                } else if onward {
                    visits[u].leave = now.came.min(BEYOND) + self.pause + ONWARD;
                }
                visits[u].leave == NEVER
            });
            return self.open.len() < had;
        };
        if now.out == NEVER && !n.turned {
            return false;
        }
        if n.turned {
            let came = c.arrives(now.at, n.halt.come);
            let last = (on + 1..self.cells.len()).take_while(|&m| !self.cells[m].turned && self.cells[m].x < n.head).last().unwrap_or(on);
            let mut at = came + n.halt.wait;
            for m in on..=last {
                let v = self.visit[m];
                if visits[v].enter == NEVER && !self.free {
                    let Some(open) = gate(&order[self.cells[m].block], visits, v, stays) else { return false };
                    at = at.max(open + LEAD);
                }
            }
            let kept = &self.visit[on..=last];
            for (u, e) in std::mem::take(&mut self.open) {
                if e + c.long <= n.halt.come {
                    visits[u].leave = c.passes(&now, e + c.long).min(came);
                } else if !kept.contains(&u) {
                    visits[u].leave = at;
                }
            }
            for m in on..=last {
                let (v, x) = (self.visit[m], self.cells[m]);
                visits[v].enter = visits[v].enter.min(at);
                stretch(&mut self.open, v, x.end());
                let t = x.times(at);
                self.times.push(if m == on { Times { came, went: at, ..t } } else { t });
            }
            return true;
        }
        let v = self.visit[on];
        let (mut at, mut waits) = (now.out, false);
        if visits[v].enter == NEVER && !self.free {
            let Some(open) = gate(&order[n.block], visits, v, stays) else { return false };
            if at < open + LEAD {
                (at, waits) = (open + LEAD, true);
            }
        }
        let hold = n.x - if waits { self.stand } else { 0.0 };
        self.open.retain(|&(u, e)| {
            let clear = e + c.long;
            if clear <= n.x {
                visits[u].leave = if clear <= hold { c.passes(&now, clear) } else { at };
            }
            clear > n.x
        });
        visits[v].enter = visits[v].enter.min(at);
        stretch(&mut self.open, v, n.end());
        self.times.push(n.times(at));
        true
    }

    /// When it comes to a stand at the end of each leg.
    fn comes(&self) -> Vec<f32> {
        let mut out = Vec::new();
        for (c, t) in self.cells.iter().zip(&self.times).filter(|x| x.0.leg != NONE && x.1.came < NEVER) {
            let leg = if c.halt.wait == NEVER { Some(c.leg) } else { c.leg.checked_sub(1) };
            if leg == Some(out.len()) {
                out.push(t.came);
            }
        }
        out
    }

    /// It comes to the end of its plan.
    fn ends(&self) -> bool {
        self.times.len() == self.cells.len()
    }
}

impl Picture {
    fn new(g: &Game, owner: usize, rail: &Rail) -> Self {
        let blocks = g.blocks.iter().max().map_or(0, |m| m + 1);
        let trips = (0..g.trains.len()).filter(|&i| g.trains[i].owner == owner).map(|i| g.trip(i, rail, &g.plan_of(i))).collect();
        let mut p = Self { trips, visits: Vec::new(), order: vec![Vec::new(); blocks], onward: false };
        p.sort();
        p
    }

    /// Which stretches of the ways are in one block, and who comes first in each.
    fn sort(&mut self) {
        self.visits.clear();
        self.order.iter_mut().for_each(Vec::clear);
        for t in self.trips.iter_mut().filter(|t| !t.gone) {
            t.visit.clear();
            for (k, c) in t.cells.iter().enumerate() {
                let same = still_in(t.cells[..k].iter().enumerate().rev(), c.block, c.x);
                let v = same.map(|j| t.visit[j]).unwrap_or_else(|| {
                    self.visits.push(Visit { train: t.train, first: c.leg == 0 && t.running, key: t.keys[k], enter: NEVER, leave: NEVER });
                    self.order[c.block].push(self.visits.len() - 1);
                    self.visits.len() - 1
                });
                t.visit.push(v);
            }
        }
        for o in &mut self.order {
            o.sort_by(|&a, &b| {
                self.visits[a].key.total_cmp(&self.visits[b].key).then(self.visits[a].train.cmp(&self.visits[b].train)).then(a.cmp(&b))
            });
        }
    }

    /// Reckon when each train comes where, everyone in the order of the keys. With `stays` that
    /// train does not move at all.
    fn reckon(&mut self, stays: Option<usize>) {
        for v in &mut self.visits {
            (v.enter, v.leave) = (NEVER, NEVER);
        }
        for t in self.trips.iter_mut().filter(|t| !t.gone) {
            t.times.clear();
            t.open.clear();
            for k in 0..t.under {
                self.visits[t.visit[k]].enter = 0.0;
                stretch(&mut t.open, t.visit[k], t.cells[k].end());
                t.times.push(t.cells[k].times(0.0));
            }
        }
        let mut moved = true;
        while std::mem::take(&mut moved) {
            for t in self.trips.iter_mut().filter(|t| !t.gone && stays != Some(t.train)) {
                while t.advance(&mut self.visits, &self.order, stays, self.onward) {
                    moved = true;
                }
            }
        }
    }

    /// The same with everyone going on from the end of its plan.
    fn going_on(&self) -> Self {
        let mut p = self.clone();
        p.onward = true;
        p.reckon(None);
        p
    }

    fn trip(&self, train: usize) -> Option<&Trip> {
        self.trips.iter().find(|t| t.train == train)
    }

    /// The plan of a train as it might be.
    fn put(&mut self, trip: Trip) {
        if let Some(t) = self.trips.iter_mut().find(|t| t.train == trip.train) {
            *t = trip;
        }
        self.sort();
    }

    fn hide(&mut self, train: usize, gone: bool) {
        if let Some(t) = self.trips.iter_mut().find(|t| t.train == train) {
            t.gone = gone;
        }
        self.sort();
    }

    /// The times reckoned become the order.
    fn adopt(&mut self, now: f32) {
        for t in self.trips.iter_mut().filter(|t| !t.free && !t.gone) {
            let mut on = None;
            for k in t.under..t.cells.len() {
                let key = later(now, t.times.get(k), t.keys[k]);
                t.keys[k] = key;
                if on.replace(t.visit[k]) != Some(t.visit[k]) && !t.visit[..k].contains(&t.visit[k]) {
                    self.visits[t.visit[k]].key = key;
                }
            }
        }
    }

    /// When the trains other than `but` come to their stops, all together; one that does not get
    /// there counts for much.
    fn total(&self, but: usize) -> f64 {
        let of = |t: &Trip| if t.ends() || t.free { t.comes().iter().map(|&c| f64::from(c)).sum() } else { 1e5 };
        self.trips.iter().filter(|t| t.train != but).map(of).sum()
    }

    /// Who leaves block `b` at `at`, if that train has yet to come there.
    fn before(&self, b: usize, at: f32, but: usize) -> Option<usize> {
        let of = |v: &&Visit| v.train != but && v.enter > 0.0 && v.enter < NEVER && (v.leave - at).abs() < 0.01;
        self.order[b].iter().map(|&v| &self.visits[v]).find(of).map(|v| v.train)
    }

    /// Whether train `t` stands for good where its plan ends, and when it could go on from there.
    fn rests(&self, v: &Visit) -> Option<f32> {
        let t = self.trip(v.train)?;
        (v.leave == NEVER && t.ends() && !t.free).then(|| t.times.last().map_or(0.0, |x| x.came.min(1e9)) + t.pause + 60.0)
    }

    /// Per block when the trains other than `but` are in it; of those `let_by` only where they are
    /// now.
    fn busy(&self, but: usize, others: Others, let_by: &[usize]) -> Vec<Vec<(f32, f32)>> {
        self.order
            .iter()
            .map(|visits| {
                let of = |v: &Visit| {
                    let leave = match others {
                        Others::Planned => v.leave,
                        Others::GoOn => self.rests(v).unwrap_or(v.leave),
                        Others::GiveWay if v.leave == NEVER => self.rests(v).unwrap_or(v.enter.max(0.0) + 2.0 * YIELD),
                        Others::GiveWay => v.leave,
                    };
                    if v.enter == NEVER { (BEYOND, BEYOND) } else { (v.enter, leave) }
                };
                // (one that waits for `but` will come some time: no place to stay for good)
                let here = |v: &Visit| v.enter <= 0.0 || !let_by.contains(&v.train);
                let counts = |v: &&Visit| v.train != but && here(v) && (v.enter < NEVER || v.first && others != Others::GiveWay);
                let mut b: Vec<(f32, f32)> = visits.iter().map(|&v| &self.visits[v]).filter(counts).map(of).collect();
                b.sort_by(|a, c| a.0.total_cmp(&c.0));
                b
            })
            .collect()
    }

    /// The first train that rests for good in the way of `found`.
    fn in_the_way(&self, found: &Found, but: usize) -> Option<usize> {
        let mut first: Option<(f32, usize)> = None;
        for &(b, at) in &found.through {
            for v in self.order[b].iter().map(|&v| &self.visits[v]).filter(|v| v.train != but && v.enter < at) {
                if self.rests(v).is_some() && first.is_none_or(|f| v.enter < f.0) {
                    first = Some((v.enter, v.train));
                }
            }
        }
        first.map(|f| f.1)
    }
}

/// What a time becomes in a plan: `at` as reckoned, or `was` after all that can be.
fn later(now: f32, at: Option<&Times>, was: f32) -> f32 {
    match at {
        Some(t) if t.at < NEVER => round(now + t.at),
        _ if was < LATE => LATE + was,
        _ => was,
    }
}

#[derive(Clone, Copy)]
struct Label {
    cell: Cell,
    t: Times,
    /// The gap in its block.
    since: f32,
    until: f32,
    prev: usize,
}

struct Search<'a> {
    g: &'a Game,
    rail: &'a Rail,
    s: &'a Seek,
    busy: Vec<Vec<(f32, f32)>>,
    labels: Vec<Label>,
    heap: BinaryHeap<(Reverse<u64>, usize, bool)>,
}

impl Search<'_> {
    fn behind(&self, c: usize) -> impl Iterator<Item = (usize, &Cell)> {
        std::iter::successors(Some(c), |&m| Some(self.labels[m].prev).filter(|&p| p != NONE)).map(|m| (m, &self.labels[m].cell))
    }

    fn put(&mut self, label: Label, left: f32) {
        if left < NEVER && label.t.at < NEVER {
            self.labels.push(label);
            self.heap.push((Reverse(((label.t.out + left).max(0.0) * 16.0) as u64), self.labels.len() - 1, false));
        }
    }

    /// The least time left from the end of run `r` on leg `leg`.
    fn on(&self, leg: usize, r: Run) -> f32 {
        self.rail.next[r].iter().map(|&q| self.s.left[leg][q]).fold(NEVER, f32::min)
    }

    /// Turned round at the stop, the head at `back`, after a halt at `come` on the axis of `prev`.
    fn turn(&mut self, prev: usize, platform: Run, leg: usize, come: f32, back: f32, wait: f32) {
        let p = self.labels[prev];
        let came = p.cell.arrives(p.t.at, come);
        let at = came + wait + TURN;
        // out of what is behind before it halts, and the blocks it stands in are its own until it
        // sets out
        for (m, b) in self.behind(prev) {
            let clear = b.end() + p.cell.long;
            if clear <= p.cell.from() {
                break;
            }
            if self.labels[m].until < if clear <= come { p.cell.passes(&p.t, clear) } else { at } {
                return;
            }
            if b.turned {
                break;
            }
        }
        let run = platform ^ 1;
        let len = self.g.net.pieces[run / 2].curve.length;
        let cell = Cell {
            run,
            block: self.g.blocks[run / 2],
            leg,
            begins: true,
            turned: true,
            stood: true,
            head: back,
            x: 0.0,
            len,
            time: self.s.time[run],
            long: self.s.longs[leg],
            halt: Halt { come, go: NEVER, wait: wait + TURN },
        };
        let t = Times { came, went: at, ..cell.times(at) };
        let (block, left) = (cell.block, self.on(leg, run));
        let own = self.behind(prev).find(|b| b.1.block == block).map(|b| b.0);
        if let Some(own) = own {
            let (since, until) = (self.labels[own].since, self.labels[own].until);
            self.put(Label { cell, t, since, until, prev }, left);
        }
    }

    /// Whether the train is out of every block behind it in time as its head goes from label `c` on
    /// to `n` at `at`.
    fn clears(&self, c: usize, n: &Cell, at: f32, waits: bool) -> bool {
        let l = self.labels[c];
        let hold = n.x - if waits { self.s.stand } else { 0.0 };
        let mut turned: Option<f32> = None;
        for (m, b) in self.behind(c) {
            let until = self.labels[m].until;
            if let Some(come) = turned {
                // (as it turns, what it stood on is its own until it sets out)
                if b.end() <= come - b.long {
                    break;
                }
                if at > until {
                    return false;
                }
                if b.turned {
                    break;
                }
                continue;
            }
            let clear = b.end() + l.cell.long;
            if clear <= l.cell.from() {
                break;
            }
            let gone = if clear <= hold { l.cell.passes(&l.t, clear) } else { at };
            if gone > until {
                return false;
            }
            if b.turned {
                if n.x >= b.head {
                    break;
                }
                turned = Some(b.halt.come);
            }
        }
        true
    }

    /// Whether it can stand for good with its head at `come` in label `c`.
    fn stays(&self, c: usize, come: f32) -> bool {
        let l = self.labels[c];
        for (m, b) in self.behind(c) {
            let clear = b.end() + l.cell.long;
            if clear <= l.cell.from() {
                break;
            }
            let until = self.labels[m].until;
            if until < if clear <= come { l.cell.passes(&l.t, clear) } else { NEVER } {
                return false;
            }
            if b.turned {
                break;
            }
        }
        true
    }

    /// The first labels: the track under the train.
    fn begin(&mut self) {
        let base = &self.s.base;
        for (k, c) in base.under.iter().enumerate() {
            let until = self.busy[c.block].iter().map(|b| b.0).find(|&e| e > 0.0).unwrap_or(NEVER);
            self.labels.push(Label { cell: *c, t: c.times(0.0), since: f32::NEG_INFINITY, until, prev: k.checked_sub(1).unwrap_or(NONE) });
        }
        let head = self.labels.len() - 1;
        let Some(platform) = base.open else {
            let mut l = self.labels[head];
            (l.cell.leg, l.cell.halt) = (0, base.halt);
            l.cell.long = l.cell.long.max(if base.halt.go < NEVER { self.s.longs[0] } else { 0.0 });
            l.t = l.cell.times(0.0);
            self.put(l, 0.0);
            return;
        };
        // straight on by the track under its head, or back
        let mut prev = self.labels[platform].prev;
        for k in platform..=head {
            let mut l = self.labels[k];
            (l.cell.leg, l.cell.begins, l.prev) = (0, k == platform, prev);
            l.cell.long = l.cell.long.max(self.s.longs[0]);
            if k < head {
                self.labels.push(l);
            } else {
                l.cell.halt = base.halt;
                l.t = l.cell.times(0.0);
                let left = self.on(0, l.cell.run);
                self.put(l, left);
            }
            prev = self.labels.len() - 1;
        }
        self.turn(head, base.under[platform].run, 0, base.halt.come, base.back, base.halt.wait);
    }

    /// On from label `c`: a halt at the stop its leg leads to, and the pieces after it.
    fn expand(&mut self, c: usize, count: usize, best: &mut [Vec<(f32, f32)>]) {
        let l = self.labels[c];
        let (leg, cell) = (l.cell.leg, l.cell);
        let t = &self.g.trains[self.s.train];
        let halts = cell.halt.go < NEVER && !cell.turned;
        if !halts && !cell.begins && self.s.tracks[leg].contains(&(cell.run / 2)) {
            let stop = self.s.stops[leg];
            let after = self.s.after[leg].iter().find(|a| a.0 == cell.run).map_or(NEVER, |a| a.1);
            if leg + 1 == count {
                let come = (cell.x + self.g.stands(t, stop, cell.run, true, [cell.long; 2]).0).min(cell.end());
                if come > cell.from() - 1.0 && self.stays(c, come) {
                    self.heap.push((Reverse(((cell.arrives(l.t.at, come) + after.min(1e6)).max(0.0) * 16.0) as u64), c, true));
                }
            } else if after < NEVER {
                let long = [cell.long, self.s.longs[leg + 1]];
                let (come, go) = self.g.stands(t, stop, cell.run, false, long);
                if cell.x + come > cell.from() - 1.0 {
                    let on = Cell {
                        leg: leg + 1,
                        begins: true,
                        long: long[0].max(long[1]),
                        halt: Halt { come: cell.x + come, go: cell.x + go, wait: self.s.pause },
                        ..cell
                    };
                    let times = on.times(l.t.at);
                    if !on.halts() || times.went <= l.until {
                        let left = self.on(leg + 1, cell.run);
                        self.put(Label { cell: on, t: times, ..l }, left);
                    }
                }
                let (come, back) = self.g.stands(t, stop, cell.run, true, long);
                if cell.x + come > cell.from() - 1.0 {
                    self.turn(c, cell.run, leg + 1, cell.x + come, back, self.s.pause);
                }
            }
        }
        for &run in &self.rail.next[cell.run] {
            let left = self.s.left[leg][run];
            if left == NEVER {
                continue;
            }
            let n = self.g.next_cell(&cell, run, leg, self.s.longs[leg], self.s.time[run]);
            let own = if n.block == cell.block { Some(c) } else { still_in(self.behind(c), n.block, n.x) };
            let mut gaps: Vec<(f32, f32, f32)> = Vec::new();
            if let Some(o) = own {
                gaps.push((self.labels[o].since, self.labels[o].until, l.t.out));
            } else {
                let mut since = f32::NEG_INFINITY;
                for &(enter, leave) in self.busy[n.block].iter().chain(&[(NEVER, NEVER)]) {
                    if enter > since {
                        let at = l.t.out.max(since + LEAD);
                        if at < enter {
                            gaps.push((since, enter, at));
                        }
                    }
                    since = since.max(leave);
                    if since >= BEYOND {
                        break;
                    }
                }
            }
            for (since, until, at) in gaps {
                let waits = at > l.t.out;
                if !self.clears(c, &n, at, waits) {
                    if waits {
                        break;
                    }
                    continue;
                }
                let known = &mut best[leg * self.rail.next.len() + run];
                if known.iter().any(|k| k.0 == since && k.1 <= at) {
                    continue;
                }
                known.retain(|k| k.0 != since);
                known.push((since, at));
                let t = n.times(at);
                let on = if n.halt.go < NEVER || n.len < 1.0 { 0.0 } else { t.out - at };
                self.put(Label { cell: n, t, since, until, prev: c }, (left - on).max(0.0));
            }
        }
    }

    /// The plan that ends with label `c`.
    fn read(&self, c: usize, count: usize) -> Found {
        let mut legs: Vec<Leg> = self.s.stops[..count].iter().map(|&stop| Leg { stop, way: Vec::new() }).collect();
        let mut came = vec![NEVER; count];
        let (mut through, mut waits) = (Vec::new(), Vec::new());
        let end = self.labels[c];
        let come = self.g.stands(&self.g.trains[self.s.train], self.s.stops[count - 1], end.cell.run, true, [end.cell.long; 2]).0;
        came[count - 1] = end.cell.arrives(end.t.at, (end.cell.x + come).min(end.cell.end()));
        let now = self.g.ticks as f32;
        let mut m = c;
        while m != NONE && self.labels[m].cell.leg != NONE {
            let l = &self.labels[m];
            let c = &l.cell;
            let entry = (c.run, round(now + l.t.at));
            legs[c.leg].way.push(entry);
            through.push((c.block, l.t.at));
            if let Some(p) = self.labels.get(l.prev).filter(|p| !c.turned && !c.begins && l.t.at > p.t.out + 0.5) {
                waits.push((c.block, l.since, l.t.at - p.t.out));
            }
            if c.leg > 0 {
                if c.begins && !c.turned {
                    legs[c.leg - 1].way.push(entry);
                }
                if l.t.came < NEVER {
                    came[c.leg - 1] = l.t.came;
                }
            }
            m = l.prev;
        }
        for l in &mut legs {
            l.way.reverse();
        }
        waits.reverse();
        let after =
            |l: usize| self.s.after[l].iter().find(|a| legs[l].way.last().is_some_and(|w| w.0 == a.0)).map_or(0.0, |a| a.1.min(1e6));
        let cost = (0..count).map(|l| came[l] + after(l)).collect();
        Found { legs, cost, through, waits }
    }
}

impl Game {
    /// Ticks train `i` takes for each run.
    fn pace<'a>(&'a self, i: usize, rail: &'a Rail) -> impl Fn(Run) -> f32 + 'a {
        let t = &self.trains[i];
        let (load, uphill, power) = (t.load, self.uphill(t.owner), self.patent_mod(t.owner, crate::events::LOCO_POWER));
        move |r| {
            rail.steps(&self.net, r, |pitch| {
                let drag = pitch.clamp(-0.02, 0.5) * load * 10.0;
                crate::train::engine_speed_with(&t.engine, t.counter, load, if drag > 0.0 { drag * uphill } else { drag }, power)
            })
        }
    }

    /// Length after each stop in turn. A car dropped and added again gets today's length.
    pub(crate) fn length_after<'a>(&'a self, t: &'a Train) -> impl FnMut(usize) -> f32 + 'a {
        let mut coaches = Vec::new();
        if self.rules.long_passenger_cars && t.engine.passenger_style(self.calendar.year) == crate::steel::STYLE
            || t.cars.iter().any(|c| crate::steel::Size::of(c).is_some() && t.car_len(c) != t.good_len(c.good))
        {
            for g in (0..self.world.goods.len()).filter(|&g| self.standard_coach(g)) {
                let lengths: Vec<_> = t.cars.iter().filter(|c| c.good == g).map(|c| t.car_len(c)).collect();
                coaches.push((g, lengths, t.car_len(&self.new_car(&t.engine, g))));
            }
        }
        move |k| {
            let Some(plan) = t.plan.get(k) else { return t.length() };
            let mut length = t.engine_len() + plan.cars.iter().map(|&g| t.good_len(g)).sum::<f32>();
            // As in service, take the first surplus car off and add new ones at the back.
            for (g, cars, new) in &mut coaches {
                let count = plan.with_good(*g);
                cars.drain(..cars.len().saturating_sub(count));
                cars.resize(count, *new);
                length += cars.iter().map(|len| len - t.good_len(*g)).sum::<f32>();
            }
            // (a rival's train gets another list as it comes in)
            if self.players[t.owner].ai { length.max(t.length()) } else { length }
        }
    }

    /// How train `t` stands at its stop `k` on run `r`, `long` as it comes and as it goes: where the
    /// head comes to a stand and where it sets out from, the other way round on the axis that
    /// begins with the platform's far end.
    fn stands(&self, t: &Train, k: usize, r: Run, turn: bool, long: [f32; 2]) -> (f32, f32) {
        let s = t.stops[k];
        let len = self.net.pieces[r / 2].curve.length;
        let stop = len * (1.0 - self.net.past_stop(s, r));
        // (it does not go past a switch or a signal it would have to come back over)
        let mut room = len - 50.0;
        if turn || k == 0 {
            let tracks = self.net.station_tracks(s);
            let mut at = piece_of(r);
            while let Some(on) = self.net.goes_on(at)
                && !tracks.contains(&on.0)
                && room < len + 4000.0
            {
                room += self.net.pieces[on.0].curve.length;
                at = on;
            }
        } else {
            room = NEVER;
        }
        if matches!(self.net.stations[s].serves, Serves::Industry(_)) {
            let loads = t.plan.get(k).is_some_and(|p| !p.cars.is_empty());
            let pulls = t.engine_len() + 100.0;
            let come = if loads && (!turn || k == 0) { stop + pulls } else { stop + t.engine.front }.min(room).max(stop);
            let go = match (loads, turn) {
                (true, true) => len - stop + long[1].max(pulls),
                (true, false) => (stop + long[1]).max(come),
                (false, true) => len - stop + t.engine.front,
                (false, false) => come,
            };
            return (come, go);
        }
        let come = (stop + long[0] * 0.5 + t.skew()).min(room).max(stop);
        (come, if turn { len - come + long[0] } else { come })
    }

    /// How train `i` stands now.
    fn base(&self, i: usize, time: &dyn Fn(Run) -> f32) -> Base {
        let t = &self.trains[i];
        let end = t.way_end(&self.net);
        let long = t.length();
        let head = t.route_index(t.dist);
        let opens = t.opens(end);
        let at = t.at_stop(&self.net);
        let first = t.route_index((t.dist - long).max(0.0)).min(head).min(if opens { at } else { head });
        let under: Vec<Cell> = (first..=head.max(if opens { at } else { 0 }))
            .map(|k| {
                let run = run_of(t.route()[k]);
                Cell {
                    run,
                    block: self.blocks[run / 2],
                    leg: NONE,
                    begins: false,
                    turned: false,
                    stood: false,
                    head: t.dist,
                    x: t.starts_at(k),
                    len: self.net.pieces[run / 2].curve.length,
                    time: time(run),
                    long,
                    halt: NO_HALT,
                }
            })
            .collect();
        if !opens && !t.turned {
            return Base { under, open: None, halt: NO_HALT, back: 0.0 };
        }
        let run = run_of(t.route()[at]);
        let x = t.starts_at(at);
        let long = [long, self.length_after(t)(t.leg)];
        let come = if t.serving.is_some() { t.dist } else { t.limit.max(t.dist) };
        let wait = if t.serving.is_some() || t.begun { t.left_to_stand() } else { t.pause() };
        let annex = matches!(self.net.stations[t.stations[1]].serves, Serves::Industry(_));
        let go = if annex && !t.departing() { (x + self.stands(t, t.leg, run, false, long).1).max(come) } else { come };
        let halt = Halt { come, go, wait };
        if !opens {
            return Base { under, open: None, halt, back: 0.0 };
        }
        let back = if annex && t.leg != 0 {
            self.stands(t, t.leg, run, true, long).1
        } else {
            x + self.net.pieces[run / 2].curve.length - come + long[0]
        };
        Base { under, open: Some(at - first), halt, back }
    }

    /// The cell after `c` on leg `leg`.
    fn next_cell(&self, c: &Cell, run: Run, leg: usize, long: f32, time: f32) -> Cell {
        // (a halt further on still counts)
        let ahead = c.halt.go < NEVER && !c.halts() && !c.turned;
        Cell {
            run,
            block: self.blocks[run / 2],
            leg,
            begins: false,
            turned: false,
            stood: c.stood,
            head: c.head,
            x: c.end(),
            len: self.net.pieces[run / 2].curve.length,
            time,
            long: if ahead { c.long } else { long },
            halt: if ahead { c.halt } else { NO_HALT },
        }
    }

    /// Whether the plans are kept: not where the player wants no blocks at all.
    pub(crate) fn plans_traffic(&self) -> bool {
        crate::ways::smart() && self.routing != 0
    }

    /// The plan of train `i` from where it is.
    fn plan_of(&self, i: usize) -> Vec<Leg> {
        let t = &self.trains[i];
        let end = t.way_end(&self.net);
        let opens = t.opens(end);
        let head = t.route_index(t.dist).min(end);
        if !t.strict {
            // by its way whatever comes
            if opens {
                return Vec::new();
            }
            let stop = t.next.filter(|_| t.turned).unwrap_or(t.leg);
            return vec![Leg { stop, way: t.route()[head..=end].iter().map(|&w| (run_of(w), self.ticks as f32)).collect() }];
        }
        let mut legs = Vec::new();
        for (k, l) in t.table.legs.iter().enumerate() {
            if k == 0 && !opens {
                let stop = t.next.filter(|_| t.turned).unwrap_or(t.leg);
                legs.push(Leg { stop, way: l[(l.len() + head).saturating_sub(end + 1)..].to_vec() });
            } else if let Some(p) = t.loop_plan.get(if opens || t.turned { k } else { k - 1 }) {
                legs.push(Leg { stop: p.0, way: l.clone() });
            }
        }
        legs
    }

    /// Lengths of train `i` on the legs to `stops`.
    fn longs(&self, i: usize, stops: &[usize]) -> Vec<f32> {
        let t = &self.trains[i];
        let at_stop = t.serving.is_some() || t.turned || t.opens(t.way_end(&self.net));
        let mut after = self.length_after(t);
        let first = if !at_stop || t.departing() { t.length() } else { after(t.leg).max(t.engine_len()) };
        std::iter::once(first).chain(stops.iter().copied().map(after)).collect()
    }

    /// The way of train `i` by the plan `legs`.
    fn trip(&self, i: usize, rail: &Rail, legs: &[Leg]) -> Trip {
        let t = &self.trains[i];
        let time = self.pace(i, rail);
        let base = self.base(i, &time);
        let longs = self.longs(i, &legs.iter().map(|l| l.stop).collect::<Vec<_>>());
        let mut cells = base.under;
        let under = cells.len();
        let mut keys = vec![f32::NEG_INFINITY; under];
        let last = under - 1;
        let turned = |run: Run, leg: usize, come: f32, back: f32, wait: f32| Cell {
            run,
            block: self.blocks[run / 2],
            leg,
            begins: true,
            turned: true,
            stood: true,
            head: back,
            x: 0.0,
            len: self.net.pieces[run / 2].curve.length,
            time: time(run),
            long: longs[leg],
            halt: Halt { come, go: NEVER, wait: wait + TURN },
        };
        let mut known = legs;
        // how much of the first leg is there already
        let mut from = 1;
        match (base.open, legs.first()) {
            (Some(p), Some(l)) if l.way.len() > last - p && (p..=last).all(|k| cells[k].run == l.way[k - p].0) => {
                cells[p].begins = true;
                cells[p..].iter_mut().for_each(|c| (c.leg, c.long) = (0, c.long.max(longs[0])));
                cells[last].halt = base.halt;
                from = last - p + 1;
            }
            (Some(p), Some(l)) if l.way[0].0 == cells[p].run ^ 1 => {
                cells.push(turned(l.way[0].0, 0, base.halt.come, base.back, base.halt.wait));
                keys.push(l.way[0].1);
            }
            (None, Some(l)) if l.way.first().is_some_and(|w| w.0 == cells[last].run) => {
                (cells[last].leg, cells[last].halt) = (0, base.halt);
                if base.halt.go < NEVER {
                    cells[last].long = cells[last].long.max(longs[0]);
                }
            }
            _ => known = &[],
        }
        let (mut ends, mut legs) = (None, 0);
        for (l, leg) in known.iter().enumerate() {
            if l > 0 {
                let (m, stop) = (cells.len() - 1, known[l - 1].stop);
                let c = cells[m];
                let long = [c.long, longs[l]];
                if leg.way[0].0 == c.run {
                    let (come, go) = self.stands(t, stop, c.run, false, long);
                    let halt = Halt { come: c.x + come, go: c.x + go, wait: t.pause() };
                    cells[m] = Cell { leg: l, begins: true, long: long[0].max(long[1]), halt, ..c };
                } else if leg.way[0].0 == c.run ^ 1 {
                    let (come, back) = self.stands(t, stop, c.run, true, long);
                    cells.push(turned(c.run ^ 1, l, c.x + come, back, t.pause()));
                    keys.push(leg.way[0].1);
                } else {
                    break;
                }
                from = 1;
            }
            for &(r, key) in &leg.way[from.min(leg.way.len())..] {
                let c = self.next_cell(&cells[cells.len() - 1], r, l, longs[l], time(r));
                cells.push(c);
                keys.push(key);
            }
            (ends, legs) = (Some(leg.stop), l + 1);
        }
        // where it ends up
        let m = cells.len() - 1;
        let c = cells[m];
        let come = match ends {
            Some(stop) => c.x + self.stands(t, stop, c.run, true, [c.long; 2]).0,
            None if base.halt.come < NEVER => base.halt.come,
            None => t.dist,
        };
        let come = come.min(c.end()).max(c.from());
        cells[m].halt = Halt { come, go: come, wait: NEVER };
        cells[m].leg = c.leg.min(known.len());
        let stand = (1.5 * t.loco_len() - t.engine.front).max(0.0);
        Trip {
            train: i,
            stand,
            free: !t.strict,
            gone: false,
            running: base.open.is_none() && !t.turned,
            pause: t.pause(),
            legs,
            cells,
            keys,
            visit: Vec::new(),
            under,
            times: Vec::new(),
            open: Vec::new(),
        }
    }

    /// Before the trains move: every plan fitted to the track the train has ahead, and a new one for
    /// those that have none, not enough of one, or are held up.
    pub(crate) fn dispatch(&mut self) {
        self.settle_plans();
        let mut asks: Vec<(u32, usize)> = Vec::new();
        for (i, t) in self.trains.iter_mut().enumerate() {
            let at_stop = t.serving.is_some() || t.turned;
            if at_stop && !t.table.shut {
                t.table.stood += 1;
            }
            if t.reroute_in > 0 {
                t.reroute_in -= 1;
            } else if t.turned && t.table.legs.is_empty() || !at_stop && !(t.leg == 0 && t.arrivals == 0) {
                let held = t.block_limit < t.limit && t.block_limit - t.dist < 400.0;
                if !t.strict || t.table.legs.len() < LEGS || held || t.table.late {
                    asks.push((t.table.legs.len() as u32, i));
                }
            }
        }
        asks.sort_unstable();
        let lists = self.block_lists();
        for (_, i) in asks.into_iter().take(3) {
            if self.trains[i].strict {
                self.plan_way(i);
            } else if lists.iter().all(|l| l.len() < 2 || !l.contains(&i)) {
                // through with what was in its way: by the plans again, if there is one for it
                self.trains[i].strict = true;
                self.trains[i].table.legs.clear();
                self.plan_way(i);
                self.trains[i].strict = !self.trains[i].table.legs.is_empty();
            }
        }
        self.post();
    }

    /// One that gave up goes on, through what is in its way.
    pub(crate) fn runs_through(&mut self, i: usize) {
        let spans = self.trains[i].spans(&self.net);
        let over = |t: &Train| t.spans(&self.net).iter().any(|&(q, c, d)| spans.iter().any(|&(p, a, b)| q == p && a < d && c < b));
        let passed = self.trains.iter().enumerate().any(|(j, t)| j != i && t.owner == self.trains[i].owner && over(t));
        let t = &mut self.trains[i];
        (t.block_limit, t.passed) = (f32::INFINITY, passed);
    }

    /// Every plan fitted to the track its train has ahead now.
    fn settle_plans(&mut self) {
        for i in 0..self.trains.len() {
            let end = self.trains[i].way_end(&self.net);
            self.trains[i].settle_plan(end);
        }
    }

    /// Put up on the board who is to come through which block.
    fn post(&mut self) {
        let mut board = std::mem::take(&mut self.traffic.board);
        board.iter_mut().for_each(Vec::clear);
        board.resize_with(self.blocks.iter().max().map_or(0, |m| m + 1), Vec::new);
        for (i, t) in self.trains.iter().enumerate().filter(|x| x.1.strict) {
            let end = t.way_end(&self.net);
            let head = t.route_index(t.dist);
            let mut on = self.blocks[t.route()[head].0];
            for (l, leg) in t.table.legs.iter().enumerate() {
                let past = if l == 0 && !t.opens(end) { (leg.len() + head.min(end)).saturating_sub(end) } else { 0 };
                for &(r, key) in &leg[past..] {
                    let b = self.blocks[r / 2];
                    if b != on {
                        board[b].push((key, i));
                    }
                    on = b;
                }
            }
        }
        self.traffic.board = board;
    }

    /// Whether train `i` may go into block `b`, where it is due at `key`: nobody is there and nobody
    /// comes before it.
    fn open(&self, i: usize, b: usize, key: f32, lists: &[Vec<usize>]) -> bool {
        lists[b].iter().all(|&j| j == i) && !self.traffic.board[b].iter().any(|&(k, j)| j != i && (k, j) < (key, i))
    }

    /// The first piece of its route a train has to halt before: its block is not open to it.
    fn closed(&self, i: usize, lists: &[Vec<usize>]) -> Option<usize> {
        let t = &self.trains[i];
        let end = t.way_end(&self.net);
        let at = t.route_index((t.dist - t.engine.front).max(0.0));
        let last = t.route_index(t.limit).max(end).min(t.route().len() - 1);
        let mut on = self.blocks[t.route()[at].0];
        for k in at + 1..=last {
            let b = self.blocks[t.route()[k].0];
            // (past the platform there may be no plan yet)
            let key = t.due_at(k, end).or((k > end).then_some(2.0 * LATE));
            if b != on && !lists[b].contains(&i) && !key.is_some_and(|key| self.open(i, b, key, lists)) {
                return Some(k);
            }
            on = b;
        }
        None
    }

    /// How far train `i` may go: up to the first block that is not its turn yet.
    pub(crate) fn right_of_way(&mut self, i: usize, lists: &[Vec<usize>]) {
        let closed = self.closed(i, lists);
        let t = &mut self.trains[i];
        t.block_limit = closed.map_or(f32::INFINITY, |k| (t.starts_at(k) - 1.5 * t.loco_len() + t.engine.front).max(t.dist));
        t.passed = false;
    }

    /// What train `i` waits for, in short.
    pub fn waits_for(&self, i: usize) -> String {
        let t = &self.trains[i];
        if t.table.shut && t.table.legs.is_empty() {
            return "at a stop without a plan".to_string();
        }
        let lists = self.block_lists();
        let end = t.way_end(&self.net);
        let shut = if t.table.shut { self.shut_out(i) } else { None };
        let at = if t.table.shut { "at a stop, " } else { "" };
        let (b, key, k) = match (shut, self.closed(i, &lists)) {
            (Some((b, key)), _) => (b, Some(key), 0),
            (None, Some(k)) => (self.blocks[t.route()[k].0], t.due_at(k, end), k),
            _ => return format!("{at}?"),
        };
        let there: Vec<usize> = lists[b].iter().copied().filter(|&j| j != i).collect();
        let mut first: Vec<(f32, usize)> =
            self.traffic.board[b].iter().copied().filter(|&(q, j)| j != i && key.is_none_or(|key| (q, j) < (key, i))).collect();
        first.sort_by(|a, b| a.0.total_cmp(&b.0));
        let first: Vec<usize> = first.into_iter().map(|f| f.1).collect();
        format!("{at}block {b} ({k} of {end}) hope {}: there {there:?} before {first:?}", t.table.hope)
    }

    /// Why train `i` stands where it does.
    pub fn explain(&self, i: usize, deep: usize) -> String {
        let t = &self.trains[i];
        let now = self.ticks as f32;
        let end = t.way_end(&self.net);
        let mut text = format!(
            "train {i} -> {} (stop {} of {:?}) {:?} serving {:?} turned {} begun {} strict {} stuck {} at {:.0} block {:.0} limit {:.0} long {:.0} legs {:?} shut {} hope {} stood {} of {} again {}",
            t.stations[1],
            t.leg,
            t.stops,
            t.state,
            t.serving,
            t.turned,
            t.begun,
            t.strict,
            t.stuck,
            t.dist,
            t.block_limit,
            t.limit,
            t.length(),
            t.table.legs.iter().map(Vec::len).collect::<Vec<_>>(),
            t.table.shut,
            t.table.hope,
            t.table.stood,
            t.table.pause,
            t.reroute_in
        );
        let lists = self.block_lists();
        let shut = if t.table.shut { self.shut_out(i).map(|(b, key)| (b, Some(key), 0)) } else { None };
        if let Some((b, key, k)) = shut.or_else(|| self.closed(i, &lists).map(|k| (self.blocks[t.route()[k].0], t.due_at(k, end), k))) {
            let there: Vec<usize> = lists[b].iter().copied().filter(|&j| j != i).collect();
            let first: Vec<(f32, usize)> = self.traffic.board[b]
                .iter()
                .copied()
                .filter(|&(q, j)| j != i && key.is_none_or(|key| (q, j) < (key, i)))
                .map(|(q, j)| (q - now, j))
                .collect();
            text += &format!("\n      piece {k} of {end} (block {b}) due {:?}: there {there:?} before it {first:?}", key.map(|k| k - now));
            if deep > 0 {
                let mut all: Vec<usize> = there.into_iter().chain(first.into_iter().map(|f| f.1)).collect();
                all.sort_unstable();
                all.dedup();
                for j in all {
                    text += &format!("\n    + {}", self.explain(j, deep - 1));
                }
            }
        }
        text
    }

    /// Before train `i` leaves its stop: a new plan. False when it had better stay for now.
    pub(crate) fn plan_departure(&mut self, i: usize) -> bool {
        self.settle_plans();
        if self.trains[i].reroute_in == 0 || !self.trains[i].table.shut {
            self.plan_way(i);
        }
        if self.trains[i].table.legs.is_empty() && self.lost(i) {
            // no way at all: it goes as the original's do, whatever comes of it
            (self.trains[i].strict, self.trains[i].table.shut) = (false, false);
            return true;
        }
        let ok = !self.trains[i].table.legs.is_empty() && self.way_out(i);
        self.trains[i].table.shut = !ok;
        self.post();
        ok
    }

    /// No track leads train `i` from its stop to the next one, not even were it alone.
    fn lost(&self, i: usize) -> bool {
        let rail = self.net.rail();
        let Some(s) = self.seek(i, &rail, 1) else { return true };
        let back = s.base.open.map(|p| s.base.under[p].run ^ 1);
        let goes = |r: Run| rail.next[r].iter().any(|&q| s.left[0][q] < NEVER);
        !s.base.under.last().map(|c| c.run).into_iter().chain(back).any(goes)
    }

    /// Whether the first block train `i` comes to as it leaves its stop is open to it, and those it
    /// stands in once it has turned round.
    fn way_out(&self, i: usize) -> bool {
        self.shut_out(i).is_none()
    }

    /// The block of those that is not open to it, and when it is due there.
    fn shut_out(&self, i: usize) -> Option<(usize, f32)> {
        let t = &self.trains[i];
        let leg = t.table.legs.first().filter(|_| !t.turned)?;
        let rail = self.net.rail();
        let lists = self.block_lists();
        let base = self.base(i, &self.pace(i, &rail));
        let p = base.open?;
        let (mut x, head) = if leg[0].0 == base.under[p].run { (base.under[p].x, t.dist) } else { (0.0, base.back) };
        for &(r, key) in leg {
            let b = self.blocks[r / 2];
            if !lists[b].contains(&i) {
                // (beyond the train only the next one counts)
                if !self.open(i, b, key, &lists) {
                    return Some((b, key));
                }
                if x >= head {
                    return None;
                }
            }
            x += self.net.pieces[r / 2].curve.length;
        }
        None
    }

    /// Whether train `i` may turn round at its stop now, before it is loaded. Until then it is held.
    pub(crate) fn may_turn(&mut self, i: usize) -> bool {
        self.trains[i].table.shut = false;
        if !self.plans_traffic() || !self.trains[i].strict || self.trains[i].turned {
            return true;
        }
        self.settle_plans();
        if self.trains[i].reroute_in == 0 || self.trains[i].table.legs.is_empty() {
            self.plan_way(i);
        }
        self.post();
        let t = &self.trains[i];
        let Some(leg) = t.table.legs.first() else { return true };
        let ok = leg[0].0 == run_of(t.route()[t.at_stop(&self.net)]) || self.way_out(i);
        self.trains[i].table.shut = !ok;
        ok
    }

    /// Note how long it stood as train `i` leaves its stop.
    pub(crate) fn note_departure(&mut self, i: usize) {
        let p = &mut self.trains[i].table;
        p.pause = if p.pause == 0 { p.stood } else { (3 * p.pause + p.stood) / 4 }.max(1);
        (p.stood, p.shut) = (0, false);
    }

    /// What train `i` is looking for: its next `count` stops and the one after.
    fn seek(&self, i: usize, rail: &Rail, count: usize) -> Option<Seek> {
        let t = &self.trains[i];
        let end = t.way_end(&self.net);
        let mut k = if t.turned {
            t.next.or_else(|| t.follows(t.leg, t.stations[1]))
        } else if t.opens(end) {
            t.follows(t.leg, t.stations[1])
        } else {
            Some(t.leg)
        };
        let mut stops = Vec::new();
        while let Some(n) = k
            && stops.len() <= count
        {
            stops.push(n);
            k = t.follows(n, t.stops[n]);
        }
        if stops.is_empty() {
            return None;
        }
        let pace = self.pace(i, rail);
        let time: Vec<f32> = (0..rail.next.len()).map(|r| if self.net.pieces[r / 2].owner == t.owner { pace(r) } else { 0.0 }).collect();
        let longs = self.longs(i, &stops);
        let tracks: Vec<Vec<PieceId>> = stops.iter().map(|&k| self.net.station_tracks(t.stops[k])).collect();
        let (mut left, mut after): (Vec<Vec<f32>>, Vec<Vec<(Run, f32)>>) = (Vec::new(), Vec::new());
        for (l, &stop) in stops.iter().enumerate().rev() {
            let halt = |r: Run| {
                let len = self.net.pieces[r / 2].curve.length;
                ((len * (1.0 - self.net.past_stop(t.stops[stop], r)) + longs[l] * 0.5) / len.max(1.0)).min(1.0)
            };
            let mut ends: Vec<(Run, f32)> = Vec::new();
            for &p in &tracks[l] {
                for r in [2 * p, 2 * p + 1] {
                    // what comes after it stops here
                    let on = left.last().map_or(0.0, |w: &Vec<f32>| {
                        let by = |r2: Run| {
                            rail.next[r2].iter().map(|&q| w[q]).fold(NEVER, f32::min)
                                + time[r2] * (1.0 - halt(r2))
                                + if r2 == r { 0.0 } else { TURN }
                        };
                        t.pause() + START + by(r).min(by(r ^ 1))
                    });
                    ends.push((r, on));
                }
            }
            if ends.iter().all(|e| e.1 == NEVER) {
                ends.iter_mut().for_each(|e| e.1 = 0.0);
            }
            let mut w = vec![NEVER; rail.next.len()];
            let mut heap = BinaryHeap::new();
            let key = |t: f32| Reverse((t * 16.0) as u64);
            for &(r, on) in ends.iter().filter(|e| e.1 < NEVER) {
                w[r] = time[r] * halt(r) + brake(time[r] / self.net.pieces[r / 2].curve.length.max(1.0)) + on;
                heap.push((key(w[r]), r));
            }
            while let Some((k, r)) = heap.pop() {
                if k != key(w[r]) {
                    continue;
                }
                for p in rail.before(r) {
                    let t = time[p] + w[r];
                    if t < w[p] {
                        w[p] = t;
                        heap.push((key(t), p));
                    }
                }
            }
            left.push(w);
            after.push(ends);
        }
        left.reverse();
        after.reverse();
        let base = self.base(i, &|r| time[r]);
        Some(Seek {
            train: i,
            base,
            stops,
            tracks,
            longs,
            pause: t.pause(),
            stand: (1.5 * t.loco_len() - t.engine.front).max(0.0),
            time,
            left,
            after,
        })
    }

    /// The quickest way in time through the next `count` stops, in the gaps the others leave
    /// (`pic`). At the last one it has to be able to stand as long as it likes.
    fn find(&self, pic: &Picture, s: &Seek, rail: &Rail, count: usize, others: Others) -> Option<Found> {
        self.find_by(s, rail, count, pic.busy(s.train, others, &[]))
    }

    /// The same in the gaps between the times each block is `busy`.
    fn find_by(&self, s: &Seek, rail: &Rail, count: usize, busy: Vec<Vec<(f32, f32)>>) -> Option<Found> {
        let count = count.min(s.stops.len());
        let mut search = Search { g: self, rail, s, busy, labels: Vec::new(), heap: BinaryHeap::new() };
        search.begin();
        let mut best: Vec<Vec<(f32, f32)>> = vec![Vec::new(); count * rail.next.len()];
        for _ in 0..20_000 {
            let (_, c, done) = search.heap.pop()?;
            if done {
                return Some(search.read(c, count));
            }
            search.expand(c, count, &mut best);
        }
        None
    }

    /// How it all goes when train `i` takes the way `found`, some of the others left out of account:
    /// it goes before those that come to a block after it, and as long as they have the same way it
    /// stays before them.
    fn tried(&self, pic: &Picture, i: usize, rail: &Rail, found: &Found) -> Picture {
        let mut trip = self.trip(i, rail, &found.legs);
        let (mut on, mut after): (usize, Vec<usize>) = (NONE, Vec::new());
        for k in trip.under..trip.cells.len() {
            let b = trip.cells[k].block;
            if std::mem::replace(&mut on, b) == b {
                continue;
            }
            let still = |u: usize| after.iter().any(|&w| pic.visits[w].train == pic.visits[u].train && w.abs_diff(u) <= 1);
            let others = || pic.order[b].iter().copied().filter(|&u| pic.visits[u].train != i && pic.visits[u].key > f32::NEG_INFINITY);
            let key = others().filter(|&u| still(u)).map(|u| pic.visits[u].key - 0.0625).fold(trip.keys[k], f32::min);
            trip.keys[k] = key;
            after = others().filter(|&u| pic.visits[u].key > key).collect();
        }
        let mut p = pic.clone();
        p.put(trip);
        p.reckon(None);
        p
    }

    /// Plans for train `i` and those that have to go on from a stop where theirs end to make room.
    fn make_room(&self, pic: &mut Picture, s: &Seek, rail: &Rail, count: usize) -> Option<Vec<(usize, Found)>> {
        let i = s.train;
        let mut plans: Vec<(usize, Found)> = Vec::new();
        for _ in 0..5 {
            if let Some(f) = self.find(pic, s, rail, count, Others::Planned) {
                plans.push((i, f));
                return Some(plans);
            }
            let loose = self.find(pic, s, rail, count, Others::GoOn)?;
            let x = pic.in_the_way(&loose, i)?;
            let legs = pic.trip(x)?.cells.iter().filter(|c| c.leg != NONE).map(|c| c.leg + 1).max().unwrap_or(0);
            if legs >= MOST || self.trains[x].opens(self.trains[x].way_end(&self.net)) && self.trains[x].serving.is_none() {
                return None;
            }
            let more = self.seek(x, rail, legs + 1)?;
            let found = self.find(pic, &more, rail, legs + 1, Others::Planned).or_else(|| {
                pic.hide(i, true);
                pic.reckon(None);
                let f = self.find(pic, &more, rail, legs + 1, Others::Planned);
                pic.hide(i, false);
                pic.reckon(Some(i));
                f
            })?;
            pic.put(self.trip(x, rail, &found.legs));
            pic.reckon(Some(i));
            plans.retain(|p| p.0 != x);
            plans.push((x, found));
        }
        None
    }

    /// A new plan for train `i`, if there is one better than it has: it may hold up others when that
    /// is less than what it saves itself.
    fn plan_way(&mut self, i: usize) {
        self.trains[i].reroute_in = LOOK;
        self.trains[i].table.late = false;
        let rail = self.net.rail();
        let owner = self.trains[i].owner;
        let have = self.trains[i].table.legs.len();
        let Some(s) = self.seek(i, &rail, have.clamp(LEGS, MOST)) else { return };
        let count = have.clamp(LEGS, MOST).min(s.stops.len());
        let mut pic = Picture::new(self, owner, &rail);
        pic.reckon(None);
        self.write(&pic);
        pic.adopt(self.ticks as f32);
        // when it comes to the first `n` stops of a plan, all together, with what comes after them
        let sum = |p: &Picture, n: usize| {
            let t = p.trip(i)?;
            let comes = t.comes();
            let on = t
                .cells
                .iter()
                .rfind(|c| c.leg == n - 1)
                .and_then(|c| s.after.get(n - 1)?.iter().find(|a| a.0 == c.run))
                .map_or(0.0, |a| a.1.min(1e6));
            (comes.len() >= n).then(|| f64::from(comes[..n].iter().sum::<f32>() + on))
        };
        let had = have.min(count);
        let has = if had > 0 { sum(&pic, had) } else { None };
        // the best of what can be done, by what it comes to for all of them
        let now = pic.going_on();
        let others = now.total(i);
        let mut best: Option<Offer> = None;
        let mut let_by: Vec<usize> = Vec::new();
        let alone = self.find_by(&s, &rail, count, pic.busy(i, Others::Planned, &(0..self.trains.len()).collect::<Vec<_>>()));
        let least = alone.as_ref().and_then(|f| f.cost.last().copied()).unwrap_or(NEVER);
        for _ in 0..4 {
            let Some(f) = self.find_by(&s, &rail, count, pic.busy(i, Others::Planned, &let_by)) else { break };
            let next = f.waits.iter().filter(|w| w.2 > 4.0).find_map(|w| pic.before(w.0, w.1, i));
            let near = f.cost.last().is_some_and(|&c| c < least + 8.0);
            self.offer(&mut best, &pic, others, i, &rail, f, |p| sum(p, count));
            match next {
                Some(j) if !near => let_by.push(j),
                _ => break,
            }
        }
        if let Some(f) = alone
            && best.as_ref().is_none_or(|b| b.all > others + f64::from(f.cost.iter().sum::<f32>()) + 16.0)
        {
            self.offer(&mut best, &pic, others, i, &rail, f, |p| sum(p, count));
        }
        if let Some(b) = &best {
            let worse = match (has.and_then(|_| sum(&now, had)), sum(&b.onward, had.max(1))) {
                (Some(has), Some(new)) => new + b.onward.total(i) > has + others + if had == count { -8.0 } else { 40.0 },
                _ => false,
            };
            if worse {
                best = None;
                if had == count {
                    self.trains[i].table.due = pic.trip(i).and_then(|t| t.comes().last().copied()).map_or(0.0, |c| self.ticks as f32 + c);
                    return;
                }
            }
        }
        if let Some(b) = best {
            self.take_plan(i, b.found);
            self.write(&b.planned);
        } else if had < LEGS.min(count) {
            // the others wait for it where they are, for as long as it takes
            pic.reckon(Some(i));
            let mut plans = self.make_room(&mut pic, &s, &rail, count).unwrap_or_default();
            if plans.is_empty() && had == 0 {
                pic = Picture::new(self, owner, &rail);
                pic.reckon(Some(i));
                plans = self.make_room(&mut pic, &s, &rail, 1).unwrap_or_default();
            }
            if plans.is_empty() && had == 0 && self.trains[i].stuck >= LOOK {
                pic = Picture::new(self, owner, &rail);
                pic.reckon(Some(i));
                plans = self.find(&pic, &s, &rail, 1, Others::GiveWay).map(|f| (i, f)).into_iter().collect();
            }
            let Some((_, new)) = plans.pop() else { return };
            if let Some(has) = has
                && f64::from(new.cost[..had.min(new.cost.len())].iter().sum::<f32>()) > has + 40.0
            {
                return;
            }
            for (x, found) in plans {
                self.take_plan(x, found);
            }
            // (whoever could not be reckoned without it comes after it)
            self.write(&pic);
            self.take_plan(i, new);
        } else {
            return;
        }
        self.settle_plans();
        let mut pic = Picture::new(self, owner, &rail);
        pic.reckon(None);
        self.write(&pic);
        self.trains[i].table.due = pic.trip(i).and_then(|t| t.comes().last().copied()).map_or(0.0, |c| self.ticks as f32 + c);
    }

    /// Way `f` for train `i`, if it is the best so far and nobody is stuck by it who was not before.
    /// Without it the others come to `others`.
    fn offer(
        &self,
        best: &mut Option<Offer>,
        pic: &Picture,
        others: f64,
        i: usize,
        rail: &Rail,
        found: Found,
        sum: impl Fn(&Picture) -> Option<f64>,
    ) {
        let planned = self.tried(pic, i, rail, &found);
        if !planned.trip(i).is_some_and(Trip::ends) {
            return;
        }
        let onward = planned.going_on();
        let Some(mine) = sum(&onward) else { return };
        let all = mine + onward.total(i);
        if all < others + 5e4 && best.as_ref().is_none_or(|b| all < b.all - 4.0) {
            *best = Some(Offer { all, found, planned, onward });
        }
    }

    /// The reckoned times become the plans of the trains of `pic`.
    fn write(&mut self, pic: &Picture) {
        let now = self.ticks as f32;
        for trip in pic.trips.iter().filter(|t| !t.free) {
            let table = &mut self.trains[trip.train].table;
            table.hope = trip.legs > 0 && trip.ends();
            table.late |= table.hope && trip.comes().last().is_some_and(|&c| now + c > table.due + 24.0);
            if trip.legs == 0 {
                continue;
            }
            let mut back: Vec<usize> = table.legs.iter().map(Vec::len).collect();
            let mut set = |leg: usize, run: Run, at: Option<&Times>| {
                let Some(b) = back.get_mut(leg) else { return };
                let Some(k) = b.checked_sub(1) else { return };
                *b = k;
                let d = &mut table.legs[leg][k];
                debug_assert_eq!(d.0, run);
                d.1 = later(now, at, d.1);
            };
            for (k, c) in trip.cells.iter().enumerate().rev().filter(|c| c.1.leg != NONE) {
                set(c.leg, c.run, trip.times.get(k));
                if c.leg > 0 && c.begins && !c.turned {
                    set(c.leg - 1, c.run, trip.times.get(k));
                }
            }
        }
    }

    /// Train `i` goes by the plan found.
    fn take_plan(&mut self, i: usize, found: Found) {
        let end = self.trains[i].way_end(&self.net);
        let t = &mut self.trains[i];
        let ways: Vec<(usize, Way)> = found.legs.iter().map(|l| (l.stop, l.way.iter().map(|w| piece_of(w.0)).collect())).collect();
        t.table.legs = found.legs.into_iter().map(|l| l.way).collect();
        if t.opens(end) {
            t.set_plan(&self.net, Some(ways.into()));
            if t.serving.is_none() {
                t.lengthen(&self.net);
                t.measure(&self.net);
                t.limit = t.limit.max(t.dist);
            }
        } else {
            t.go_by(&self.net, ways);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ways::Smart;
    use crate::world::{World, install_dir};

    /// The line Wilmington - Dover, at Dover with a second platform.
    fn line(second: bool) -> Option<Game> {
        let install = install_dir();
        if !install.exists() {
            return None;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        if second {
            crate::game::tests::add_siding(&mut g, 1).unwrap();
        }
        Some(g)
    }

    fn overlap(g: &Game) -> bool {
        let spans: Vec<_> = g.trains.iter().map(|t| t.spans(&g.net)).collect();
        let over = |a: &[(PieceId, f32, f32)], b: &[(PieceId, f32, f32)]| {
            a.iter().any(|&(p, a, b2)| b.iter().any(|&(q, c, d)| p == q && a < d && c < b2))
        };
        (0..spans.len()).any(|i| (i + 1..spans.len()).any(|j| over(&spans[i], &spans[j])))
    }

    /// Two trains on a single line meet where there are two platforms, and neither ever has to give
    /// up and run through the other.
    #[test]
    #[ignore = "needs the original game"]
    fn trains_meet_where_there_is_room() {
        let _smart = Smart::on();
        let Some(mut g) = line(true) else { return };
        g.buy_train(0, 1, &[0, 1]).unwrap();
        g.buy_train(1, 0, &[0, 1]).unwrap();
        for _ in 0..12_000 {
            g.step();
            assert!(!overlap(&g) && g.trains.iter().all(|t| t.strict), "at {}: {}\n{}", g.ticks, g.explain(0, 1), g.explain(1, 1));
        }
        let legs: Vec<u32> = g.trains.iter().map(|t| t.arrivals).collect();
        assert!(legs.iter().all(|&n| n > 20), "{legs:?}");
    }

    /// Where there is none they wait for a while, as in the original, and both keep running.
    #[test]
    #[ignore = "needs the original game"]
    fn trains_with_no_room_to_meet_keep_running() {
        let _smart = Smart::on();
        let Some(mut g) = line(false) else { return };
        g.buy_train(0, 1, &[0, 1]).unwrap();
        g.buy_train(1, 0, &[0, 1]).unwrap();
        for _ in 0..12_000 {
            g.step();
        }
        let legs: Vec<u32> = g.trains.iter().map(|t| t.arrivals).collect();
        assert!(legs.iter().all(|&n| n > 10), "{legs:?}");
    }

    /// A picture is reckoned as far as it goes. Weighed, with everyone going on from the end of its
    /// plan, it goes at least as far, and further where one stands at the end in another's way.
    #[test]
    #[ignore = "needs the original game"]
    fn weighed_plans_go_on_past_a_train_at_the_end_of_its_own() {
        let _smart = Smart::on();
        let Some(mut g) = line(true) else { return };
        for (a, b) in [(0, 1), (1, 0), (0, 1)] {
            g.buy_train(a, b, &[0, 1]).unwrap();
        }
        let mut further = 0;
        for _ in 0..3_000 {
            g.step();
            let mut planned = Picture::new(&g, 0, &g.net.rail());
            planned.reckon(None);
            let mut onward = planned.going_on();
            for p in [&mut planned, &mut onward] {
                for t in &mut p.trips {
                    assert!(!t.advance(&mut p.visits, &p.order, None, p.onward), "train {} at {} is not reckoned on", t.train, g.ticks);
                }
            }
            for (a, b) in planned.trips.iter().zip(&onward.trips) {
                assert!(b.times.len() >= a.times.len(), "train {} at {}", a.train, g.ticks);
            }
            further += u32::from(onward.trips.iter().all(Trip::ends) && !planned.trips.iter().all(Trip::ends));
        }
        assert!(further > 0, "no train ever stood in another's way");
    }

    /// A train is held for longer than in the original only while its plan holds to the end.
    #[test]
    #[ignore = "needs the original game"]
    fn only_a_plan_that_holds_is_waited_for() {
        let _smart = Smart::on();
        let Some(mut g) = line(false) else { return };
        for (a, b) in [(0, 1), (1, 0), (0, 1)] {
            g.buy_train(a, b, &[0, 1]).unwrap();
        }
        let (mut longest, mut ran) = (0, 0);
        for _ in 0..6_000 {
            g.step();
            longest = g.trains.iter().filter(|t| !t.table.hope).map(|t| t.stuck).chain([longest]).max().unwrap();
            ran += g.trains.iter().filter(|t| !t.strict).count();
            let mut pic = Picture::new(&g, 0, &g.net.rail());
            pic.reckon(None);
            g.write(&pic);
            for t in pic.trips.iter().filter(|t| !t.free) {
                let table = &g.trains[t.train].table;
                assert_eq!(table.hope, t.ends() && t.legs > 0, "train {} at {}", t.train, g.ticks);
            }
        }
        assert!(ran > 0, "there is no room to meet");
        assert!(longest <= crate::train::STUCK_TICKS, "stood for {longest} ticks");
    }

    /// One that has to turn round before it is loaded is held as long as the way out is closed, and
    /// gives up in time like any other: here the other train breaks down on the line.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_does_not_wait_for_good_to_turn_round() {
        use crate::train::TrainState;
        let _smart = Smart::on();
        let Some(mut g) = line(true) else { return };
        g.buy_train(0, 1, &[0, 1]).unwrap();
        g.buy_train(1, 0, &[0, 1]).unwrap();
        let on_the_line = |t: &Train| t.state == TrainState::Running && (0.4..0.6).contains(&(t.dist / t.total()));
        let i = (0..6_000).find_map(|_| {
            g.step();
            (0..2).find(|&i| {
                g.trains[i].serving.is_some() && g.trains[i].arrivals > 0 && !g.trains[i].turned && on_the_line(&g.trains[1 - i])
            })
        });
        let i = i.expect("one stands at a stop as the other comes");
        let been = g.trains[i].arrivals;
        let mut held = 0;
        for _ in 0..2_000 {
            g.trains[1 - i].state = TrainState::Stopped(1_000);
            g.step();
            held = held.max(g.trains[i].stuck);
        }
        assert!(held > 100, "the way was never closed");
        assert!(g.trains[i].arrivals > been, "it still stands: {}", g.explain(i, 1));
    }

    /// The platform a train stands at is cut in two: the leg planned from there begins on the part
    /// that is left, as its way does, and it leaves in good time.
    #[test]
    #[ignore = "needs the original game"]
    fn a_plan_holds_as_the_platform_is_cut_under_a_train() {
        let _smart = Smart::on();
        let mut cut = 0;
        for share in [0.05, 0.1, 0.2, 0.8, 0.9, 0.95] {
            let Some(mut g) = line(true) else { return };
            g.buy_train(0, 1, &[0, 1]).unwrap();
            let there = (0..6_000).any(|_| {
                g.step();
                let t = &g.trains[0];
                t.serving.is_some() && t.arrivals > 0 && t.opens(t.way_end(&g.net)) && !t.table.legs.is_empty()
            });
            assert!(there, "it never stands at a stop with a plan");
            let p = g.trains[0].platform(&g.net);
            if g.split_track(p, g.net.pieces[p].curve.length * share).is_err() {
                continue;
            }
            cut += 1;
            g.settle_plans();
            let t = &g.trains[0];
            let way: Vec<Run> = t.loop_plan[0].1.iter().map(|&w| run_of(w)).collect();
            assert_eq!(t.table.legs[0].iter().map(|d| d.0).collect::<Vec<_>>(), way, "cut at {share}");
            let left = (0..400).find(|_| {
                g.step();
                g.trains[0].serving.is_none()
            });
            assert!(left.is_some_and(|k| k < 200), "cut at {share}: it leaves after {left:?} ticks");
        }
        assert!(cut > 1, "the platform cannot be cut");
    }

    /// The plans are saved with the trains: a loaded game goes on as the one that was saved.
    #[test]
    #[ignore = "needs the original game"]
    fn a_loaded_game_keeps_the_plans() {
        let _smart = Smart::on();
        let Some(mut g) = line(true) else { return };
        g.buy_train(0, 1, &[0, 1]).unwrap();
        g.buy_train(1, 0, &[0, 1]).unwrap();
        for _ in 0..1_000 {
            g.step();
        }
        let path = std::env::temp_dir().join(format!("smr-plans-{}.json", std::process::id()));
        g.save_game(&path).unwrap();
        let mut h = Game::load_game(World::load_us_east(&install_dir()).unwrap(), &path).unwrap();
        std::fs::remove_file(&path).ok();
        for _ in 0..1_500 {
            g.step();
            h.step();
            let at = |g: &Game| g.trains.iter().map(|t| (t.arrivals, t.dist.to_bits(), t.table.clone())).collect::<Vec<_>>();
            assert_eq!(at(&g), at(&h), "at {}", g.ticks);
        }
    }
}
