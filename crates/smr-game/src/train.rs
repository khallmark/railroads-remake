//! Train motion along a station-to-station route.
//!
//! One `step` is one original SIM call with the fixed delta 0.25.

use crate::economy::Car;
use crate::network::{Network, PieceId, turn};
use crate::world::Engine;
use std::f32::consts::PI;

/// Fixed SIM delta per step (original constant).
pub const DELTA: f32 = 0.25;
/// SIM steps per real second at normal game speed (the world tick is 250 ms).
pub const STEPS_PER_SECOND: f32 = 4.0;
/// `iLoadUnloadTurnTime` of a Depot (RRT_Depots.xml): SIM steps per stop action.
pub const TURN_TIME: u32 = 4;
/// Steps for which a train just bought does nothing.
const NEW_TRAIN_WAIT: u32 = 4;

/// Length of an engine or wagon whose model's hookups are unknown (ours).
pub const ENGINE_LEN: f32 = 80.0;
pub const CAR_LEN: f32 = 80.0;
/// World ticks standing at a block limit before the lenient mode.
pub const STUCK_TICKS: u32 = 151;
/// Track of the next leg joined on past a platform.
const JOINED: f32 = 2000.0;

/// `way` to stop `s` goes on over the pieces after it where no switch or signal is between.
fn lead_past(net: &Network, way: &mut Vec<(PieceId, bool)>, s: usize) {
    let tracks = net.station_tracks(s);
    while let Some(on) = way.last().and_then(|&r| net.goes_on(r))
        && !tracks.contains(&on.0)
        && way.iter().all(|r| r.0 != on.0)
    {
        way.push(on);
    }
}

/// JSON has no infinity: no limit is written as null.
mod limit_format {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(x: &f32, s: S) -> Result<S::Ok, S::Error> {
        x.is_finite().then_some(*x).serialize(s)
    }

    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<f32, D::Error> {
        Ok(Option::deserialize(d)?.unwrap_or(f32::INFINITY))
    }
}

fn unlimited() -> f32 {
    f32::INFINITY
}

/// Most stops on a train route.
pub const MAX_STOPS: usize = 10;

/// Steps a train stands at a stop with `actions` load/unload actions: one turn per action, plus the turn that finds nothing left to do.
pub fn dwell(actions: u32) -> u32 {
    dwell_at(actions, TURN_TIME)
}

/// Dwell with the stop station's `iLoadUnloadTurnTime`.
pub fn dwell_at(actions: u32, turn_time: u32) -> u32 {
    turn_time * (actions + 1)
}

/// Curve speed limit from per-step heading change (original thresholds).
pub fn curve_limit(change_rad: f32) -> f32 {
    let deg = change_rad * 57.295_78;
    const STEPS: [(f32, f32); 8] =
        [(6.5, 10.0), (5.5, 20.0), (4.75, 30.0), (4.0, 40.0), (3.25, 50.0), (2.5, 60.0), (2.0, 70.0), (1.5, 80.0)];
    STEPS.iter().find(|(t, _)| deg > *t).map_or(200.0, |(_, v)| *v)
}

fn no_mods() -> [f32; 3] {
    [1.0; 3]
}

/// Engine top speed with a given load resistance (load + grade drag).
pub fn engine_speed(e: &Engine, counter: u32, load: f32) -> f32 {
    engine_speed_with(e, counter, load, 0.0, 1.0)
}

/// The LocoPower patent scales 20P in the numerator only.
pub fn engine_speed_with(e: &Engine, counter: u32, load: f32, drag: f32, power: f32) -> f32 {
    let q = (e.aged(counter) / 500) as f32;
    let p = 20.0 * e.power;
    let rate = ((p * power) * 300.0) / (q + 300.0) * e.speed0 * 20.0;
    let res = (p + load) + drag;
    (rate / res).min(10.0 * e.max_speed)
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TrainState {
    Running,
    /// Standing at a station; steps left before departure.
    Stopped(u32),
}

/// A number no other train has as long as the game runs.
fn new_id() -> usize {
    static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(remote = "Self")]
pub struct Train {
    /// Tells it from the others for those who see and hear it.
    #[serde(skip, default = "new_id")]
    pub id: usize,
    pub engine: Engine,
    /// Current leg: departing from `stations[0]` towards `stations[1]`.
    pub stations: [usize; 2],
    /// Stops in order (2..=10); the train loops through them.
    pub stops: Vec<usize>,
    /// Index in `stops` of `stations[1]`.
    pub leg: usize,
    route: Vec<(PieceId, bool)>,
    /// Cumulative route length at the end of each route piece.
    bounds: Vec<f32>,
    pub dist: f32,
    pub limit: f32,
    pub speed: f32,
    pub target: f32,
    pub counter: u32,
    pub load: f32,
    pub state: TrainState,
    pub arrivals: u32,
    /// World ticks until the next maintenance charge (every 40).
    pub maintenance_in: u32,
    /// Route distance the blocks ahead allow (∞ when free).
    #[serde(default = "unlimited", with = "limit_format")]
    pub block_limit: f32,
    /// Strict block mode 1 (wait until the route to the next stop is free) or lenient 0.
    pub strict: bool,
    /// World ticks standing at the block limit.
    pub stuck: u32,
    /// Age in months at the owner's last review (rivals only); ours (`worth.rs`) keep the
    /// age here at which it got the round it has.
    #[serde(default)]
    pub reviewed: u32,
    /// The legs after this one to the end of the loop, each to a stop index by a route from the
    /// platform before: planned when a loop starts, so track
    /// built meanwhile is used from the next loop on.
    #[serde(default)]
    pub loop_plan: std::collections::VecDeque<(usize, Vec<(PieceId, bool)>)>,
    /// The rest of its loop was planned anew while it stood at a stop, already turned round to go on. That
    /// stop is counted twice then, and its plan is one longer.
    #[serde(default)]
    pub replanned: bool,
    /// The track each of those ways leads on over past its platform, as it lay when they were
    /// planned.
    #[serde(default)]
    pub loop_past: std::collections::VecDeque<Vec<(PieceId, bool)>>,
    /// The track of the legs of this loop it has already run.
    #[serde(default)]
    pub ran: Vec<PieceId>,
    /// On its owner's review list (rivals only).
    #[serde(default)]
    pub review: bool,
    /// Over 3 years old it once had more loads waiting than it can have cars (of
    /// 1.1, rivals only): from Mogul on such a train may get a newer engine.
    #[serde(default)]
    pub full: bool,
    /// Won with a rival's railroad, it goes on choosing its cars at every stop until it gets orders.
    #[serde(default)]
    pub chooses: bool,
    /// Panel priority 0..=4 (2 = Normal).
    pub priority: u8,
    /// Cars behind the engine, one good each.
    pub cars: Vec<Car>,
    /// Player who runs it.
    #[serde(default)]
    pub owner: usize,
    /// Its place in the owner's list of trains.
    #[serde(default)]
    pub slot: usize,
    /// Per stop (same order as `stops`): the consist to leave with and "wait for full
    /// load" (route stop record 0x18 B). Empty = keep the consist.
    #[serde(default)]
    pub plan: Vec<StopPlan>,
    /// More stops, with all their lists, given while it was on its way back to the first one: the
    /// next loop begins on them.
    #[serde(default)]
    pub waiting: Option<(Vec<usize>, Vec<StopPlan>)>,
    /// Steps until the next reroute attempt (priority·10 after each).
    #[serde(default)]
    pub reroute_in: u32,
    /// The owner's patent modifiers: turn sharpness, uphill drag, power (set by `Game`).
    #[serde(skip, default = "no_mods")]
    pub mods: [f32; 3],
    /// Speed sum and steps on the current leg (reset on departure)
    /// and the best leg average so far, in mph.
    #[serde(default)]
    pub leg_sum: f32,
    #[serde(default)]
    pub leg_steps: u32,
    #[serde(default)]
    pub best: f32,
    /// Its route was changed on the way: the next arrival counts for no speed record (bit 11).
    #[serde(default)]
    pub diverted: bool,
    /// Income from its deliveries so far (ours, for the train list).
    #[serde(default)]
    pub earned: i64,
    /// Customize Train: colour, skin and logo; None = the engine's defaults.
    #[serde(default)]
    pub look: Option<Look>,
    /// Its own name, given with a world speed record: +10 % for passengers.
    #[serde(default)]
    pub title: Option<String>,
    /// At the stop it reached, being served one action at a time: the station's turn time.
    #[serde(default)]
    pub serving: Option<u32>,
    /// Served there: it turns to the next leg as its next step begins.
    #[serde(default)]
    pub leaves: bool,
    /// Already on the way of the next leg during this stop, turned round for it or
    /// not, and the stop its new route leads to (index in `stops`).
    #[serde(default)]
    pub turned: bool,
    #[serde(default)]
    pub next: Option<usize>,
    /// Just come in: a rival's train gets its list of cars.
    #[serde(default)]
    pub arrived: bool,
    /// At the first stop the next loop has begun: from now on cars are only added and loaded.
    #[serde(default)]
    pub begun: bool,
    /// Unloading is over at this stop: from now on cars are only added and loaded, also when the
    /// stop's list gets shorter.
    #[serde(default)]
    pub emptied: bool,
    /// Turned round for that loop at a city: it stands where the turn put it, not where its length
    /// would, until it leaves.
    #[serde(default)]
    pub stays: bool,
    /// Whether it turns round at the stop ahead. Asked as it leaves the one before
    /// (1.1); a new route given on the way does not ask again. `None` in
    /// older saves: the way tells.
    #[serde(default)]
    pub turns: Option<bool>,
    /// Length of the cars ahead of the first one to load at the annex it is heading for.
    #[serde(default)]
    pub lead: f32,
    /// Its length when first asked where it halts at the stop ahead: another engine on the way does not
    /// change it (forgotten as it leaves). 0 when not asked yet.
    #[serde(default)]
    pub long: f32,
    /// How far it has still to go to its place at the stop where it stands before anything is done
    /// there: a new train, put at the stop point, and one whose place a new route has moved.
    #[serde(default)]
    pub first_move: f32,
    /// Just put on its route, with its first step to come: it does not age yet.
    #[serde(default)]
    pub new: bool,
    /// Bought, and on the list of no block yet: other trains do not see it until it moves, takes on a
    /// car, or its railroad's lists are made anew after its first step ([`crate::game::Game::list_anew`]).
    #[serde(default)]
    pub unlisted: bool,
    /// Cars waiting in the station's queue for their cargo.
    #[serde(default)]
    pub queued: Vec<Queued>,
    /// Older saves (0.1.4): car waiting in the station's queue, with its place in line.
    #[serde(default, skip_serializing)]
    request: Option<(usize, u64)>,
    /// A car is being loaded: world ticks left. No other train loads here meanwhile.
    #[serde(default)]
    pub loading: Option<u32>,
    /// Goods of which a car was loaded less than full at this stop: its other empty cars of them
    /// leave empty (mask).
    #[serde(default)]
    pub part_loaded: Vec<usize>,
    /// Pitch and direction after the last step and the turn its speed limit goes
    /// by. They stay as they are when it turns round at a stop.
    #[serde(default)]
    pub pitch: f32,
    #[serde(default)]
    pub heading: Option<f32>,
    #[serde(default)]
    pub turning: f32,
    /// How far the last step moved it, and the distance it is drawn at (`Train::show`).
    #[serde(skip)]
    pub moved: f32,
    /// Slowing down for a stop or a block: the bell rings as it begins.
    #[serde(skip)]
    pub braking: bool,
    /// Waiting for one that goes over it on the same track: it is seen through.
    #[serde(skip)]
    pub passed: bool,
    #[serde(skip)]
    pub shown: f32,
    /// Its plan in time (ours).
    #[serde(default)]
    pub table: crate::traffic::Plan,
    /// Monthly history for the report screen and the panel.
    #[serde(default)]
    pub stats: TrainStats,
}

impl serde::Serialize for Train {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, s)
    }
}

impl<'de> serde::Deserialize<'de> for Train {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut t = Self::deserialize(d)?;
        if let Some((car, place)) = t.request.take()
            && t.queued.is_empty()
        {
            let full = t.plan.get(t.leg).is_some_and(|p| p.wait_full);
            t.queued.push(Queued { car, place, full });
        }
        Ok(t)
    }
}

/// Customize Train (MSG_CUSTOMIZE_TRAIN_COLOR / TEXTURE_NEXT / DECAL_NEXT): the colour the
/// NormalMap shader blends in where the normal map's alpha is below 1 (`f3PlayerColor`, train
/// set from the engine's rgbDefaultColor), the texture variant
/// (0 = `_diff`/`_nrml`, n = `_diff_v<n>`/`_nrml_v<n>`) and the logo (`train_decal_<n>.dds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Look {
    pub color: [u8; 3],
    pub skin: u8,
    pub logo: u8,
}

impl Look {
    /// The colour as shaders take it.
    pub fn paint(&self) -> macroquad::prelude::Vec3 {
        self.color.map(|c| f32::from(c) / 255.0).into()
    }
}

/// Hue 0..360, saturation and value 0..=255 to RGB, the Customize Train colour control's own
/// integer conversion.
pub fn hsv_to_rgb([h, s, v]: [i32; 3]) -> [u8; 3] {
    if s == 0 {
        return [v as u8; 3];
    }
    let (h, f) = (h.rem_euclid(360) / 60, h.rem_euclid(360) % 60);
    let low = ((255 - s) * v * 2 + 255) / 510;
    let part = |f: i32| ((15300 - f * s) * v * 2 + 15300) / 30600;
    let (up, down) = (part(60 - f), part(f));
    let (r, g, b) = match h {
        0 => (v, up, low),
        1 => (down, v, low),
        2 => (low, v, up),
        3 => (low, down, v),
        4 => (up, low, v),
        _ => (v, low, down),
    };
    [r as u8, g as u8, b as u8]
}

