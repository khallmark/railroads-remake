//! Sounds of trains: the engine's loop by its speed, pulling out and braking, wheels over the
//! rail joints, squeals in curves. They are heard only from trains on the screen, and stand still
//! while the game does. So do those the animations start, and the conductor's shout.

use crate::sound::{Ears, Playing, Sfx, tick_loose};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::structures::Kind;
use smr_game::train::{Train, TrainState};
use std::collections::HashMap;
use std::path::Path;

/// Seconds a train's sounds take to die away when it leaves the screen.
const LEAVE: f32 = 0.5;
/// How far away the sounds of animations are heard at all (`fCameraFalloffMaxDistance`).
const MARKED_REACH: f32 = 5000.0;

/// Sounds of an engine (RRT_Trains.xml).
#[derive(Clone, Debug, Default)]
struct EngineSounds {
    start: Option<String>,
    stop: Option<String>,
    /// Loops from standing to the engine's top speed, in equal steps.
    speeds: Vec<String>,
    /// Hz added at the top of each step.
    pitch: f32,
    /// Seconds from the start sound to a loop and between loops.
    start_fade: f32,
    speed_fade: f32,
    /// Share of the start sound to wait for before the first loop.
    wait: f32,
    /// Wheels on the ground and on a bridge.
    clack: [String; 2],
    /// Squeals in slight, average and sharp curves.
    squeal: [String; 3],
}

/// The step of `count` for a speed (of the engine's top speed `max`) and how far into it.
fn gear(speed: f32, max: f32, count: usize) -> (usize, f32) {
    let wide = max.max(1.0) / count.max(1) as f32;
    let k = ((speed / wide).max(0.0) as usize).min(count.max(1) - 1);
    (k, (speed - k as f32 * wide) / wide)
}

/// Rail joints under one axle: every `ClackOffset`, and the same ones `SecondClackOffset` on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Joints {
    next: f32,
    other: f32,
}

impl Joints {
    fn from(at: f32, gap: f32, second: f32) -> Self {
        let next = ((at + gap) / gap).floor() * gap;
        Self { next, other: next + second }
    }

    /// The joint passed by now; at most one a call.
    fn passed(&mut self, at: f32, gap: f32) -> Option<f32> {
        if at < self.next {
            return None;
        }
        let hit = self.next;
        (self.next, self.other) = (self.other, hit + gap);
        Some(hit)
    }
}

/// Which squeal a turn of so many degrees in one step gives: slight, average or sharp; none
/// where it is straight, nor where the train turns round.
fn squeal(degrees: f32) -> Option<usize> {
    match degrees {
        d if d > 40.0 || d <= 4.0 => None,
        d if d > 9.0 => Some(2),
        d if d > 7.0 => Some(1),
        _ => Some(0),
    }
}

/// What one train is heard doing.
#[derive(Default)]
struct Heard {
    /// Which one it is (`Train::id`).
    id: usize,
    /// Its people were called in, and it has not braked in view since.
    called: bool,
    /// Under way, braking.
    was: [bool; 2],
    known: bool,
    seen: bool,
    /// Between pulling out and braking the loops play.
    loops: bool,
    start: Option<Playing>,
    stop: Option<Playing>,
    engine: Option<Playing>,
    step: Option<usize>,
    joints: Vec<Joints>,
    /// Distance of the next squeal (0 = none due), and those the wagons will reach.
    squeal: f32,
    squeals: Vec<Option<(f32, usize)>>,
}

impl Heard {
    fn hush(&mut self, loose: &mut Vec<Playing>) {
        for p in [self.start.take(), self.stop.take(), self.engine.take()].into_iter().flatten() {
            p.leave(LEAVE, loose);
        }
        self.step = None;
    }
}