/// The inverse, for a colour the control opens on.
pub fn rgb_to_hsv(c: [u8; 3]) -> [i32; 3] {
    let [r, g, b] = c.map(i32::from);
    let (v, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = v - min;
    if d == 0 {
        return [0, 0, v];
    }
    let turn = |a: i32, b: i32| ((a - b) as f32 * 60.0 / d as f32).round() as i32;
    let h = if v == r {
        turn(g, b)
    } else if v == g {
        120 + turn(b, r)
    } else {
        240 + turn(r, g)
    };
    [h.rem_euclid(360), (d * 255 + v / 2) / v, v]
}

/// A train's last 60 months (slot = month - 1 + (year mod 5)*12, cleared on the month's first
/// world tick): world ticks moving, attaching/detaching cars, waiting
///  with their running total, revenue and maintenance;
/// lifetime the original.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct TrainStats {
    pub moving: Vec<u32>,
    pub attach: Vec<u32>,
    pub wait: Vec<u32>,
    pub ticks: u32,
    pub revenue: Vec<i64>,
    pub maint: Vec<i64>,
    pub life_revenue: i64,
    pub life_maint: i64,
}

fn ring<T: Default + Clone>(v: &mut Vec<T>) -> &mut Vec<T> {
    if v.len() != 60 {
        *v = vec![T::default(); 60];
    }
    v
}

impl TrainStats {
    /// Month start: the slot's old counts leave the total and the slot restarts.
    pub fn clear(&mut self, slot: usize) {
        let gone = ring(&mut self.moving)[slot] + ring(&mut self.attach)[slot] + ring(&mut self.wait)[slot];
        self.ticks -= gone.min(self.ticks);
        self.moving[slot] = 0;
        self.attach[slot] = 0;
        self.wait[slot] = 0;
        ring(&mut self.revenue)[slot] = 0;
        ring(&mut self.maint)[slot] = 0;
    }
    /// One world tick: 0 moving/loading/unloading, 1 attaching/detaching cars, 2 waiting.
    pub fn tick(&mut self, slot: usize, kind: u8) {
        self.ticks += 1;
        let r = match kind {
            1 => &mut self.attach,
            2 => &mut self.wait,
            _ => &mut self.moving,
        };
        ring(r)[slot] += 1;
    }
    pub fn earn(&mut self, slot: usize, amount: i64) {
        ring(&mut self.revenue)[slot] += amount;
        self.life_revenue += amount;
    }
    pub fn upkeep(&mut self, slot: usize, amount: i64) {
        ring(&mut self.maint)[slot] += amount;
        self.life_maint += amount;
    }
    fn pct(&self, v: &[u32]) -> u32 {
        if self.ticks == 0 { 0 } else { v.iter().sum::<u32>() * 100 / self.ticks }
    }
    /// "Attaching/detaching cars": trunc(sum*100 / total).
    pub fn attach_pct(&self) -> u32 {
        self.pct(&self.attach)
    }
    /// "Waiting", also the panel's "Waiting: @NUM%".
    pub fn wait_pct(&self) -> u32 {
        self.pct(&self.wait)
    }
    /// "Moving/loading/unloading": 100 minus the other two.
    pub fn moving_pct(&self) -> i64 {
        100 - self.attach_pct() as i64 - self.wait_pct() as i64
    }
    /// Revenue and upkeep of the `n` months before slot `now`.
    pub fn last_months(&self, now: usize, n: usize) -> (i64, i64) {
        let sum = |v: &[i64]| (1..=n).filter_map(|k| v.get((now + 60 - k) % 60)).sum();
        (sum(&self.revenue), sum(&self.maint))
    }
    /// The report's "Last 5 Years": the sum over all 60 slots (1.0 called it "Last Year").
    pub fn year_revenue(&self) -> i64 {
        self.revenue.iter().sum()
    }
    pub fn year_maint(&self) -> i64 {
        self.maint.iter().sum()
    }
}

/// A car in a station's queue for cargo.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Queued {
    pub car: usize,
    /// Its place in line: who came first is loaded first.
    pub place: u64,
    /// It waits for a full load. Settled as it joins the queue: new orders do not change it.
    pub full: bool,
}

/// One stop of a train's route: goods of its cars (≤ 8) and
/// whether the train waits there until its cars are full.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StopPlan {
    pub cars: Vec<usize>,
    pub wait_full: bool,
}

impl StopPlan {
    /// How many cars of `good` the list has.
    pub fn with_good(&self, good: usize) -> usize {
        self.cars.iter().filter(|&&g| g == good).count()
    }
}

impl Train {
    /// Colour, skin and logo as drawn (the engine's colour, skin 0 and logo 1 until customized).
    pub fn look(&self) -> Look {
        self.look.unwrap_or(self.engine.look())
    }

    /// `busy` is the track in blocks with other trains: its first leg ends elsewhere if it can, the
    /// later ones at the nearest platform, taken or not.
    pub fn new(net: &Network, engine: Engine, stops: &[usize], goods: &[usize], busy: &[PieceId]) -> Option<Self> {
        let cars = goods.iter().map(|&g| engine.new_car(g)).collect();
        Self::with_cars(net, engine, stops, cars, busy)
    }

    pub(crate) fn with_cars(net: &Network, engine: Engine, stops: &[usize], cars: Vec<Car>, busy: &[PieceId]) -> Option<Self> {
        if stops.len() < 2 || stops.len() > MAX_STOPS {
            return None;
        }
        let (from, to) = (stops[0], stops[1]);
        let legs = net.whole_loop_past(stops, busy).or_else(|| net.whole_loop(stops))?;
        let route = legs[0].clone();
        let mut t = Self {
            id: new_id(),
            engine,
            stations: [from, to],
            stops: stops.to_vec(),
            leg: 1,
            route,
            bounds: Vec::new(),
            dist: 0.0,
            limit: 0.0,
            speed: 0.0,
            target: 0.0,
            counter: 0,
            load: 0.0,
            state: TrainState::Stopped(dwell(0)),
            arrivals: 0,
            maintenance_in: 40,
            block_limit: f32::INFINITY,
            strict: true,
            stuck: 0,
            reviewed: 0,
            review: false,
            chooses: false,
            full: false,
            replanned: false,
            loop_plan: legs.into_iter().enumerate().map(|(k, way)| ((k + 1) % stops.len(), way)).collect(),
            loop_past: Default::default(),
            ran: Vec::new(),
            priority: 2,
            owner: 0,
            slot: 0,
            cars,
            plan: Vec::new(),
            waiting: None,
            reroute_in: 0,
            mods: no_mods(),
            leg_sum: 0.0,
            leg_steps: 0,
            best: 0.0,
            diverted: false,
            earned: 0,
            stats: TrainStats::default(),
            look: None,
            title: None,
            serving: None,
            leaves: false,
            turned: false,
            next: None,
            arrived: true,
            begun: false,
            emptied: false,
            stays: false,
            turns: Some(false),
            lead: 0.0,
            long: 0.0,
            first_move: 0.0,
            new: false,
            unlisted: false,
            queued: Vec::new(),
            request: None,
            loading: None,
            part_loaded: Vec::new(),
            pitch: 0.0,
            heading: None,
            turning: 0.0,
            moved: 0.0,
            braking: false,
            passed: false,
            shown: 0.0,
            table: Default::default(),
        };
        let plan = std::mem::take(&mut t.loop_plan);
        t.set_plan(net, Some(plan));
        t.route.extend_from_slice(&t.loop_past[0]);
        t.measure(net);
        t.dist = t.start_pos(net, from);
        Some(t)
    }

    /// A train just bought: the engine alone, at its first stop and facing the
    /// second, where the ordinary service adds the cars one by one behind it. The engine's origin
    /// stands on the stop point itself: the original starts the path there at distance 0.
    pub fn set_at_first_stop(&mut self, net: &Network) {
        self.stations = [self.stops[1], self.stops[0]];
        self.leg = 0;
        (self.turned, self.turns) = (true, Some(false));
        self.next = Some(1);
        self.dist = self.stop_pos(net, 0, self.stops[0]) + self.engine.front;
        self.limit = self.dist;
        self.cars.clear();
        self.new = true;
        self.serving = Some(net.stations[self.stops[0]].def.turn_time);
        self.state = TrainState::Stopped(NEW_TRAIN_WAIT + 1);
        (self.heading, self.turning) = (Some(PI / 2.0), 0.0); // (it is put there facing north)
        self.find_first_move(net);
    }

    /// The same for `old` moved to this route: with its cars, after what was left of its last stop, and
    /// at the speed it had.
    pub fn moved_from(&mut self, net: &Network, old: &Train) {
        self.set_at_first_stop(net);
        self.cars = old.cars.clone();
        (self.speed, self.new) = (old.speed, false);
        self.find_first_move(net);
        self.state = TrainState::Stopped(match (old.serving, old.state) {
            (Some(_), TrainState::Stopped(left)) => left,
            (Some(turn), TrainState::Running) => turn + 1,
            _ => 1,
        });
        (self.heading, self.turning, self.pitch) = (old.heading, old.turning, old.pitch);
    }

    /// From the stop point to where a train as long as it is now halts at this stop: it goes there
    /// before anything is added or loaded, and stays there however many cars are (keeps the length until the train leaves).
    fn find_first_move(&mut self, net: &Network) {
        self.first_move = self.centred(self.stop_pos(net, 0, self.stops[0]), self.length()) - self.dist;
    }

    /// Where the head stands of a train `long`, centred on the stop point.
    fn centred(&self, stop: f32, long: f32) -> f32 {
        (stop + long * 0.5 + self.skew()).min(self.track_end())
    }

    #[cfg(test)]
    pub fn route_for_test(&mut self, route: Vec<(PieceId, bool)>, net: &Network) {
        (self.route, self.stations, self.turned, self.serving) = (route, [0, 1], false, None);
        self.lengthen(net);
        self.measure(net);
    }

    /// Come in over `legs[0]` with the engine's origin at `at`, leave the cars, turn round and stand
    /// ready to go over `legs[1]`.
    #[cfg(test)]
    pub fn replay_for_test(&mut self, net: &Network, legs: [Vec<(PieceId, bool)>; 2], at: f32) {
        let ([into, away], front) = (legs, self.engine.front);
        (self.route, self.leg, self.stations, self.turned) = (into, 1, [0, 1], false);
        let mut sum = 0.0;
        self.bounds = self
            .route
            .iter()
            .map(|r| {
                sum += net.pieces[r.0].curve.length;
                sum
            })
            .collect();
        (self.dist, self.serving, self.lead) = (at + front, Some(TURN_TIME), 0.0);
        let (heading, pitch) = self.sample(net, at);
        (self.heading, self.pitch) = (Some(heading), pitch);
        self.cars.clear();
        self.load = 0.0;
        let i = self.route.iter().position(|r| r.0 == 1).unwrap_or(0);
        let past: Vec<(PieceId, bool)> = self.route[i + 1..].to_vec();
        self.flip(net, away[past.len()..].to_vec(), true);
        (self.serving, self.turned, self.state, self.speed) = (None, false, TrainState::Running, 0.0);
        self.limit = f32::MAX;
    }

    /// Index in the route of the platform of the stop it is at or heading for: the last one on it, or
    /// the first once it has turned there.
    pub fn at_stop(&self, net: &Network) -> usize {
        let tracks = net.station_tracks(self.stations[1]);
        if self.turned {
            return self.route.iter().position(|r| tracks.contains(&r.0)).unwrap_or(0);
        }
        self.route.iter().rposition(|r| tracks.contains(&r.0)).unwrap_or(self.route.len() - 1)
    }

    /// The stop its way leads to (index in `stops`).
    fn ahead(&self) -> usize {
        self.next.filter(|&n| self.turned && n < self.stops.len()).unwrap_or(self.leg)
    }

    /// Index in the route of the platform its way ends on.
    pub fn way_end(&self, net: &Network) -> usize {
        if self.ahead() == self.leg {
            return self.at_stop(net);
        }
        let tracks = net.station_tracks(self.stops[self.ahead()]);
        self.route.iter().rposition(|r| tracks.contains(&r.0)).unwrap_or(self.route.len() - 1)
    }

    /// The track of the station where it is or which it is heading for.
    pub fn platform(&self, net: &Network) -> PieceId {
        self.route[self.at_stop(net)].0
    }

    /// The piece after the one its engine is on, on the way to the stop ahead.
    pub fn next_piece(&self, net: &Network) -> Option<PieceId> {
        let k = self.route_index((self.dist - self.engine.front).max(0.0)) + 1;
        (!self.turned && k <= self.at_stop(net)).then(|| self.route[k].0)
    }

    /// Its engine is on the last piece of its loop, which has piece `p` in it: since 1.1
    /// no new way is looked for there, so that piece has to stay until the next loop is planned.
    pub fn ends_loop_over(&self, net: &Network, p: PieceId) -> bool {
        self.leg == 0
            && !self.at_first_stop()
            && self.route_index((self.dist - self.engine.front).max(0.0)) == self.at_stop(net)
            && (self.ran.contains(&p) || self.route.iter().any(|r| r.0 == p))
    }