#[derive(Default)]
pub struct TrainSounds {
    engines: HashMap<String, EngineSounds>,
    car_clack: [String; 2],
    /// Type of a bridge → how an engine's wheels sound on it.
    bridges: HashMap<String, String>,
    /// `ClackOffset`, `SecondClackOffset`; slight, average and sharp squeals.
    joints: [f32; 2],
    squeals: [f32; 3],
    /// `fVolumeScale` of RRT_Tunnels.xml.
    tunnel: f32,
    trains: Vec<Heard>,
    /// Sounds left to themselves: wheels, squeals, those dying away.
    loose: Vec<Playing>,
}

/// Distances of the vehicles' origins behind the engine's (tender first).
fn behind(t: &Train) -> Vec<f32> {
    let e = &t.engine;
    let tender = e.len - e.loco_len;
    let tender = (e.loco_len > 0.0 && tender > 1.0).then_some((tender, e.tender_back));
    let cars = t.cars.iter().map(|c| (t.car_len(c), t.car_back(c)));
    let mut back = if e.loco_len > 0.0 { e.loco_len - e.front } else { e.len * 0.5 };
    tender
        .into_iter()
        .chain(cars)
        .map(|(len, own)| {
            let own = if own < 0.0 { -own } else { len * 0.5 };
            let origin = back + len - own;
            back = origin + own;
            origin
        })
        .collect()
}

impl TrainSounds {
    pub fn new(install: &Path) -> Self {
        let xml = |name: &str| smr_game::lists::tree(install, name).ok();
        let mut it = Self { joints: [160.0, 170.0], squeals: [350.0, 250.0, 150.0], tunnel: 1.0, ..Default::default() };
        let number = |s: Option<&str>| s.and_then(|v| v.trim_end_matches('f').parse::<f32>().ok());
        if let Some(x) = xml("RRT_Trains.xml") {
            let own = |name: &str| {
                let mut all = Vec::new();
                x.descendants(name, &mut all);
                number(all.first().map(|n| n.text.trim()))
            };
            for (field, name) in it.joints.iter_mut().zip(["ClackOffset", "SecondClackOffset"]) {
                *field = own(name).filter(|v| *v > 0.0).unwrap_or(*field);
            }
            for (field, name) in it.squeals.iter_mut().zip(["SlightSquealOffset", "AverageSquealOffset", "SharpSquealOffset"]) {
                *field = own(name).filter(|v| *v > 0.0).unwrap_or(*field);
            }
            for n in x.named("Train") {
                let text = |k: &str| n.value(k).unwrap_or("").to_string();
                let some = |k: &str| Some(text(k)).filter(|s| !s.is_empty());
                let sounds = EngineSounds {
                    start: some("szStartSound"),
                    stop: some("szStopSound"),
                    speeds: n
                        .child("SpeedSounds")
                        .map(|s| s.named("szSpeed").map(|v| v.text.trim().to_string()).collect())
                        .unwrap_or_default(),
                    pitch: number(n.value("iPitchChange")).unwrap_or(0.0),
                    start_fade: number(n.value("fStartSoundCrossFade")).unwrap_or(0.0),
                    speed_fade: number(n.value("fSpeedCrossFade")).unwrap_or(0.0),
                    wait: number(n.value("fSpeedStartWait")).unwrap_or(0.25),
                    clack: [text("szGroundClackSound"), text("szBridgeClackSound")],
                    squeal: [text("szSlightAngleSqueal"), text("szAverageAngleSqueal"), text("szSharpAngleSqueal")],
                };
                it.engines.insert(smr_game::world::engine_id(n.value("szName").unwrap_or("")), sounds);
            }
        }
        if let Some(x) = xml("RRT_TrainCars.xml") {
            // every wagon and tender has the same two
            let first = |name: &str| {
                let mut all = Vec::new();
                x.descendants(name, &mut all);
                all.first().map(|n| n.text.trim().to_string()).unwrap_or_default()
            };
            it.car_clack = [first("szGroundClackSound"), first("szBridgeClackSound")];
        }
        if let Some(x) = xml("RRT_Bridges.xml") {
            for b in x.named("Bridge") {
                let clack = match b.value("szType") {
                    Some("Masonry") => "szStoneBridgeClack",
                    Some("Wood") => "szWoodBridgeClack",
                    _ => "szMetalBridgeClack",
                };
                if let (Some(name), Some(clack)) = (b.value("szName"), x.value(clack)) {
                    it.bridges.insert(name.to_string(), clack.to_string());
                }
            }
        }
        if let Some(x) = xml("RRT_Tunnels.xml") {
            let mut all = Vec::new();
            x.descendants("fVolumeScale", &mut all);
            it.tunnel = number(all.first().map(|n| n.text.trim())).unwrap_or(1.0);
        }
        it
    }