    /// Route distance of the stop point of station `s` on route piece `i`.
    fn stop_pos(&self, net: &Network, i: usize, s: usize) -> f32 {
        let (p, fwd) = self.route[i];
        let at = net.stop_on_way(s, p);
        let start = if i == 0 { 0.0 } else { self.bounds[i - 1] };
        start + if fwd { at } else { net.pieces[p].curve.length - at }
    }

    /// Route pieces in order with direction.
    pub fn route(&self) -> &[(PieceId, bool)] {
        &self.route
    }

    /// Where piece `k` of its route begins.
    pub(crate) fn starts_at(&self, k: usize) -> f32 {
        if k == 0 { 0.0 } else { self.bounds[k - 1] }
    }

    /// Go by `ways`, each to its stop (index in `stops`), the first from the piece under the head.
    pub(crate) fn go_by(&mut self, net: &Network, ways: Vec<(usize, Vec<(PieceId, bool)>)>) {
        let stands = self.turned.then_some(self.limit);
        let mut ways = ways.into_iter();
        let Some((stop, way)) = ways.next() else { return };
        self.route.truncate(self.route_index(self.dist));
        self.route.extend(way);
        let mut plan: std::collections::VecDeque<_> = ways.collect();
        if self.turned {
            plan.push_front((stop, self.route[self.at_stop(net)..].to_vec()));
        }
        self.set_plan(net, Some(plan));
        self.lengthen(net);
        self.measure(net);
        self.limit = stands.unwrap_or(self.limit);
    }

    /// Length of an empty car for `good`.
    pub(crate) fn good_len(&self, good: usize) -> f32 {
        self.engine.car_lens.get(good).copied().filter(|l| *l > 0.0).unwrap_or(CAR_LEN)
    }

    fn piece_len(&self, net: &Network, i: usize) -> f32 {
        net.pieces[self.route[i].0].curve.length
    }

    /// Plan the rest of the loop, and with it the track each way leads on over past its platform as
    /// the track lies now: what is laid later counts for the loop after it.
    pub(crate) fn set_plan(&mut self, net: &Network, plan: Option<std::collections::VecDeque<(usize, Vec<(PieceId, bool)>)>>) {
        let plan = plan.unwrap_or_default();
        self.loop_past = (0..plan.len()).map(|k| self.past(net, &plan[k].1, plan[k].0, plan.get(k + 1))).collect();
        self.loop_plan = plan;
    }

    /// The track the way to stop `stop` leads on over past its platform: as far as its block goes on
    /// without a switch, as a train longer than that piece of track has room for
    /// stands on the next too, and when the leg `then` after it leaves the way it came in, over that
    /// one's, switches and signals too, until `JOINED` of it is there.
    fn past(
        &self,
        net: &Network,
        way: &[(PieceId, bool)],
        stop: usize,
        then: Option<&(usize, Vec<(PieceId, bool)>)>,
    ) -> Vec<(PieceId, bool)> {
        let at = way.len() - 1;
        let mut whole = way.to_vec();
        lead_past(net, &mut whole, self.stops[stop]);
        if let Some((next, on)) = then.filter(|t| t.1[0] == way[at]) {
            let mut on = on.clone();
            lead_past(net, &mut on, self.stops[*next]);
            let tracks = net.station_tracks(self.stops[stop]);
            let mut left = JOINED;
            for (k, &r) in (at + 1..).zip(&on[1..]) {
                if left <= 0.0 || tracks.contains(&r.0) {
                    break;
                }
                if whole.get(k) != Some(&r) {
                    whole.truncate(k);
                    whole.push(r);
                }
                left -= net.pieces[r.0].curve.length;
            }
        }
        whole.split_off(at + 1)
    }

    /// `way` to the next stop `next` and the track it leads on over past its platform.
    fn led(&self, net: &Network, next: usize, way: Vec<(PieceId, bool)>) -> Vec<(PieceId, bool)> {
        let planned = self.loop_plan.front().is_some_and(|p| p.0 == next && p.1 == way) && self.loop_past.len() == self.loop_plan.len();
        let past = if planned { self.loop_past[0].clone() } else { self.past(net, &way, next, None) };
        [way, past].concat()
    }

    /// The way it is on has been planned anew: past its platform it leads on as the track lies now.
    /// Track its head stands on already stays.
    pub(crate) fn lengthen(&mut self, net: &Network) {
        let stop = self.ahead();
        // (the last leg of the loop has none after it yet)
        let then = if stop == 0 {
            None
        } else if self.turned {
            self.loop_plan.get(1).cloned()
        } else {
            self.next_route(net)
        };
        self.lengthen_by(net, then.as_ref());
    }

    /// The same with `then` as the leg after it.
    fn lengthen_by(&mut self, net: &Network, then: Option<&(usize, Vec<(PieceId, bool)>)>) {
        let (at, stop) = (self.way_end(net), self.ahead());
        let (mut head, mut end) = (0, self.piece_len(net, 0));
        while end < self.dist && head + 1 < self.route.len() {
            head += 1;
            end += self.piece_len(net, head);
        }
        let past = self.past(net, &self.route[..=at], stop, then);
        self.route.truncate(head.max(at) + 1);
        for (k, on) in (at + 1..).zip(past) {
            if self.route.get(k) != Some(&on) {
                if k <= head && k < self.route.len() {
                    lead_past(net, &mut self.route, self.stops[stop]);
                    break;
                }
                self.route.truncate(k);
                self.route.push(on);
            }
        }
    }

    pub(crate) fn measure(&mut self, net: &Network) {
        let mut acc = 0.0;
        self.bounds = (0..self.route.len())
            .map(|i| {
                acc += self.piece_len(net, i);
                acc
            })
            .collect();
        if self.serving.is_some() || self.stays {
            return; // `limit` is where it stands or pulls up to
        }
        let last = self.at_stop(net);
        let stop = self.stop_pos(net, last, self.stations[1]);
        let head = if !self.at_annex(net) {
            // the train centred on the destination platform: the head (`dist`) half a train
            // past the stop point
            if self.long == 0.0 {
                self.long = self.length();
            }
            stop + self.long * 0.5 + self.skew()
        } else {
            stop + self.into_annex(net, self.lead)
        };
        // at most 50 short of the track's end
        self.limit = head.min(self.track_end());
    }

    /// The stop is an industry's annex with a car list: cars are pulled under the loader one
    /// by one.
    pub fn loads_car_by_car(&self, net: &Network) -> bool {
        self.at_annex(net) && self.plan.get(self.leg).is_some_and(|p| !p.cars.is_empty())
    }

    /// At an annex where it does not turn first its place goes by its list of cars, also before a
    /// car is emptied or dropped: a rival's train may get that list as it comes in.
    pub fn pulls_up(&self, net: &Network) -> bool {
        self.at_annex(net) && !self.turns_ahead(net)
    }

    fn at_annex(&self, net: &Network) -> bool {
        matches!(net.stations[self.stations[1]].serves, crate::network::Serves::Industry(_))
    }

    /// Whether it leaves the stop ahead the way it comes in, as asked when it set out
    /// for it (a train that plans its way anew at every stop asks there). The end of the loop is not
    /// looked past: there it turns as the next one begins.
    fn turns_ahead(&self, net: &Network) -> bool {
        self.turns
            .filter(|_| !crate::ways::smart())
            .unwrap_or_else(|| self.leg != 0 && self.next_route(net).is_some_and(|(_, r)| r[0].1 != self.route[self.at_stop(net)].1))
    }

    /// Ask it for the stop it now sets out for.
    fn ask_turn(&mut self, net: &Network) {
        self.turns = None;
        self.turns = Some(self.turns_ahead(net));
    }

    /// Where the head stands at an annex to work on the car behind `lead` of them.
    pub fn annex_pos(&self, net: &Network, lead: f32) -> Option<f32> {
        if !self.at_annex(net) {
            return None;
        }
        let stop = self.stop_pos(net, self.at_stop(net), self.stations[1]);
        Some((stop + self.into_annex(net, lead)).min(self.track_end()))
    }

    /// How far past the stop point of an annex the head goes: the first car to load stands 100 past
    /// it; one that turns there first, or has no list of cars for it, halts with the engine on it.
    fn into_annex(&self, net: &Network, lead: f32) -> f32 {
        if self.loads_car_by_car(net) && (self.serving.is_some() || !self.turns_ahead(net)) {
            self.engine_len() + 100.0 + lead
        } else {
            self.engine.front
        }
    }

    /// It has come to its stop when it still stands where it is to halt (looked at a step
    /// later): an annex whose list of cars has changed since sends it on, or back.
    /// True when it has just come in.
    pub fn check_arrival(&mut self, net: &Network, lead: f32) -> bool {
        // (one that begins its loop anew, or is new, has not moved)
        if !self.arrived || self.moved == 0.0 {
            return false;
        }
        let serving = self.serving.take();
        if self.annex_pos(net, lead).is_none_or(|at| (at - self.dist).abs() <= 0.01) {
            self.serving = serving;
            return true;
        }
        (self.arrived, self.state) = (false, TrainState::Running);
        self.arrivals -= u32::from(!self.begun);
        false
    }

    /// Its place at an annex is asked for anew in every step: the list of cars may
    /// have changed, and past its new place it is put back at once.
    pub fn ask_place(&mut self, net: &Network, lead: f32) {
        if self.state == TrainState::Running
            && let Some(at) = self.annex_pos(net, lead)
        {
            (self.lead, self.limit) = (lead, at);
        }
    }

    /// How much further ahead of the engine's origin its front hookup is than the back one behind:
    /// the stop point is counted from the origin and the back hookup.
    pub(crate) fn skew(&self) -> f32 {
        if self.engine.loco_len > 0.0 { 2.0 * self.engine.front - self.engine.loco_len } else { 0.0 }
    }

    /// The furthest the head may go: 50 short of the track's end for the back hookup's point, which
    /// can put a long nose past the end; there it stops at the end (ours).
    fn track_end(&self) -> f32 {
        (self.total() - 50.0 + self.skew()).min(self.total())
    }

    /// Back hookup of the last vehicle from its origin; `None` for an engine alone.
    fn last_back(&self) -> Option<f32> {
        match self.cars.last() {
            Some(c) => Some(self.car_back(c)),
            None => (self.engine.tender_back < 0.0).then_some(self.engine.tender_back),
        }
    }

    /// Index in `stops` and route of the next leg after the stop it is at or heading for.
    pub fn next_route(&self, net: &Network) -> Option<(usize, Vec<(PieceId, bool)>)> {
        let here = self.stations[1];
        let at = self.route[self.at_stop(net)].0;
        if let Some((next, route)) = self.planned(at) {
            return Some((*next, route.clone()));
        }
        if let Some(plan) = self.plan_loop(net, self.leg, at) {
            return plan.into_iter().next();
        }
        (1..=self.stops.len()).find_map(|k| {
            let next = (self.leg + k) % self.stops.len();
            let to = self.stops[next];
            if to == here { None } else { net.route_to(here, at, to).map(|r| (next, r)) }
        })
    }

    /// The next leg as planned at the start of the loop, unless a detour ended on another platform.
    fn planned(&self, at: PieceId) -> Option<&(usize, Vec<(PieceId, bool)>)> {
        let next = |n: usize| {
            n == (self.leg + 1) % self.stops.len() || crate::ways::smart() && Some(n) == self.follows(self.leg, self.stations[1])
        };
        self.loop_plan.front().filter(|x| next(x.0) && x.1.first().is_some_and(|r| r.0 == at))
    }

    /// Plan the legs from platform `at` of stop `leg` to the end of the loop, if every stop of it
    /// can be reached and the second stop from there again.
    fn plan_loop(&self, net: &Network, leg: usize, at: PieceId) -> Option<std::collections::VecDeque<(usize, Vec<(PieceId, bool)>)>> {
        self.plan_loop_past(net, leg, at, &[])
    }

    /// The same without the tracks in `busy` at the next stop.
    #[allow(clippy::type_complexity)]
    fn plan_loop_past(
        &self,
        net: &Network,
        leg: usize,
        at: PieceId,
        busy: &[PieceId],
    ) -> Option<std::collections::VecDeque<(usize, Vec<(PieceId, bool)>)>> {
        self.plan_loop_by(net, leg, at, busy, true)
    }

    #[allow(clippy::type_complexity)]
    fn plan_loop_by(
        &self,
        net: &Network,
        leg: usize,
        at: PieceId,
        busy: &[PieceId],
        any: bool,
    ) -> Option<std::collections::VecDeque<(usize, Vec<(PieceId, bool)>)>> {
        let here = self.stops[leg];
        let legs: Vec<usize> = (leg + 1..=self.stops.len()).map(|k| k % self.stops.len()).collect();
        let mut stops: Vec<usize> = legs.iter().map(|&k| self.stops[k]).collect();
        // (a train that has skipped a stop stands elsewhere than its leg says)
        if leg == self.leg && here != self.stations[1] || here == stops[0] {
            return None;
        }
        // (a route that ends where it began needs no way back there)
        if legs.len() > 1 && stops.last() == stops.get(stops.len() - 2) {
            stops.pop();
        }
        let n = stops.len();
        stops.push(self.stops[1]);
        Some(legs.into_iter().zip(net.plan_by(here, at, &stops, busy, any)?.into_iter().take(n)).collect())
    }

    /// The next leg leaves the way the train came in, so it turns round before cars are added
    /// or loaded. True when it just did. Whether it turns was settled as it left the
    /// last stop: with another route by now it moves all the same though it goes straight on, or
    /// leaves without having turned.
    pub fn turn_at_stop(&mut self, net: &Network) -> bool {
        if self.turned && self.next.is_some() || !self.turns_ahead(net) {
            return false;
        }
        let Some((next, way)) = self.next_route(net) else { return false };
        if self.leg != 0 {
            self.leg_run(net);
        }
        let way = self.led(net, next, way);
        if way[0].1 != self.route[self.at_stop(net)].1 {
            self.flip(net, way, true);
        } else {
            let i = self.at_stop(net);
            self.dist = self.mirrored(net);
            self.run_on(i, way);
            self.turned = true;
            self.measure(net);
            self.dist = self.dist.min(self.total());
            self.limit = self.dist;
        }
        (self.next, self.turns, self.speed) = (Some(next), Some(false), 0.0);
        true
    }

    /// Where its head is once it has turned on the spot, along the way it came: what
    /// was behind the stop point comes before it. An engine alone is as far on the other side of
    /// the point, and at an annex nothing moves. Its way may begin at the platform:
    /// it stays on that.
    fn mirrored(&self, net: &Network) -> f32 {
        let stop = self.stop_pos(net, self.at_stop(net), self.stations[1]);
        if self.at_annex(net) { self.dist } else { (2.0 * stop - self.dist + self.turn_len()).max(self.length().min(self.dist)) }
    }

    fn turn_len(&self) -> f32 {
        let front = self.engine.front;
        self.last_back().map_or(2.0 * front, |back| self.length() + front + back)
    }

    /// Remember the track of the leg that ends here.
    fn leg_run(&mut self, net: &Network) {
        let (from, i) = (net.station_tracks(self.stations[0]), self.at_stop(net));
        let first = self.route[..i].iter().position(|r| from.contains(&r.0)).unwrap_or(0);
        self.ran.extend(self.route[first..=i].iter().map(|r| r.0));
    }

    /// It stands at the end of its loop, whose last cars are still to be unloaded there.
    pub fn loop_ends(&self) -> bool {
        self.leg == 0 && self.arrivals > 0 && !self.begun && self.stations[1] == self.stops[0]
    }

    /// The next loop begins on the track the train stands on: the whole of it is
    /// planned at once and the train turns round if it has to. A step later it comes in once more,
    /// where its length now puts it, unless the blocks ahead hold it, and only then takes on cars
    /// and cargo. False when it cannot run the loop from here.
    pub fn begin_loop(&mut self, net: &Network) -> bool {
        let i = self.at_stop(net);
        let planned = crate::ways::smart() && self.planned(self.route[i].0).is_some();
        let Some(plan) = (if planned { Some(self.loop_plan.clone()) } else { self.plan_loop(net, 0, self.route[i].0) }) else {
            return false;
        };
        self.set_plan(net, Some(plan));
        self.replanned = false;
        let (next, way) = self.loop_plan[0].clone();
        let way = self.led(net, next, way);
        let turns = way[0].1 != self.route[i].1;
        if turns {
            self.flip(net, way, true);
        } else {
            self.run_on(i, way);
        }
        (self.serving, self.turned, self.next, self.begun, self.turns) = (None, true, Some(next), true, Some(false));
        self.speed = 0.0;
        self.stays = turns && !self.at_annex(net);
        self.first_move = 0.0;
        // (past its first cargo it stands until the step, which puts it back with no speed at all)
        self.measure(net);
        true
    }

    /// The shortest way from the head to stop `next` where that stands past the platform on another
    /// branch than `way` takes (the route was changed meanwhile).
    fn from_head(&self, net: &Network, next: usize, way: &[(PieceId, bool)]) -> Option<Vec<(PieceId, bool)>> {
        let (at, head) = (self.at_stop(net), self.route_index(self.dist));
        if self.turned || head <= at || self.route[at..=head].iter().zip(way).all(|(a, b)| a == b) {
            return None;
        }
        let on = net.nearest(&[self.route[head]], &net.station_tracks(self.stops[next]))?;
        Some([&self.route[at..head], &on].concat())
    }

    /// Go on by `way` from the platform, piece `i` of the route, keeping the track still under the
    /// cars.
    fn run_on(&mut self, i: usize, way: Vec<(PieceId, bool)>) {
        let tail = self.dist - self.length();
        let first = self.bounds.partition_point(|&b| b <= tail).min(i);
        self.dist -= if first == 0 { 0.0 } else { self.bounds[first - 1] };
        self.route.truncate(i);
        self.route.drain(..first);
        self.route.extend(way);
    }

    /// Face the other way on the station track, on to `route`: standing where it stood. At an annex the engine stays as far past the stop point as it was (moves only city trains, the end of the loop the original all), and so does a train that was
    /// not to turn here (`turned` false). The first step off still goes by the slope it
    /// came in on and takes the turn for the sharpest of curves, so the second may be held to 10
    /// (saved games: `a_saved_train_sets_off_as_in_the_original`).
    fn flip(&mut self, net: &Network, route: Vec<(PieceId, bool)>, turned: bool) {
        let i = self.at_stop(net);
        let start = if i == 0 { 0.0 } else { self.bounds[i - 1] };
        let len = if turned && (!self.at_annex(net) || self.leg == 0) {
            self.turn_len()
        } else {
            // (counted from the stop point: the same number the other way)
            2.0 * (self.dist - self.stop_pos(net, i, self.stations[1]))
        };
        // the head may be past the platform piece (cars dropped by a train that had turned):
        // that track stays in the route, or the train would end up before its start
        let head = self.route_index(self.dist).max(i);
        let end = start + (i..=head).map(|k| self.piece_len(net, k)).sum::<f32>();
        // (halted short of an annex by the end of its track it would stand before the start)
        self.dist = (end - self.dist + len).max(self.engine.front);
        let mut route = route;
        route.splice(0..0, self.route[i + 1..=head].iter().rev().map(|&(p, fwd)| (p, !fwd)));
        self.route = route;
        self.turned = !self.turned;
        self.serving.get_or_insert(TURN_TIME);
        self.measure(net);
        // a train longer than the whole way to the next stop
        self.dist = self.dist.min(self.total());
        self.limit = self.dist;
    }

    /// Head position when setting off from station `s`: where it stood on arrival, facing the
    /// other way if the train turned.
    fn start_pos(&self, net: &Network, s: usize) -> f32 {
        let len = self.length();
        (self.stop_pos(net, 0, s) + len * 0.5).max(len + 50.0).min(self.limit)
    }

    /// Train length: hookup to hookup over engine, tender and cars.
    pub fn length(&self) -> f32 {
        self.engine_len() + self.cars.iter().map(|c| self.car_len(c)).sum::<f32>()
    }

    /// How many of its cars are for `good`.
    pub fn with_good(&self, good: usize) -> usize {
        self.cars.iter().filter(|c| c.good == good).count()
    }

    /// Another engine, after any passenger and mail refit. It takes the place of the old one by the
    /// origins of their models (the distance run stays as it was), so a longer nose reaches
    /// further.
    pub fn set_engine(&mut self, engine: crate::world::Engine) {
        for c in self.cars.iter_mut().filter(|c| c.body.is_none()) {
            c.body = self.engine.new_car(c.good).body;
        }
        let by = engine.front - self.engine.front;
        self.engine = engine;
        // (no further than the track goes, and where it halts neither)
        let end = self.total();
        self.dist = (self.dist + by).min(end.max(self.dist)).max(0.0);
        self.limit = (self.limit + by).min(end.max(self.limit));
    }

    pub fn car_len(&self, c: &Car) -> f32 {
        let len = c.body.as_ref().map(|b| b.len).or_else(|| self.engine.car_lens.get(c.good).copied());
        len.filter(|l| *l > 0.0).unwrap_or(CAR_LEN)
    }

    /// Back hookup of a car from its origin (negative).
    pub fn car_back(&self, c: &Car) -> f32 {
        let back = c.body.as_ref().map(|b| b.back).or_else(|| self.engine.car_backs.get(c.good).copied());
        back.filter(|b| *b < 0.0).unwrap_or(self.car_len(c) * -0.5)
    }

    /// The middle of car `c`.
    pub fn car_xyz(&self, net: &Network, c: usize) -> [f32; 3] {
        let ahead: f32 = self.cars[..c].iter().map(|c| self.car_len(c)).sum();
        self.pose(net, self.dist - self.engine_len() - ahead - self.car_len(&self.cars[c]) * 0.5).0
    }

    pub fn engine_len(&self) -> f32 {
        if self.engine.len > 0.0 { self.engine.len } else { ENGINE_LEN }
    }

    /// Locomotive body length without tender (for 1.5x block standoff).
    pub fn loco_len(&self) -> f32 {
        if self.engine.loco_len > 0.0 { self.engine.loco_len } else { self.engine_len() }
    }