    /// Every script a train may play.
    pub fn scripts(&self) -> Vec<String> {
        let own = self.engines.values().flat_map(|e| e.start.iter().chain(&e.stop).chain(&e.speeds).chain(&e.clack).chain(&e.squeal));
        let mut all: Vec<String> = own.chain(&self.car_clack).chain(self.bridges.values()).filter(|s| !s.is_empty()).cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    /// A sound that an animation started at `at`.
    pub fn call(&mut self, sfx: &Sfx, script: &str, at: Vec3, ears: &Ears) {
        if at.distance(ears.at) < MARKED_REACH {
            self.loose.extend(Playing::once(sfx, script, at));
        }
    }

    /// Once a frame; `view`: the camera's view and projection.
    pub fn tick(&mut self, sfx: &Sfx, game: &Game, view: Mat4, ears: &Ears, dt: f32) {
        // trains come and go in the list
        if !self.trains.iter().map(|h| h.id).eq(game.trains.iter().map(|t| t.id)) {
            let mut old = std::mem::take(&mut self.trains);
            let mut known = |id| old.iter().position(|h| h.id == id).map(|k| old.swap_remove(k));
            self.trains = game.trains.iter().map(|t| known(t.id).unwrap_or_else(|| Heard { id: t.id, ..Default::default() })).collect();
            old.iter_mut().for_each(|h| h.hush(&mut self.loose));
        }
        let none = EngineSounds::default();
        if !ears.held {
            // "All aboard!": once, as the first car of people is loaded, whoever's train it is
            //
            for h in game.handled.iter().filter(|h| h.loaded && game.world.goods.get(h.good).is_some_and(|g| g.is_passenger())) {
                let (Some(t), Some(heard)) = (game.trains.get(h.train), self.trains.get_mut(h.train)) else { continue };
                if !std::mem::replace(&mut heard.called, true) {
                    let at = Vec3::from(t.pose(&game.net, (t.shown - t.engine.front).max(0.0)).0);
                    self.loose.extend(Playing::once(sfx, &game.world.shout, at));
                }
            }
            for (t, h) in game.trains.iter().zip(&mut self.trains) {
                let own = self.engines.get(&t.engine.name).unwrap_or(&none);
                let at = (t.shown - t.engine.front).max(0.0);
                let place = Vec3::from(t.pose(&game.net, at).0);
                let running = t.under_way();
                let now = [running, running && t.braking];
                let begins = [0, 1].map(|k| h.known && now[k] && !h.was[k]);
                if !h.known {
                    h.loops = running && !t.braking;
                }
                (h.known, h.was) = (true, now);
                let clip = view * place.extend(1.0);
                let seen = clip.w > 0.0 && clip.x.abs() <= clip.w && clip.y.abs() <= clip.w;
                if !seen {
                    if h.seen {
                        h.hush(&mut self.loose);
                        h.joints.clear();
                        h.squeals.clear();
                        h.squeal = 0.0;
                    }
                    // (the original brings no loop back until the speed reaches another step)
                    h.loops = (h.loops || begins[0]) && !begins[1];
                    h.seen = false;
                    continue;
                }
                h.seen = true;
                let on = |d: f32| {
                    let (piece, s) = t.locate(&game.net, d.max(0.0));
                    game.net.pieces[piece].spans.iter().find(|x| (x.start..=x.start + game.world.structures.span_len(x)).contains(&s))
                };
                let muffle = if on(at).is_some_and(|x| x.kind == Kind::Tunnel) { self.tunnel } else { 1.0 };

                // wheels, first of the engine, then of what it pulls
                let [gap, second] = self.joints;
                let back = behind(t);
                let origins: Vec<f32> = std::iter::once(at).chain(back.iter().map(|b| at - b)).collect();
                if h.joints.len() != origins.len() || h.joints[0].next < at - 2.0 * gap || h.joints[0].next > at + 2.0 * second {
                    h.joints = origins.iter().map(|&d| Joints::from(d, gap, second)).collect();
                    h.squeals = vec![None; back.len()];
                    h.squeal = 0.0;
                }
                for (k, (joints, &d)) in h.joints.iter_mut().zip(&origins).enumerate() {
                    let Some(hit) = joints.passed(d, gap) else { continue };
                    let clack = if k == 0 { &own.clack } else { &self.car_clack };
                    let script = match on(hit) {
                        None => &clack[0],
                        Some(x) if x.kind == Kind::Tunnel => continue,
                        // of an engine with none it stays silent
                        Some(x) if k == 0 && !clack[1].is_empty() => {
                            self.bridges.get(&game.world.structures.bridges[x.ty].name).unwrap_or(&clack[1])
                        }
                        Some(_) => &clack[1],
                    };
                    let p = Vec3::from(t.pose(&game.net, hit.max(0.0)).0);
                    self.loose.extend(Playing::once(sfx, script, p));
                }

                // squeals: the wagons take up the engine's where it had it
                match squeal(t.turning.to_degrees()) {
                    None => h.squeal = 0.0,
                    Some(kind) if h.squeal == 0.0 || at >= h.squeal => {
                        let from = if h.squeal == 0.0 { at } else { h.squeal };
                        self.loose.extend(Playing::once(sfx, &own.squeal[kind], place));
                        h.squeals.fill(Some((from, kind)));
                        h.squeal = from + self.squeals[kind];
                    }
                    Some(_) => {}
                }
                for (due, &d) in h.squeals.iter_mut().zip(&origins[1..]) {
                    if let Some((from, kind)) = *due
                        && from <= d
                    {
                        let p = Vec3::from(t.pose(&game.net, d.max(0.0)).0);
                        self.loose.extend(Playing::once(sfx, &own.squeal[kind], p));
                        *due = None;
                    }
                }

                // the engine
                let waits = h.start.as_ref().is_some_and(|s| s.age / s.clip.secs() <= own.wait);
                if h.loops && !waits && h.stop.as_ref().is_none_or(Playing::over) && !own.speeds.is_empty() {
                    h.stop = None;
                    let speed = if t.state == TrainState::Running { t.speed } else { 0.0 };
                    let (step, along) = gear(speed, t.engine.max_speed * 10.0, own.speeds.len());
                    if h.step != Some(step) {
                        h.step = Some(step);
                        if let Some(old) = h.engine.take() {
                            old.leave(own.speed_fade, &mut self.loose);
                        }
                        let first = h.start.take().filter(|s| !s.over());
                        let fade = if first.is_some() { own.start_fade } else { own.speed_fade };
                        h.engine = Playing::start(sfx, &own.speeds[step], place, fade);
                        if let Some(s) = first {
                            s.leave(own.start_fade, &mut self.loose);
                        }
                    }
                    if let Some(p) = &mut h.engine {
                        let shift = (own.pitch * along).trunc();
                        if (shift - p.shift).abs() > 1000.0 {
                            p.shift = shift;
                        }
                    }
                }
                if begins[1] && h.stop.is_none() {
                    for p in [h.start.take(), h.engine.take()].into_iter().flatten() {
                        p.leave(0.0, &mut self.loose);
                    }
                    (h.step, h.loops, h.called) = (None, false, false);
                    h.stop = own.stop.as_ref().and_then(|s| Playing::start(sfx, s, place, 0.0));
                }
                if begins[0] {
                    for p in [h.stop.take(), h.engine.take(), h.start.take()].into_iter().flatten() {
                        p.leave(0.0, &mut self.loose);
                    }
                    (h.step, h.loops) = (None, true);
                    h.start = own.start.as_ref().and_then(|s| Playing::start(sfx, s, place, 0.0));
                }
                for p in [&mut h.start, &mut h.stop, &mut h.engine].into_iter().flatten() {
                    p.at = place;
                    p.tick(ears, dt, muffle);
                }
            }
        } else {
            for p in self.trains.iter_mut().flat_map(|h| [&mut h.start, &mut h.stop, &mut h.engine]).flatten() {
                p.tick(ears, dt, 1.0);
            }
        }
        tick_loose(&mut self.loose, ears, dt);
    }

    /// Silent and still until the next [`Self::tick`]: a window over the stopped game is about to open.
    pub fn hold(&mut self) {
        for p in self.trains.iter_mut().flat_map(|h| [&mut h.start, &mut h.stop, &mut h.engine]).flatten().chain(&mut self.loose) {
            p.hold();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joints_come_in_pairs() {
        // RRT_Trains.xml: every 350, the second 390 on
        let mut j = Joints::from(100.0, 350.0, 390.0);
        let mut heard = Vec::new();
        for step in 0..=300 {
            heard.extend(j.passed(100.0 + step as f32 * 5.0, 350.0).map(|h| (h, 100.0 + step as f32 * 5.0)));
        }
        let at: Vec<f32> = heard.iter().map(|h| h.0).collect();
        assert_eq!(at, [350.0, 740.0, 700.0, 1090.0, 1050.0, 1440.0, 1400.0]);
        // on a joint already: the next one
        assert_eq!(Joints::from(350.0, 350.0, 390.0).next, 700.0);
    }

    #[test]
    fn curves_squeal_by_their_sharpness() {
        assert_eq!([0.0, 4.0, 5.0, 7.5, 12.0, 41.0].map(squeal), [None, None, Some(0), Some(1), Some(2), None]);
    }

    #[test]
    fn engine_loops_share_the_speed_range() {
        // top speed 30 mph, four loops of 7.5
        assert_eq!(gear(0.0, 30.0, 4), (0, 0.0));
        assert_eq!(gear(9.0, 30.0, 4).0, 1);
        assert!((gear(9.0, 30.0, 4).1 - 0.2).abs() < 1e-5);
        assert_eq!(gear(30.0, 30.0, 4), (3, 1.0));
        assert_eq!(gear(33.0, 30.0, 4).0, 3);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn every_engine_has_its_sounds() {
        let install = smr_game::world::install_dir();
        if !install.exists() {
            return;
        }
        let s = TrainSounds::new(&install);
        assert_eq!((s.joints, s.squeals, s.tunnel), ([350.0, 390.0], [1000.0, 800.0, 700.0], 0.5));
        let planet = &s.engines["Planet"];
        assert_eq!(planet.speeds.len(), 4);
        assert_eq!(planet.clack[1], "AS3D_CLACK_PLANET_BRIDGE");
        assert_eq!(
            ["Metal1", "Wood2", "Stone01"].map(|b| s.bridges[b].as_str()),
            ["AS3D_METAL_CLACK_BRIDGE", "AS3D_CLACK_PLANET_BRIDGE", "AS3D_CLACK_PLANET_BRIDGE"]
        );
        assert_eq!(s.engines.values().filter(|e| e.clack[1].is_empty()).count(), 1);
        assert!(
            s.engines.values().filter(|e| e.speeds.is_empty()).count() <= 2,
            "{:?}",
            s.engines.iter().filter(|e| e.1.speeds.is_empty()).map(|e| e.0).collect::<Vec<_>>()
        );
    }
}