    /// Route pieces overlapping route distances [from, to], with the distance where each
    /// starts.
    pub fn pieces_between(&self, from: f32, to: f32) -> impl Iterator<Item = (PieceId, f32)> + '_ {
        (0..self.route.len()).filter_map(move |i| {
            let start = if i == 0 { 0.0 } else { self.bounds[i - 1] };
            (self.bounds[i] >= from && start <= to).then_some((self.route[i].0, start))
        })
    }

    /// Track under the train: piece and the arc range covered, in the piece's own direction.
    pub fn spans(&self, net: &Network) -> Vec<(PieceId, f32, f32)> {
        let (from, to) = (self.dist - self.length(), self.dist);
        (0..self.route.len())
            .filter_map(|i| {
                let start = if i == 0 { 0.0 } else { self.bounds[i - 1] };
                if self.bounds[i] < from || start > to {
                    return None;
                }
                let len = self.piece_len(net, i);
                let (a, b) = ((from - start).clamp(0.0, len), (to - start).clamp(0.0, len));
                let (p, fwd) = self.route[i];
                Some(if fwd { (p, a, b) } else { (p, len - b, len - a) })
            })
            .collect()
    }

    pub fn total(&self) -> f32 {
        *self.bounds.last().unwrap_or(&0.0)
    }

    /// Piece and arc length from its `a` end at route distance `d`.
    pub fn locate(&self, net: &Network, d: f32) -> (PieceId, f32) {
        let d = d.clamp(0.0, self.total());
        let i = self.bounds.partition_point(|&b| b < d).min(self.route.len() - 1);
        let start = if i == 0 { 0.0 } else { self.bounds[i - 1] };
        let (piece, fwd) = self.route[i];
        let len = net.pieces[piece].curve.length;
        (piece, if fwd { d - start } else { len - (d - start) })
    }

    /// Where the train is drawn `part` (0..1) of the way through the current world tick: the
    /// game's second, presentation copy of the motion starts each tick from
    /// where the simulation stood and runs up to where it has got to.
    pub fn show(&mut self, part: f32) {
        self.shown = self.dist - self.moved * (1.0 - part.clamp(0.0, 1.0));
    }

    /// Whether piece `p` lies under its last cars behind the start of its route: one that has turned
    /// at its stop and got more cars since may reach past the platform.
    pub fn hangs_over(&self, net: &Network, p: PieceId) -> bool {
        let over = self.length() - self.dist;
        let mut at = 0.0;
        while at < over {
            match self.behind(net, at) {
                Some((q, _, _)) if q == p => return true,
                Some((_, _, end)) => at = end,
                None => break,
            }
        }
        false
    }

    /// The piece `d` behind the start of its route, whether it comes that way in its own direction, and how
    /// far behind it begins.
    fn behind(&self, net: &Network, d: f32) -> Option<(PieceId, bool, f32)> {
        let (mut p, mut fwd) = *self.route.first()?;
        let mut end = 0.0;
        for _ in 0..16 {
            let n = if fwd { net.pieces[p].a } else { net.pieces[p].b };
            let ahead = net.away(p, n);
            let q = net.nodes[n].pieces.iter().copied().find(|&q| q != p && turn(net.away(q, n), ahead) > PI * 0.9)?;
            (p, fwd) = (q, net.pieces[q].b == n);
            end += net.pieces[q].curve.length;
            if d < end {
                return Some((p, fwd, end));
            }
        }
        None
    }

    /// Like `locate`, but behind the start of the route it goes on along the track straight back.
    /// Past the track's ends the arc length is less than 0 or more than the piece has.
    pub fn locate_past(&self, net: &Network, d: f32) -> Option<(PieceId, f32)> {
        let (mut p, mut fwd) = *self.route.first()?;
        let over = d - self.total();
        if over > 0.0 {
            let &(p, fwd) = self.route.last()?;
            return Some((p, if fwd { net.pieces[p].curve.length + over } else { -over }));
        }
        if d >= 0.0 {
            return Some(self.locate(net, d));
        }
        let mut left = -d;
        for _ in 0..16 {
            let n = if fwd { net.pieces[p].a } else { net.pieces[p].b };
            let ahead = net.away(p, n);
            let Some(q) = net.nodes[n].pieces.iter().copied().find(|&q| q != p && turn(net.away(q, n), ahead) > PI * 0.9) else { break };
            (p, fwd) = (q, net.pieces[q].b == n);
            let len = net.pieces[q].curve.length;
            if left <= len {
                return Some((p, if fwd { len - left } else { left }));
            }
            left -= len;
        }
        Some((p, if fwd { -left } else { net.pieces[p].curve.length + left }))
    }

    /// Heading and pitch (uphill positive) of the way at route distance `d` as the motion feels
    /// them: the parameter of a piece grows evenly with its length.
    fn sample(&self, net: &Network, d: f32) -> (f32, f32) {
        let d = d.clamp(0.0, self.total());
        let i = self.bounds.partition_point(|&b| b < d).min(self.route.len() - 1);
        let start = if i == 0 { 0.0 } else { self.bounds[i - 1] };
        let (piece, fwd) = self.route[i];
        let curve = &net.pieces[piece].curve;
        let t = ((if fwd { d - start } else { curve.length - (d - start) }) / curve.length.max(1.0)).clamp(0.0, 1.0);
        let (h, p) = (curve.heading(t), crate::structures::pitch(curve, curve.derivative(t)[2]));
        if fwd { (h, p) } else { ((h + PI) % (2.0 * PI), -p) }
    }

    /// Going up so steeply that it loses speed: the engine is seen to struggle.
    pub fn labours(&self, net: &Network) -> bool {
        self.target < self.speed && self.sample(net, self.dist - self.engine.front).1 >= crate::gait::STEEP
    }

    /// Position and travel heading at route distance `d`.
    pub fn pose(&self, net: &Network, d: f32) -> ([f32; 3], f32) {
        let d = d.clamp(0.0, self.total());
        let i = self.bounds.partition_point(|&b| b < d).min(self.route.len() - 1);
        let start = if i == 0 { 0.0 } else { self.bounds[i - 1] };
        let (piece, fwd) = self.route[i];
        let curve = &net.pieces[piece].curve;
        let rel = d - start;
        let s = if fwd { rel } else { curve.length - rel };
        let t = curve.t_at(s);
        let h = curve.heading(t);
        (curve.point(t), if fwd { h } else { (h + PI) % (2.0 * PI) })
    }

    /// Average speed of the leg just run (mph).
    pub fn leg_average(&self) -> f32 {
        if self.leg_steps == 0 { 0.0 } else { self.leg_sum / self.leg_steps as f32 }
    }

    /// World tick age/cargo counter increment, called before
    /// maintenance so age tiers trigger on exact 1000-tick multiples. False when it did not age:
    /// one just put on its route has no way before its next step.
    pub fn age_tick(&mut self) -> bool {
        for car in self.cars.iter_mut().filter(|c| c.amount > 0.0) {
            car.counter += 1;
        }
        self.counter += !self.new as u32;
        !self.new
    }

    /// One SIM step; returns true when the train has just arrived at `stations[1]`.
    pub fn step(&mut self, net: &Network) -> bool {
        (self.moved, self.new) = (0.0, false);
        if let TrainState::Stopped(left) = self.state {
            if left > 1 {
                self.state = TrainState::Stopped(left - 1);
                return false;
            }
            self.state = TrainState::Running;
            // one longer than its whole way already stands at the next stop: it arrives there
            if self.dist >= self.limit && self.serving.is_some() {
                self.long = 0.0;
                self.turn_around(net);
            }
            (self.leg_sum, self.leg_steps) = (0.0, 0);
        }
        let stop_at = self.limit.min(self.block_limit.max(self.dist));

        // grade drag: clamp(pitch, −0.02, 0.5)·load·10; empty trains feel no grade
        // felt where the engine's origin stood after the last step
        let mut drag = (self.pitch.clamp(-0.02, 0.5) * self.load) * 10.0;
        if drag > 0.0 {
            drag *= self.mods[1];
        }
        let engine = engine_speed_with(&self.engine, self.counter, self.load, drag, self.mods[2]);
        let mut target = engine.min(curve_limit(self.turning));

        // braking towards the stop point or the block limit, where it stands with its speed
        // running down to 4; twice as fast when pulling up to the next car
        let rem = stop_at - self.dist;
        let s = self.speed * 0.1;
        let stop = (s * s) * self.speed;
        self.braking = false;
        if rem < stop {
            let cand = rem * 0.05 + 4.0;
            if cand < target {
                target = cand;
                self.braking = self.serving.is_none();
            }
            // twice as fast once it is emptied, or has nothing to be emptied of: new, or at the start of its loop
            if self.serving.is_some() && (self.emptied || self.arrivals == 0 || self.begun) {
                target += target;
            }
        }
        self.target = target;

        let acc = (target - self.speed) * if target > self.speed { 0.5 } else { 0.8 };
        self.speed += DELTA * acc;
        if self.speed < 0.0 {
            self.speed = 0.0;
        }
        let inc = (DELTA * self.speed) * 7.5;
        let from = self.dist;
        self.dist = (self.dist + inc).min(stop_at);
        // (a new train jumps back to its place)
        self.moved = (self.dist - from).max(0.0);
        self.unlisted &= self.dist == from;
        // distance 0.25·speed·7.5 and time 0.25 per step, average ×0.13333 = mean speed
        self.leg_sum += self.speed;
        self.leg_steps += 1;
        self.look_ahead(net, inc, stop_at);
        // (one the blocks hold exactly here goes on waiting)
        // The speed stays as it is: only turning round, leaving and the start of a car's loading take
        // it away, so with nothing of that it pulls up to its cargo with the speed it came in with.
        if self.dist >= self.limit && self.dist < self.block_limit {
            if let Some(turn) = self.serving {
                // pulled up to the next car
                self.state = TrainState::Stopped(turn + 1);
                return false;
            }
            self.arrivals += u32::from(!self.begun);
            self.arrived = true;
            self.serving = Some(TURN_TIME);
            self.state = TrainState::Stopped(1);
            return true;
        }
        false
    }

    /// The turn that limits the next step's speed (`sim_lookahead.rs`): the change of
    /// direction in this step of `inc`, raised halfway towards any larger one in the next four;
    /// next to nothing where the track 400 units on points much the same way as here.
    fn look_ahead(&mut self, net: &Network, inc: f32, stop_at: f32) {
        let at = (self.dist - self.engine.front).max(0.0);
        let (here, pitch) = self.sample(net, at);
        self.pitch = pitch;
        let mut curve = self.heading.map_or(0.0, |h| turn(h, here));
        self.heading = Some(here);
        let far = if self.dist < stop_at { turn(self.sample(net, at + 400.0).0, here) } else { 0.0 };
        let mut last = here;
        for k in 1..=4 {
            let h = self.sample(net, at + inc * k as f32).0;
            let change = turn(h, last);
            if change > curve {
                curve = (change + curve) * 0.5;
            }
            last = h;
        }
        curve *= self.mods[0];
        self.turning = if far < curve { curve * 0.008 + far } else { curve };
    }

    /// Ready to leave a stop: the next step departs.
    pub fn departing(&self) -> bool {
        self.serving.is_some() && self.state == TrainState::Stopped(1) && self.dist >= self.limit
    }

    /// Nothing is left to do at this stop, and it leaves as its next step begins. Where it halts at
    /// the next goes by its length now, so another engine before that step does not change it.
    pub fn done_here(&mut self, net: &Network) {
        self.part_loaded.clear();
        self.queued.clear();
        self.leaves = true;
        self.long = if self.at_annex(net) { 0.0 } else { self.length() };
    }

    /// On its way from one stop to the next: not standing at one, pulling up there or waiting there
    /// for the next loop's way to be free.
    pub fn under_way(&self) -> bool {
        self.state == TrainState::Running && self.serving.is_none() && !self.begun
    }

    /// Piece `p` was split at arc length `s` into `p` (first part) and `new`: patch the route in
    /// place. The halves are new curves of other lengths; the train stays as far along the one under its head.
    pub fn on_split(&mut self, net: &Network, p: PieceId, s: f32, new: PieceId) {
        let head = self.route_index(self.dist);
        let start = if head == 0 { 0.0 } else { self.bounds[head - 1] };
        let (mut into, long) = (self.dist - start, self.bounds[head] - start);
        let cut = self.route[head];
        let at_limit = self.dist >= self.limit;
        let mut head = head + self.route[..head].iter().filter(|r| r.0 == p).count();
        for old in std::iter::once(&mut self.route).chain(self.loop_plan.iter_mut().map(|x| &mut x.1)).chain(&mut self.loop_past) {
            let mut route = Vec::with_capacity(old.len() + 1);
            for &(q, fwd) in old.iter() {
                if q != p {
                    route.push((q, fwd));
                } else if fwd {
                    route.extend([(p, true), (new, true)]);
                } else {
                    route.extend([(new, false), (p, false)]);
                }
            }
            *old = route;
        }
        // a leg begins and ends on the platform's own half
        let on = |s: usize, r: &(PieceId, bool)| net.station_tracks(s).contains(&r.0);
        let n = self.stops.len();
        for (k, (next, r)) in self.loop_plan.iter_mut().enumerate() {
            let (from, to) = (self.stops[(*next + n - 1) % n], self.stops[*next % n]);
            if r.len() > 1 && !on(from, &r[0]) && on(from, &r[1]) {
                r.remove(0);
            }
            if r.len() > 1 && !on(to, &r[r.len() - 1]) && on(to, &r[r.len() - 2]) {
                let past = r.pop().zip(self.loop_past.get_mut(k));
                past.into_iter().for_each(|(half, past)| past.insert(0, half));
            }
        }
        if self.ran.contains(&p) {
            self.ran.push(new);
        }
        self.table.split(p, new);
        let len = |q: PieceId| net.pieces[q].curve.length;
        if cut.0 == p {
            let (first, second, s) = if cut.1 { (p, new, s) } else { (new, p, long - s) };
            into = if into <= s { into * len(first) / s.max(1.0) } else { len(first) + (into - s) * len(second) / (long - s).max(1.0) };
        }
        // (one that has turned keeps the track its cars still stand on)
        let lies = self.dist - self.length() < len(self.route[0].0);
        if self.turned && !lies && self.route.len() > 1 && !on(self.stations[1], &self.route[0]) && on(self.stations[1], &self.route[1]) {
            let off = len(self.route.remove(0).0);
            if head == 0 {
                into = (into - off).max(0.0);
            } else {
                head -= 1;
            }
        }
        self.measure(net);
        let start = if head == 0 { 0.0 } else { self.bounds[head - 1] };
        let at = start + into;
        if self.serving.is_some() || self.stays {
            self.limit += at - self.dist;
            self.dist = at;
        } else {
            self.dist = if at_limit { at.max(self.limit) } else { at }.min(self.total());
        }
    }

    /// Head for the next stop by the current shortest route (new track counts); stops
    /// that cannot be reached are skipped; with none reachable, reverse along the route.
    pub fn turn_around(&mut self, net: &Network) {
        self.speed = 0.0;
        self.strict = true;
        let here = self.stations[1];
        let i = self.at_stop(net);
        let found = match self.next.filter(|&n| self.turned && n < self.stops.len()) {
            // already on the next leg's way
            Some(n) => Some((n, self.route[i..].to_vec())),
            None => self.next_route(net),
        };
        let platform = self.route[i].0;
        if self.planned(platform).is_none() {
            let plan = self.plan_loop(net, self.leg, platform);
            self.set_plan(net, plan);
        }
        let mut past = None;
        if found.as_ref().is_some_and(|f| self.loop_plan.front().is_some_and(|p| p.0 == f.0)) {
            self.loop_plan.pop_front();
            past = self.loop_past.pop_front();
        } else {
            self.loop_plan.clear();
            self.loop_past.clear();
        }
        let Some((next, new)) = found else {
            let turned = std::mem::take(&mut self.turned);
            (self.serving, self.next, self.begun, self.emptied, self.stays) = (None, None, false, false, false);
            if turned {
                self.stations.swap(0, 1);
                self.lengthen(net);
                self.measure(net);
            } else {
                self.reverse(net);
            }
            return;
        };
        if self.leg == 0 {
            self.ran.clear();
        } else if !self.turned {
            self.leg_run(net);
        }
        // (one that has turned already stands on the whole of it)
        let new = if self.turned && self.next.is_some() { new } else { [&new[..], past.as_deref().unwrap_or_default()].concat() };
        // it turns now if it was to and had nothing to load
        let turns = self.turns_ahead(net);
        if new[0].1 != self.route[i].1 {
            self.flip(net, new, turns || self.leg == 0);
        } else {
            let new = match self.from_head(net, next, &new) {
                Some(way) => {
                    past = None;
                    way
                }
                None => new,
            };
            if turns {
                self.dist = self.mirrored(net);
            }
            self.run_on(i, new);
        }
        self.stations = [here, self.stops[next]];
        self.leg = next;
        (self.serving, self.turned, self.next, self.begun, self.emptied, self.stays) = (None, false, None, false, false, false);
        (self.lead, self.first_move) = (0.0, 0.0);
        self.ask_turn(net);
        if past.is_none() {
            self.lengthen(net);
        }
        self.measure(net);
        self.dist = self.dist.min(self.total());
    }

    /// Set how much of the train is done with when it reaches the annex ahead.
    pub fn set_lead(&mut self, net: &Network, lead: f32) {
        self.lead = lead;
        self.measure(net);
    }

    /// the original with the original: from the first
    /// piece ahead that is not `free` back to the train, at the first switch whose other branch
    /// is free, go that way and on to the stop by the shortest track (a passing loop, another
    /// platform).
    /// `None` when there is no switch before that piece, else whether it changed its way; the
    /// new platform's block has to be free too. Round a ring of track it goes once more while the
    /// way out of it is taken, but the next round is planned only on that one: the original adds one
    /// with every try, and the train has to run them all.
    pub fn try_reroute(&mut self, net: &Network, i: usize, free: impl Fn(PieceId) -> bool) -> Option<bool> {
        let k = (i + 1..=self.way_end(net)).find(|&k| !free(self.route[k].0))?;
        let ahead = self.ahead();
        let sure = !crate::ways::smart() && self.goes_on_from(net, self.route[self.way_end(net)].0, false);
        let goals = self.good_platforms(net, net.station_tracks(self.stops[ahead]).into_iter().filter(|&p| free(p)).collect(), sure);
        let mut tried = None;
        for j in (i + 1..=k).rev() {
            let Some(other) = net.other_branch(self.route[j - 1], self.route[j].0) else { continue };
            tried = Some(false);
            if !free(other.0) || self.route[i + 1..j].contains(&other) {
                continue;
            }
            let path = if goals.contains(&other.0) { Some(vec![other]) } else { net.nearest_found(&[other], &goals, !sure) };
            if let Some(path) = path {
                let stands = self.turned.then_some(self.limit);
                self.route.truncate(j);
                self.route.extend(path);
                // the later legs are planned anew too
                let mut plan = self.plan_loop(net, ahead, self.route[self.way_end(net)].0).unwrap_or_default();
                if ahead != self.leg {
                    plan.push_front((ahead, self.route[self.at_stop(net)..].to_vec()));
                }
                self.set_plan(net, Some(plan));
                self.replanned = self.turned;
                self.lengthen(net);
                self.measure(net);
                self.limit = stands.unwrap_or(self.limit);
                return Some(true);
            }
        }
        tried
    }

    /// More stops have come after those it had: the way ahead is planned anew from
    /// the piece after the one under its engine, to the nearest platform that is `free` and from
    /// which the new loop can be run. At a stop it stays on its platform, and what
    /// comes after that is new. False when none is free or the loop cannot be run from here: then it
    /// is a changed route.
    pub fn go_on(&mut self, net: &Network, free: impl Fn(PieceId) -> bool) -> bool {
        let (at, next) = (self.at_stop(net), self.beyond_engine(net));
        if self.serving.is_none() && !self.turned && next < at {
            let from = self.route[next];
            let goals = self.run_on_platforms(net, &net.station_tracks(self.stations[1]));
            let empty: Vec<_> = goals.iter().copied().filter(|&p| free(p)).collect();
            let way = if goals.contains(&from.0) { Some(vec![from]) } else { net.nearest(&[from], &empty) };
            let Some(way) = way else { return false };
            self.route.truncate(next);
            self.route.extend(way);
        } else if self.turned && self.next.is_some() {
            // (it goes on from the platform, as `runs_on_from` asks for the stop its way leads to)
            let old = self.next.take();
            if !self.runs_on_from(net, self.route[at].0) {
                self.next = old;
                return false;
            }
        } else if !self.runs_on_from(net, self.route[at].0) {
            return false;
        }
        let at = self.at_stop(net);
        let plan = self.plan_loop(net, self.leg, self.route[at].0);
        self.set_plan(net, plan);
        self.replanned = self.turned;
        if self.turned
            && let Some((next, way)) = self.loop_plan.front().cloned()
            && way[0].1 == self.route[at].1
        {
            let way = self.led(net, next, way);
            self.route.truncate(at);
            self.route.extend(way);
            self.next = Some(next);
        } else {
            self.lengthen(net);
        }
        self.measure(net);
        // (one that the end of the track held back may have more of it now)
        self.find_place_anew(net);
        true
    }

    /// A new route or another engine may have moved the place where a train at a stop stands. It goes
    /// there before the next car is unloaded, added or loaded, and before it turns.
    pub fn find_place_anew(&mut self, net: &Network) {
        if self.serving.is_some() && !self.turned && !self.at_annex(net) {
            let stop = self.stop_pos(net, self.at_stop(net), self.stations[1]);
            self.first_move = self.centred(stop, self.long) - self.dist;
        }
    }

    /// Its engine has changed after the step that brought it in and before any work at the stop. Only
    /// then it is found to have arrived, so when its halting place is another one by now, it goes there
    /// first and comes in with its next step.
    pub fn come_in_anew(&mut self, net: &Network) {
        // (one that begins its loop anew, or is new, has not moved)
        if !self.arrived || self.moved == 0.0 || self.serving.is_none() || self.stays {
            return;
        }
        let was = (self.limit, self.serving.take());
        self.measure(net);
        if self.limit == self.dist {
            (self.limit, self.serving) = was;
            return;
        }
        (self.arrived, self.state) = (false, TrainState::Running);
        self.arrivals -= u32::from(!self.begun);
    }

    /// Those of `tracks` the rest of the loop can be run from, or all when it cannot
    /// as it is (plans on to the end of the loop).
    /// With `sure` only by ways the original finds.
    fn good_platforms(&self, net: &Network, tracks: Vec<PieceId>, sure: bool) -> Vec<PieceId> {
        let good = |any: bool| tracks.iter().copied().filter(|&p| self.goes_on_from(net, p, any)).collect();
        if sure {
            return good(false);
        }
        let good: Vec<_> = good(true);
        if good.is_empty() && !self.loop_goes_on(net) { tracks } else { good }
    }

    /// The platforms of `stop`, the one ahead, that let it run on, or all of them when none does.
    fn platforms_to_run_on(&self, net: &Network, stop: usize) -> Vec<PieceId> {
        let tracks = net.station_tracks(stop);
        let good = self.run_on_platforms(net, &tracks);
        if good.is_empty() { tracks } else { good }
    }

    /// Those of `tracks` the loop can be run on from, by ways the original finds if there are any.
    fn run_on_platforms(&self, net: &Network, tracks: &[PieceId]) -> Vec<PieceId> {
        let by = |any: bool| tracks.iter().copied().filter(|&p| self.goes_on_from(net, p, any)).collect::<Vec<_>>();
        Some(by(false)).filter(|good| !good.is_empty()).unwrap_or_else(|| by(true))
    }

    /// The rest of the loop can be run from platform `at` of the stop its way leads to; where that
    /// is the first stop again, the loop after it.
    fn runs_on_from(&self, net: &Network, at: PieceId) -> bool {
        self.goes_on_from(net, at, true)
    }

    /// The same, by ways the original does not find too (`any`) or only by those it does.
    fn goes_on_from(&self, net: &Network, at: PieceId, any: bool) -> bool {
        let leg = self.ahead();
        if leg + 1 == self.stops.len() && self.stops[0] == self.stops[leg] {
            let mut rest = self.stops[1..].to_vec();
            if rest.last() != Some(&self.stops[0]) {
                rest.push(self.stops[0]);
            }
            rest.push(self.stops[1]);
            return net.plan_by(self.stops[0], at, &rest, &[], any).is_some();
        }
        self.plan_loop_by(net, leg, at, &[], any).is_some()
    }

    /// Index in the route of the piece at route distance `d`.
    pub fn route_index(&self, d: f32) -> usize {
        self.bounds.partition_point(|&b| b < d).min(self.route.len() - 1)
    }

    /// How far the head may go when the way is not free: the engine's origin 1.5
    /// engine lengths short of the first block ahead of piece `i` that is not free, or of the
    /// last block before it that is entered where two tracks join, so that the junction stays
    /// clear; with no such block, of the end of the route.
    pub fn held_at(&self, net: &Network, i: usize, blocks: &[usize], free: impl Fn(PieceId) -> bool) -> f32 {
        let mut block = blocks[self.route[i].0];
        let mut before_join = None;
        let mut end = self.total();
        for k in i + 1..self.route.len() {
            let at = self.route[k];
            if blocks[at.0] == block {
                continue;
            }
            if !free(at.0) {
                end = before_join.unwrap_or(self.bounds[k - 1]);
                break;
            }
            block = blocks[at.0];
            if net.joins(at) {
                before_join = Some(self.bounds[k - 1]);
            }
        }
        (end - 1.5 * self.loco_len() + self.engine.front).max(self.dist)
    }

    /// Whether the rest of the loop can be run from the platform it is at or heading for.
    pub fn loop_goes_on(&self, net: &Network) -> bool {
        self.runs_on_from(net, self.route[self.way_end(net)].0)
    }

    /// Its stops and their lists as the player gave them last, those that still wait too.
    pub fn ordered(&self) -> (&[usize], &[StopPlan]) {
        self.waiting.as_ref().map_or((&self.stops, &self.plan), |w| (&w.0, &w.1))
    }

    /// The stops its plan goes through: all of them and the first once more, and the second too when it was
    /// made anew at a stop.
    pub fn round(&self) -> Vec<usize> {
        let more = 1 + usize::from(self.replanned);
        self.stops.iter().cycle().take(self.stops.len() + more).copied().collect()
    }

    /// Stop `leg` can be reached from the piece after the one under its engine, either way, and the
    /// rest of the loop from there.
    pub fn reaches(&self, net: &Network, leg: usize) -> bool {
        let from = self.route[self.beyond_engine(net)].0;
        let goals: Vec<_> = net.station_tracks(self.stops[leg]).into_iter().filter(|&p| self.plan_loop(net, leg, p).is_some()).collect();
        goals.contains(&from) || net.search(&[(from, true), (from, false)], &goals).is_some()
    }

    /// The piece after the one under its engine, or the last one at the stop.
    fn beyond_engine(&self, net: &Network) -> usize {
        let next = self.route_index((self.dist - self.engine.front).max(0.0)) + 1;
        next.min(self.at_stop(net)).max(self.route_index(self.dist))
    }

    /// The next loop begins on the stops that waited for it: the train is
    /// set on the way of `new` like one just bought, only with its cars, and pulls up from there.
    pub fn begin_anew(&mut self, net: &Network, new: Train, plan: Vec<StopPlan>) {
        (self.stops, self.plan, self.waiting) = (new.stops, plan, None);
        (self.route, self.bounds, self.loop_plan, self.loop_past) = (new.route, new.bounds, new.loop_plan, new.loop_past);
        let (cars, felt) = (std::mem::take(&mut self.cars), (self.heading, self.turning, self.pitch));
        self.set_at_first_stop(net);
        (self.cars, (self.heading, self.turning, self.pitch)) = (cars, felt);
        (self.speed, self.new, self.stays, self.long, self.lead) = (0.0, false, false, 0.0, 0.0);
        (self.begun, self.arrived, self.state, self.replanned) = (true, true, TrainState::Stopped(1), false);
        self.find_first_move(net);
    }

    /// Its loop has not set out from the first stop yet.
    pub fn at_first_stop(&self) -> bool {
        self.leg == 0 && (self.arrivals == 0 || self.begun)
    }

    /// The train given the route of `new` at its first stop: it stands at once at the new one, as
    /// far past the stop point as it stood, though not past the end of a way shorter than that, and
    /// goes on with what it was doing (1.1). One that has turned but not come in again
    /// yet stands on the stop point: there may be no track behind it.
    pub fn starts_over(&self, net: &Network, new: Train) -> Train {
        let mut t = self.clone();
        let past = (self.dist - self.stop_pos(net, self.at_stop(net), self.stations[1])).max(0.0);
        (t.stations, t.stops, t.route, t.bounds, t.loop_plan) =
            ([new.stops[1], new.stops[0]], new.stops, new.route, new.bounds, new.loop_plan);
        t.loop_past = new.loop_past;
        (t.turned, t.next, t.turns) = (true, Some(1), Some(false));
        t.queued.clear();
        t.dist = (t.stop_pos(net, 0, t.stops[0]) + past).min(t.track_end());
        t.limit += t.dist - self.dist;
        t
    }

    /// Leave at once for platform `goal` of stop `leg` of a changed route, no slower
    /// for it, by the shortest way from the piece under it (whole pieces, wherever on
    /// it the train is), so the way it faces or the other way round. Already on that platform it
    /// runs the way the track was laid, and is put back when the stop point lies behind it. The engine turns
    /// on the spot, and the cars come to stand behind it on the way it had ahead; when that is too
    /// short or not `free`, they stay (there the original hides them), and the end becomes the head, with
    /// the way from there.
    /// `None` when no track leads there, else this train on its way and the length of that beyond
    /// this piece, by which the nearest stop is picked.
    pub fn headed_for(&self, net: &Network, leg: usize, goal: PieceId, free: impl Fn(PieceId) -> bool) -> Option<(Self, f32)> {
        let at = |d: f32| self.bounds.partition_point(|&b| b < d).min(self.route.len() - 1);
        let i = at(self.dist - self.engine.front);
        let (here, on) = self.route[i];
        let way = |(p, on): (PieceId, bool)| if p == goal { Some(vec![(p, on)]) } else { net.search(&[(p, on)], &[goal]) };
        let mut ways: Vec<(f32, bool)> = [false, true]
            .into_iter()
            .filter(|&back| here != goal || on != back)
            .filter_map(|back| Some((way((here, on != back))?[1..].iter().map(|r| net.pieces[r.0].curve.length).sum(), back)))
            .collect();
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        if here == goal {
            ways.push((0.0, false));
            // (one that plans its way turns when its place at the stop lies behind it: ours)
            if crate::ways::smart() {
                let (into, stop) = (self.dist - if i == 0 { 0.0 } else { self.bounds[i - 1] }, net.stop_on_way(self.stops[leg], here));
                let stop = if on { stop } else { net.pieces[here].curve.length - stop };
                ways.insert(0, (0.0, into > stop + self.length() * 0.5));
            }
        }
        let tail = (self.dist - self.length()).max(0.0);
        let first = self.bounds.partition_point(|&b| b <= tail).min(i);
        let start = if first == 0 { 0.0 } else { self.bounds[first - 1] };
        let turned = |from: usize, to: usize| self.route[from..=to].iter().rev().map(|&(p, fwd)| (p, !fwd)).collect::<Vec<_>>();
        // where its head and its end are once the engine has turned
        let nose = (self.dist - 2.0 * self.engine.front).max(0.0);
        let end = nose + self.length();
        let to = at(end).max(i);
        let room = end <= self.total() && self.route[at(nose)..=to].iter().all(|r| free(r.0));
        // (without room either way it turns there too, as with it, rather than find no way)
        let mut ways =
            ways.into_iter().flat_map(|(far, back)| [(far, back, room), (far, back, true)].into_iter().take(1 + (back && !room) as usize));
        let (route, dist, far) = ways.find_map(|(far, back, room)| {
            let (mut route, dist) = match (back, room) {
                (false, _) => (self.route[first..=i].to_vec(), self.dist - start),
                (true, true) => (turned(i, to), self.bounds[to] - nose),
                (true, false) => (turned(first, i), self.bounds[i] - tail),
            };
            let from = route.pop()?;
            // (nor away from the platform it is on)
            if here == goal && from.0 != goal {
                return None;
            }
            route.extend(way(from)?);
            Some((route, dist, far))
        })?;
        let mut t = self.clone();
        (t.route, t.dist, t.leg) = (route, dist, leg);
        t.stations = [self.stations[1], self.stops[leg]];
        (t.turned, t.next) = (false, None);
        // (the last leg of the loop has none after it yet)
        let plan = if leg == 0 { None } else { t.plan_loop(net, leg, goal) };
        t.set_plan(net, plan);
        t.replanned = false;
        // at a stop of the new route it goes on with its work there, with the list of cars that has
        // now, and waits as long as it was to
        let stays = self.serving.is_some() && self.stops[leg] == self.stations[1];
        // (a smarter rival makes that list anew: the one of its new route is empty)
        t.arrived |= stays && crate::ways::smart() && self.moved == 0.0;
        if !stays {
            (t.serving, t.begun, t.emptied, t.stays, t.lead, t.arrived) = (None, false, false, false, 0.0, false);
            (t.leaves, t.loading) = (false, None);
            t.queued.clear();
            t.part_loaded.clear();
            (t.leg_sum, t.leg_steps) = (0.0, 0);
            t.state = TrainState::Running;
        }
        // (this one leg is laid by itself: none of the track of the one after it is joined to it. On its
        // platform already it gets the track behind that instead, so as much room: ours lies ahead)
        if here == goal || crate::ways::smart() {
            t.lengthen(net)
        } else {
            t.lengthen_by(net, None)
        }
        if stays && self.at_annex(net) && t.route[t.at_stop(net)] == self.route[self.at_stop(net)] {
            t.measure(net);
            t.limit += t.dist - self.dist;
            return Some((t, far));
        }
        // (its place there may lie further on: the other way round, or with more track behind)
        let work = (std::mem::take(&mut t.serving), std::mem::take(&mut t.stays));
        t.measure(net);
        (t.serving, t.stays) = work;
        if stays && (t.dist - t.limit).abs() <= 0.01 {
            t.dist = t.limit;
        } else if t.dist > t.limit {
            t.put_back(net);
        }
        Some((t, far))
    }

    /// Past its place at the stop ahead it is put back there at once (as the next step does in the
    /// exe, and from 80 on it has no speed left), with the track behind the platform
    /// under its cars.
    fn put_back(&mut self, net: &Network) {
        let i = self.at_stop(net);
        if i == 0 {
            let mut behind = vec![(self.route[0].0, !self.route[0].1)];
            lead_past(net, &mut behind, self.stations[1]);
            self.route.splice(0..1, behind.into_iter().rev().map(|(p, fwd)| (p, !fwd)));
        }
        if self.dist - self.limit >= 80.0 {
            self.speed = 0.0;
        }
        self.dist = 0.0;
        self.measure(net);
        self.dist = self.limit;
    }

    /// Stuck for long, or old enough for its owner's review: over 5 years every 2 years, over 12 every
    /// year. A new engine does not reset `reviewed`; one reviewed at a greater age is due at once.
    pub fn review_due(&self, month: u32) -> bool {
        let age = self.counter / month;
        let since = age.wrapping_sub(self.reviewed);
        self.stuck >= STUCK_TICKS || if age > 144 { since >= 12 } else { age > 60 && since >= 24 }
    }

    /// After `net.remove_piece(removed)` moved piece `moved` into its slot: renumber the
    /// route and, when the removed piece still lay ahead, re-plan from the piece under the head to
    /// the destination (since 1.1 not for one already passed), also when
    /// only a later leg had it: from the next piece on, to the nearest platform that is `free`, or
    /// with none of those to the nearest of all. False when there is no way.
    pub fn after_removal(&mut self, net: &Network, removed: PieceId, moved: PieceId, free: impl Fn(PieceId) -> bool) -> bool {
        let renum = |q: PieceId| Network::renumber(q, removed, moved);
        self.table.renumber(removed, moved);
        self.ran.retain(|&q| q != removed);
        self.ran.iter_mut().for_each(|q| *q = renum(*q));
        let later = self.loop_plan.iter().map(|x| &x.1).chain(&self.loop_past).any(|x| x.iter().any(|r| r.0 == removed));
        if later {
            self.loop_plan.clear();
            self.loop_past.clear();
        }
        for r in self.loop_plan.iter_mut().map(|x| &mut x.1).chain(&mut self.loop_past).flatten() {
            r.0 = renum(r.0);
        }
        if !later && !self.route.iter().any(|r| r.0 == removed) {
            for r in &mut self.route {
                r.0 = renum(r.0);
            }
            return true;
        }
        let i = self.bounds.partition_point(|&b| b < self.dist).min(self.route.len() - 1);
        if self.route[i].0 == removed {
            return false;
        }
        let cur = (renum(self.route[i].0), self.route[i].1);
        // the track under the cars stays in the route, and a platform it has run past with its head
        let tail = self.dist - self.length();
        let mut first = self.bounds.partition_point(|&b| b <= tail).min(i);
        let goals = net.station_tracks(self.stations[1]);
        let at = |r: &(PieceId, bool)| r.0 != removed && goals.contains(&renum(r.0));
        // (the next leg's track past the platform is joined on anew)
        if !self.turned
            && let Some(k) = self.route.iter().rposition(at)
        {
            self.route.truncate(k.max(i) + 1);
        }
        let platform = if self.turned { self.route.iter().position(at) } else { self.route.iter().rposition(at) }.filter(|&k| k <= i);
        if let Some(k) = platform {
            first = first.min(k);
        }
        while let Some(k) = (first..i).find(|&k| self.route[k].0 == removed) {
            first = k + 1;
        }
        let offset = if first == 0 { 0.0 } else { self.bounds[first - 1] };
        let mut kept: Vec<_> = self.route[first..i].iter().map(|r| (renum(r.0), r.1)).collect();
        let past = !self.turned && platform.is_some_and(|k| k >= first);
        // a train that has turned at its stop already faces the next one
        let stop = self.next.filter(|&n| self.turned && n < self.stops.len()).map_or(self.stations[1], |n| self.stops[n]);
        let gone = self.route[i..].iter().any(|r| r.0 == removed);
        let path = if past || !gone && !later {
            self.route[i..].iter().map(|r| (renum(r.0), r.1)).collect()
        } else {
            let next = (self.route_index((self.dist - self.engine.front).max(0.0)) + 1).min(self.route.len() - 1).max(i);
            let next = if self.route[i..=next].iter().any(|r| r.0 == removed) { i } else { next };
            let mut path: Vec<_> = self.route[i..=next].iter().map(|r| (renum(r.0), r.1)).collect();
            let all = self.platforms_to_run_on(net, stop);
            let empty: Vec<_> = all.iter().copied().filter(|&p| free(p)).collect();
            let from = path.pop().unwrap_or(cur);
            if all.contains(&from.0) {
                path.push(from);
            } else if let Some(p) = net.nearest(&[from], &empty).or_else(|| net.nearest(&[from], &all)) {
                path.extend(p);
            } else if gone {
                return false;
            } else {
                path = self.route[i..].iter().map(|r| (renum(r.0), r.1)).collect();
            }
            path
        };
        kept.extend(path);
        self.route = kept;
        self.dist -= offset;
        self.limit -= offset;
        // at a stop the next leg is the one that looks for a free platform
        if later && past && self.serving.is_some() && self.leg != 0 {
            let to = net.station_tracks(self.stops[(self.leg + 1) % self.stops.len()]);
            let taken: Vec<_> = to.into_iter().filter(|&p| !free(p)).collect();
            let at = self.route[self.at_stop(net)].0;
            let plan = self.plan_loop_past(net, self.leg, at, &taken).or_else(|| self.plan_loop(net, self.leg, at));
            self.set_plan(net, plan);
        }
        self.lengthen(net);
        self.measure(net);
        true
    }

    /// Reverse along the same route back to the other station.
    fn reverse(&mut self, net: &Network) {
        let total = self.total();
        self.route.reverse();
        for r in &mut self.route {
            r.1 = !r.1;
        }
        self.stations.swap(0, 1);
        self.lengthen(net);
        self.measure(net);
        self.dist = (total - self.dist + self.length()).min(self.limit);
        self.heading = None;
        self.turning = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customize_colour_conversion() {
        for (hsv, rgb) in [
            ([0, 255, 255], [255, 0, 0]),
            ([60, 255, 255], [255, 255, 0]),
            ([120, 255, 255], [0, 255, 0]),
            ([240, 255, 255], [0, 0, 255]),
            ([300, 255, 128], [128, 0, 128]),
            ([77, 0, 90], [90; 3]),
        ] {
            assert_eq!(hsv_to_rgb(hsv), rgb);
        }
        // opening the screen on an engine's colour and touching nothing must not shift it visibly
        for c in [[38, 117, 79], [45, 146, 216], [34, 34, 178], [26, 131, 8], [255, 255, 255], [0, 0, 0]] {
            let back = hsv_to_rgb(rgb_to_hsv(c));
            assert!((0..3).all(|k| back[k].abs_diff(c[k]) <= 2), "{c:?} -> {back:?}");
        }
    }

    /// A balloon loop with two platforms where it closes: the one on the loop, and a dead end off
    /// it that is nearer for a train coming the long way round. The way back from the dead end
    /// runs along track that is nearer from home by its other end, so the original does not find
    /// it, and a detour leads to the platform on the loop.
    #[test]
    fn a_detour_ends_where_the_original_finds_a_way_back() {
        use crate::network::{Curve, Network, Serves, Station};
        use std::f32::consts::{FRAC_PI_2, PI};
        let mut net = Network::default();
        let ends: [([f32; 3], f32); 9] = [
            ([-1000.0, 0.0, 0.0], 0.0),
            ([0.0, 0.0, 0.0], 0.0),
            ([600.0, -200.0, 0.0], 0.0),
            ([1600.0, -200.0, 0.0], 0.0),
            ([2600.0, 300.0, 0.0], FRAC_PI_2),
            ([700.0, 300.0, 0.0], 0.0),
            ([2000.0, 2000.0, 0.0], 0.0),
            ([2600.0, 1400.0, 0.0], -FRAC_PI_2),
            ([3800.0, -100.0, 0.0], 0.0),
        ];
        let nodes = ends.map(|(p, h)| net.add_node(p, h));
        let mut lay = |a: usize, b: usize, turned: [f32; 2]| {
            let ((p, h), (q, k)) = (ends[a], ends[b]);
            net.add_piece(nodes[a], nodes[b], Curve::new(p, h + turned[0], q, k + turned[1]).unwrap())
        };
        let home = lay(0, 1, [0.0; 2]);
        let short = lay(1, 2, [0.0; 2]);
        let on_loop = lay(2, 3, [0.0; 2]);
        lay(3, 4, [0.0; 2]);
        let long = lay(1, 5, [0.0; 2]);
        lay(5, 6, [0.0; 2]);
        lay(6, 7, [0.0; 2]);
        lay(7, 4, [0.0, PI]);
        let dead_end = lay(4, 8, [PI, 0.0]);
        for (piece, extra) in [(home, vec![]), (on_loop, vec![dead_end])] {
            net.stations.push(Station { extra, ..Station::new("", piece, Serves::City(0)) });
        }
        let to = |goal: usize| net.search(&[(long, true)], &[goal]).unwrap();
        assert!(net.nearest(&[(long, true)], &[on_loop, dead_end]) == Some(to(dead_end)));
        let back = net.search(&[(dead_end, true), (dead_end, false)], &[home]).unwrap();
        assert!(back.iter().any(|r| r.0 == long) && !net.finds(&back) && net.finds(&to(on_loop)) && net.finds(&to(dead_end)));
        assert!(net.plan_known(1, dead_end, &[0, 1], &[]).is_none() && net.plan_stops(1, dead_end, &[0, 1], &[]).is_some());
        let mut t = Train::new(&net, grasshopper(), &[0, 1], &[], &[]).unwrap();
        assert!(t.route().iter().any(|r| r.0 == short));
        assert_eq!(t.try_reroute(&net, 0, |p| p != short), Some(true));
        assert!(t.route().iter().any(|r| r.0 == long));
        assert_eq!(t.route()[t.way_end(&net)].0, on_loop);
    }

    /// Track of the leg after it is joined to a leg that goes on the same way, past the switch
    /// behind the platform. A leg laid anew because the route changed on the way gets none.
    #[test]
    fn a_leg_laid_on_the_way_ends_at_its_platform() {
        use crate::network::{Curve, Network, Serves, Station};
        let mut net = Network::default();
        let ends = [[0.0, 0.0], [1000.0, 0.0], [3000.0, 0.0], [4000.0, 0.0], [5500.0, 200.0], [6500.0, 200.0], [5500.0, -200.0]];
        let nodes = ends.map(|p| net.add_node([p[0], p[1], 0.0], 0.0));
        let mut lay = |a: usize, b: usize| {
            let at = |k: usize| [ends[k][0], ends[k][1], 0.0];
            net.add_piece(nodes[a], nodes[b], Curve::new(at(a), 0.0, at(b), 0.0).unwrap())
        };
        let (first, line, second, on, third) = (lay(0, 1), lay(1, 2), lay(2, 3), lay(3, 4), lay(4, 5));
        lay(3, 6);
        for piece in [first, second, third] {
            net.stations.push(Station::new("", piece, Serves::City(0)));
        }
        let t = Train::new(&net, grasshopper(), &[0, 1, 2], &[], &[]).unwrap();
        let way = |t: &Train| t.route().iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(way(&t), [first, line, second, on, third]);
        let (t, _) = t.headed_for(&net, 1, second, |_| true).unwrap();
        assert_eq!(way(&t), [first, line, second]);
    }

    fn grasshopper() -> Engine {
        Engine {
            wear: 1.0,
            icon: None,
            name: "Grasshopper".into(),
            title: String::new(),
            year: 1830,
            max_speed: 3.0,
            speed0: 4.0,
            power: 2.0,
            cost: 20000,
            maintenance: 500,
            kfm: String::new(),
            dummies: String::new(),
            tender: None,
            car: String::new(),
            len: 0.0,
            loco_len: 0.0,
            tender_back: 0.0,
            car_backs: Vec::new(),
            car_lens: Vec::new(),
            front: 0.0,
            passengers_and_mail_only: false,
            image: None,
            manufacturer: String::new(),
            color: [255; 3],
            run_length: 0.0,
            engineer: false,
        }
    }

    fn straight_line() -> Network {
        use crate::network::{Curve, Serves, Station};
        let mut net = Network::default();
        let nodes = [0.0, 1000.0, 5000.0, 6000.0].map(|x| net.add_node([x, 0.0, 0.0], 0.0));
        for w in nodes.windows(2) {
            let (a, b) = (net.nodes[w[0]].pos, net.nodes[w[1]].pos);
            net.add_piece(w[0], w[1], Curve::new(a, 0.0, b, 0.0).unwrap());
        }
        net.stations = vec![Station::new("", 0, Serves::City(0)), Station::new("", 2, Serves::City(1))];
        net
    }

    fn steel_game() -> crate::game::Game {
        use crate::world::{CarType, Good, World};
        let engine = Engine {
            name: "F3".into(),
            kfm: "EMD_F3_A.kfm".into(),
            year: 1935,
            car: "_v2".into(),
            car_lens: vec![211.25, 211.5, 211.0],
            car_backs: vec![-107.0, -108.0, -105.0],
            ..grasshopper()
        };
        let mut world = World { engines: vec![engine], turns_per_month: smr_sim::MONTH_TICKS, ..Default::default() };
        for (name, class, model) in [("Mail", 0, "Mail_Car"), ("Passengers", 1, "Passenger_Car"), ("Coal", 4, "Coal_Car")] {
            let good = world.goods.len();
            world.goods.push(Good {
                name: name.into(),
                class,
                min_price: 1.0,
                max_price: 2.0,
                color: [0; 3],
                titles: Default::default(),
                pictures: Default::default(),
                place: good,
                before: good,
            });
            world.car_types.push(CarType {
                name: model.into(),
                good,
                kfm: format!("{model}.kfm"),
                dummies: String::new(),
                run_length: 1.0,
            });
        }
        let mut game = crate::game::Game::new(world);
        game.net = straight_line();
        game.calendar.year = 1935;
        game
    }

    #[test]
    fn steel_cars_need_both_years_and_a_matching_engine_and_car() {
        let mut game = steel_game();
        let mut e = game.world.engines[0].clone();
        for model in ["EMD_F3_A.kfm", "emd_gp38_2.KFM", "4_8_4_GS_2.kfm"] {
            e.kfm = model.into();
            for good in [0, 1] {
                assert_eq!(game.new_car(&e, good).body.unwrap().style, "_steel");
            }
            assert_eq!(game.new_car(&e, 2), e.new_car(2));
        }
        game.rules.any_year = true;
        game.rules.long_passenger_cars = true;
        for year in [1880, 1934] {
            game.calendar.year = year;
            assert_eq!(game.new_car(&e, 0), e.new_car(0));
        }
        game.calendar.year = 1950;
        for other in [
            Engine { year: 1934, ..e.clone() },
            Engine { kfm: "P5a.kfm".into(), ..e.clone() },
            Engine { kfm: "TGV.kfm".into(), ..e.clone() },
            Engine { car: "_v1".into(), ..e.clone() },
            Engine { car: "_local".into(), ..e.clone() },
        ] {
            assert_eq!(game.new_car(&other, 1), other.new_car(1));
        }
        game.world.car_types[1].kfm = "Coach.kfm".into();
        assert_eq!(game.new_car(&e, 1), e.new_car(1));
        assert_eq!(game.new_car(&e, 2), e.new_car(2));
    }

    #[test]
    fn platform_lengths_use_the_cars_kept_at_each_stop() {
        let mut game = steel_game();
        let e = &game.world.engines[0];
        game.rules.long_passenger_cars = true;
        let long = game.new_car(e, 1);
        game.rules.long_passenger_cars = false;
        let short = game.new_car(e, 1);
        let mut t = Train::with_cars(&game.net, e.clone(), &[0, 1], vec![long, short], &[]).unwrap();
        t.plan = [2, 1].map(|count| StopPlan { cars: vec![1; count], wait_full: false }).into();
        let mut after = game.length_after(&t);
        assert_eq!(after(0), t.length());
        assert_eq!(after(1), t.engine_len() + 211.5);
        assert_eq!(after(0), t.engine_len() + 423.0);
    }

    #[test]
    fn steel_cars_keep_their_length_until_an_engine_change() {
        let mut game = steel_game();
        let e = &game.world.engines[0];
        game.rules.any_year = true;
        game.calendar.year = 1880;
        let old = game.new_car(e, 0);
        game.calendar.year = 1935;
        let mut mail = game.new_car(e, 0);
        mail.amount = 0.5;
        game.rules.long_passenger_cars = true;
        let passenger = game.new_car(e, 1);
        let coal = Engine { car: "_v1".into(), ..e.clone() }.new_car(2);
        let t = Train::with_cars(&game.net, e.clone(), &[0, 1], vec![mail, passenger, old, coal.clone()], &[]).unwrap();
        assert_eq!((t.car_len(&t.cars[0]), t.car_back(&t.cars[0])), (211.25, -107.0));
        assert_eq!((t.car_len(&t.cars[1]), t.car_back(&t.cars[1])), (300.0, -150.0));
        assert_eq!(t.length(), t.engine_len() + 933.5);
        assert_eq!(t.long, t.length());
        game.trains.push(t);
        game.calendar.year = 1960;
        let path = std::path::PathBuf::from(format!("steel-{}.json", std::process::id()));
        game.save_game(&path).unwrap();
        let mut loaded = crate::game::Game::load_game(game.world.clone(), &path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(loaded.trains[0].cars, game.trains[0].cars);
        assert_eq!(loaded.trains[0].cars[2].body.as_ref().unwrap().style, "_v2");
        assert!(loaded.rules.long_passenger_cars);
        loaded.players[0].cash = 100_000;
        loaded.upgrade_train(0, 0).unwrap();
        let t = &loaded.trains[0];
        assert_eq!(t.length(), t.engine_len() + 1111.0);
        assert_eq!(t.cars[2].body.as_ref().unwrap().style, "_steel");
        assert_eq!(t.cars[0].amount, 0.5);
        assert_eq!(t.cars[3], coal);
        loaded.world.engines[0].car = "_TGV".into();
        loaded.upgrade_train(0, 0).unwrap();
        let t = &loaded.trains[0];
        assert!(t.cars[..3].iter().all(|c| c.body.as_ref().unwrap().style == "_TGV"));
        assert_eq!(t.cars[3], coal);
    }

    /// Standing with its head near the end of the track it gets an engine with a longer nose:
    /// neither the head nor the place it halts at goes past that end.
    #[test]
    fn a_new_engine_with_a_long_nose_stays_on_the_track() {
        let net = straight_line();
        let mut t = Train::new(&net, grasshopper(), &[0, 1], &[], &[]).unwrap();
        let end = t.total();
        t.serving = Some(TURN_TIME);
        (t.dist, t.limit) = (end - 50.0, end - 50.0);
        t.set_engine(Engine { front: 54.0, ..grasshopper() });
        assert_eq!((t.dist, t.limit), (end, end));
        // a shorter one moves both back
        t.set_engine(Engine { front: 24.0, ..grasshopper() });
        assert_eq!((t.dist, t.limit), (end - 30.0, end - 30.0));
    }

    /// A station by the very end of its track (one cut beside it): the train halts short of the station,
    /// as at any other end of track.
    #[test]
    fn a_train_halts_short_of_a_station_at_the_end_of_the_track() {
        use crate::network::{Curve, Serves, Stand, Station};
        let mut net = Network::default();
        let nodes = [0.0, 1000.0, 5000.0, 6000.0].map(|x| net.add_node([x, 0.0, 0.0], 0.0));
        for w in nodes.windows(2) {
            let (a, b) = (net.nodes[w[0]].pos, net.nodes[w[1]].pos);
            net.add_piece(w[0], w[1], Curve::new(a, 0.0, b, 0.0).unwrap());
        }
        net.stations = vec![Station::new("", 0, Serves::City(0)), Station::new("", 2, Serves::City(1))];
        net.stations[1].stands = vec![Stand { piece: 2, t: 1.0, at: [6000.0, 0.0, 0.0] }];
        let mut t = Train::new(&net, grasshopper(), &[0, 1], &[], &[]).unwrap();
        for _ in 0..3000 {
            t.step(&net);
            if t.dist > 3000.0 && t.state != TrainState::Running {
                break;
            }
        }
        assert!(t.state != TrainState::Running);
        assert!((t.total() - 50.0 - t.dist).abs() < 1.0, "{} of {}", t.dist, t.total());
    }

    #[test]
    fn grasshopper_tops_out_at_30() {
        // min(20*Speed0, 10*MaxSpeed) = min(80, 30)
        assert_eq!(engine_speed(&grasshopper(), 0, 0.0), 30.0);
    }

    #[test]
    fn curve_limits_follow_thresholds() {
        assert_eq!(curve_limit(0.0), 200.0);
        assert_eq!(curve_limit(7.0f32.to_radians()), 10.0);
        assert_eq!(curve_limit(1.6f32.to_radians()), 80.0);
    }

    fn two_stop_train(wait_full: bool) -> Train {
        use crate::network::{Curve, Serves, Station};
        let mut net = Network::default();
        let nodes = [0.0, 1000.0, 5000.0, 6000.0].map(|x| net.add_node([x, 0.0, 0.0], 0.0));
        for w in nodes.windows(2) {
            let (a, b) = (net.nodes[w[0]].pos, net.nodes[w[1]].pos);
            net.add_piece(w[0], w[1], Curve::new(a, 0.0, b, 0.0).unwrap());
        }
        net.stations = vec![Station::new("", 0, Serves::City(0)), Station::new("", 2, Serves::City(1))];
        let mut t = Train::new(&net, grasshopper(), &[0, 1], &[0, 1], &[]).unwrap();
        t.plan = vec![StopPlan { cars: vec![0], wait_full: false }, StopPlan { cars: vec![0, 1], wait_full }];
        t.serving = Some(TURN_TIME);
        t
    }

    #[test]
    fn old_save_keeps_two_trains_queue_order_at_a_station() {
        let mut first = serde_json::to_value(two_stop_train(true)).unwrap();
        let mut second = serde_json::to_value(two_stop_train(false)).unwrap();
        for (v, req) in [(&mut first, serde_json::json!([1, 12])), (&mut second, serde_json::json!([0, 7]))] {
            let obj = v.as_object_mut().unwrap();
            obj.remove("queued");
            obj.insert("request".into(), req);
        }
        let text = serde_json::to_string(&[first, second]).unwrap();
        let trains: Vec<Train> = serde_json::from_str(&text).unwrap();
        assert_eq!(trains[0].queued, [Queued { car: 1, place: 12, full: true }]);
        assert_eq!(trains[1].queued, [Queued { car: 0, place: 7, full: false }]);
        // order at the station follows the old place numbers
        let mut line: Vec<_> = trains
            .iter()
            .enumerate()
            .flat_map(|(i, t)| t.queued.iter().map(move |q| (t.owner, t.stations[1], q.place, i, q.car)))
            .collect();
        line.sort_unstable();
        assert_eq!(line, [(0, 1, 7, 1, 0), (0, 1, 12, 0, 1)]);
        // new saves write `queued`, not `request`
        let saved = serde_json::to_string(&trains).unwrap();
        assert!(saved.contains("\"queued\"") && !saved.contains("\"request\""));
    }

    #[test]
    fn save_without_queue_fields_loads() {
        let mut v = serde_json::to_value(two_stop_train(true)).unwrap();
        v.as_object_mut().unwrap().remove("queued");
        v.as_object_mut().unwrap().remove("request");
        let text = serde_json::to_string(&v).unwrap();
        let t: Train = serde_json::from_str(&text).unwrap();
        assert!(t.queued.is_empty());
        // null request from 0.1.4 also loads empty
        v.as_object_mut().unwrap().insert("request".into(), serde_json::Value::Null);
        let t: Train = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert!(t.queued.is_empty());
    }

    #[test]
    fn new_save_queue_loads_unchanged() {
        let mut t = two_stop_train(false);
        let queued = vec![Queued { car: 1, place: 4, full: true }, Queued { car: 0, place: 9, full: false }];
        t.queued = queued.clone();
        let text = serde_json::to_string(&t).unwrap();
        assert!(!text.contains("\"request\""));
        let loaded: Train = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded.queued, queued);
    }
}
