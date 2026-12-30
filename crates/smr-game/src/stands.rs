//! Station buildings as they stand and move: one is put up, and
//! taken down on the way to a bigger one, by its szCreateKFM; the footbridge and the far
//! platforms come with the second and third track; mail bags pile up; an annex loads its cars.
use crate::actors::{Act, Actor, Body};
use crate::assets::Assets;
use crate::cues::{BEFORE, Played};
use crate::depots::Depots;
use crate::frustum::Frustum;
use crate::fx::Effects;
use crate::game::{Game, Handled};
use crate::meshes::Drawn;
use crate::network::Serves;
use crate::people::{Crowd, Looks};
use crate::render_model::ModelCache;
use macroquad::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;

/// EventCodes of RRT_Depots.xml in the original's order, then
/// the Load1..3 of a second good (AlternateLoadAnims).
const EVENTS: [i32; 49] = [
    101, 3500, 3600, 100, 110, 1000, 1010, 1100, 1110, 1120, 1200, 1210, 1220, 1300, 1310, 1320, 1400, 1410, 3610, 3610, 3620, 3700, 3800,
    101, 102, 103, 104, 105, 3530, 3540, 3550, 3650, 3750, 3570, 3670, 3770, 3500, 3510, 3610, 3620, 3600, 3610, 3710, 3720, 3700, 3710,
    4001, 4002, 4003,
];
const CREATE: usize = 1;
const DECAY: usize = 2;
const MAIL_IDLE: usize = 3;
const MAIL_LOAD: usize = 4;
const BRIDGE_OFF: usize = 18;
/// Event of the act that hides a station's footbridge.
pub(crate) const BRIDGE_HIDDEN: i32 = EVENTS[BRIDGE_OFF];
const BRIDGE_ON: usize = 20;
const BRIDGE_CREATE: usize = 21;
const BRIDGE_DECAY: usize = 22;
/// People on the footbridge: down its stairs three ways, leaning on the railing two ways.
const PEOPLE: std::ops::Range<usize> = 23..28;
const PREP: usize = 28;
const IDLE: usize = 29;
const LOAD: usize = 30;
const FIN: usize = 33;
const OTHER_LOAD: usize = 46;
/// Of an annex's second and third track: hidden, shown, being made, and not there while the
/// model that makes the others is on.
const FAR: [[usize; 4]; 2] = [[38, 39, 40, 41], [42, 43, 44, 45]];
const ANNEX_CREATE: usize = 36;
const ANNEX_CREATED: usize = 37;

/// Seconds of a world tick.
const TICK: f32 = 0.25;

/// What stays playing of the mail at `level` 0..4, and what leads up and down from it.
fn heap(level: usize) -> usize {
    [5, 7, 10, 13, 16][level]
}

fn heap_step(from: usize, to: usize) -> usize {
    if to > from { [6, 9, 12, 15][from] } else { [8, 11, 14, 17][from - 1] }
}

/// The models of a kind of station: the building, and what makes it.
struct Kind {
    main: Rc<Body>,
    make: Option<Rc<Body>>,
    /// Goods it loads in another way.
    others: Vec<String>,
    /// The box of the building without its footbridge and far platforms.
    solid: crate::frustum::Solid,
}

/// One station: the animation of each layer of its building, and of the model that makes it.
struct Stand {
    /// Its number among the game's stations.
    station: usize,
    serves: Serves,
    kind: Rc<Kind>,
    def: String,
    annex: bool,
    root: Mat4,
    tracks: usize,
    /// While the building itself is not to be seen.
    hidden: bool,
    make: Vec<Act>,
    mail: Act,
    /// Bags out.
    bags: usize,
    heap: Act,
    bridge: Act,
    load: Act,
    far: [Act; 2],
    /// People on the bridge: model, what they do.
    people: Vec<(usize, Act)>,
    /// Those on the platform.
    crowd: Crowd,
    actor: Option<Actor>,
    maker: Option<Actor>,
    over: Vec<Actor>,
    /// What the building and the model that makes it play now.
    plays: [Vec<Played>; 2],
}

impl Stand {
    fn new(serves: Serves, kind: Rc<Kind>, def: String, root: Mat4, tracks: usize, bags: usize) -> Self {
        let annex = matches!(serves, Serves::Industry(_));
        let far = [0, 1].map(|k| (FAR[k][usize::from(tracks > k + 1)], BEFORE));
        Self {
            station: 0,
            serves,
            kind,
            def,
            annex,
            root,
            tracks,
            hidden: false,
            make: Vec::new(),
            mail: (MAIL_IDLE, BEFORE),
            bags,
            heap: (heap(bags), BEFORE),
            bridge: (if tracks > 1 { BRIDGE_ON } else { BRIDGE_OFF }, BEFORE),
            load: (IDLE, BEFORE),
            far,
            people: Vec::new(),
            actor: None,
            maker: None,
            over: Vec::new(),
            crowd: Default::default(),
            plays: Default::default(),
        }
    }

    /// Begin putting it up.
    fn create(&mut self) {
        self.hidden = self.kind.make.is_some();
        self.people.clear();
        let n = self.tracks;
        self.make = if self.annex {
            vec![(ANNEX_CREATE, BEFORE), (FAR[0][if n > 1 { 2 } else { 3 }], BEFORE), (FAR[1][if n > 2 { 2 } else { 3 }], BEFORE)]
        } else {
            vec![(CREATE, BEFORE), (if n > 1 { BRIDGE_CREATE } else { BRIDGE_OFF }, BEFORE)]
        };
    }

    /// Become a bigger one: the old building goes first.
    fn upgrade(&mut self) {
        self.hidden = true;
        self.people.clear();
        self.make = vec![(DECAY, BEFORE), (if self.tracks > 1 { BRIDGE_DECAY } else { BRIDGE_OFF }, BEFORE)];
    }

    /// Track number `n` came: what it adds is made in front of the rest. A city's
    /// station gets nothing for more than two.
    fn add_track(&mut self, n: usize) {
        if self.make.is_empty() {
            self.make = match (self.annex, n) {
                (false, 2) => vec![(BRIDGE_CREATE, BEFORE)],
                (false, _) => Vec::new(),
                (true, 2) => vec![(FAR[0][2], BEFORE), (ANNEX_CREATED, BEFORE), (FAR[1][3], BEFORE)],
                _ => vec![(FAR[1][2], BEFORE), (ANNEX_CREATED, BEFORE), (FAR[0][3], BEFORE)],
            };
        }
    }

    /// Places for people on the platform, for `n` of them at most.
    fn spots(&self, n: usize) -> Vec<Mat4> {
        let model = &self.kind.main.model;
        let rest = model.rest_locals();
        let spot = |k: usize| Some(self.root * model.place(&rest, model.node(&format!("dummy_passenger_{k}"))?).matrix());
        (1..=n).map_while(spot).collect()
    }

    /// A car is being loaded or was emptied here.
    fn call(&mut self, game: &Game, car: &Handled, looks: &Looks) {
        let Some(good) = game.world.goods.get(car.good) else { return };
        let is = |name: &str| good.name == name;
        if !self.annex {
            if is("Mail") && car.loaded {
                self.mail = (MAIL_LOAD, BEFORE);
            } else if good.is_passenger() && car.loaded {
                self.crowd.board(game.people(car.station).1, car.at.into());
            } else if good.is_passenger() {
                let room = game.net.stations[car.station].def.max_passengers as usize;
                self.crowd.leave(looks, car.at.into(), &self.spots(room));
            }
        } else if car.track < 3 && car.loaded {
            let other = self.kind.others.iter().any(|g| is(g)) && self.kind.main.acts[OTHER_LOAD + car.track].is_some();
            self.load = (if other { OTHER_LOAD } else { LOAD } + car.track, BEFORE);
        }
    }

    /// Go on by `dt` seconds; `bags`: on a world tick, how many should be out. Tells whether the
    /// building's lasting look changed, and whether the old one is down.
    fn tick(&mut self, bags: Option<usize>, dt: f32) -> (bool, bool) {
        let over = |body: Option<&Rc<Body>>, a: Act| a.1 >= body.map_or(0.0, |b| b.lasts(a.0));
        let (main, make) = (self.kind.main.clone(), self.kind.make.clone());
        let (mut changed, mut down) = (false, false);
        let done: Vec<usize> = self.make.iter().filter(|a| over(make.as_ref(), **a)).map(|a| a.0).collect();
        for act in done {
            changed |= [CREATE, DECAY, BRIDGE_CREATE, ANNEX_CREATE, FAR[0][2], FAR[1][2]].contains(&act);
            match act {
                DECAY => down = true,
                CREATE => {
                    (self.hidden, self.mail, self.heap) = (false, (MAIL_IDLE, BEFORE), (heap(self.bags), BEFORE));
                    self.bridge = (if self.tracks > 1 { BRIDGE_ON } else { BRIDGE_OFF }, BEFORE);
                    self.make.clear();
                }
                // (put up with the building it ends with that)
                BRIDGE_CREATE if !self.hidden => {
                    self.bridge = (BRIDGE_ON, BEFORE);
                    self.make.clear();
                }
                ANNEX_CREATE => {
                    (self.hidden, self.load) = (false, (PREP, BEFORE));
                    self.far = [0, 1].map(|k| (FAR[k][usize::from(self.tracks > k + 1)], BEFORE));
                    self.make.retain(|a| a.0 != ANNEX_CREATE && a.0 != FAR[0][3] && a.0 != FAR[1][3]);
                }
                _ => {
                    let Some(k) = (0..2).find(|&k| FAR[k][2] == act) else { continue };
                    self.far[k] = (FAR[k][1], BEFORE);
                    self.make.retain(|a| a.0 != act && a.0 != ANNEX_CREATED && a.0 != FAR[1 - k][3]);
                }
            }
        }
        if self.mail.0 == MAIL_LOAD && over(Some(&main), self.mail) {
            self.mail = (MAIL_IDLE, BEFORE);
        }
        // (one bag comes or goes in a tick at most)
        if let Some(n) = bags.filter(|n| *n != self.bags) {
            let to = if n > self.bags { self.bags + 1 } else { self.bags - 1 };
            self.heap = (heap_step(self.bags, to), BEFORE);
            self.bags = to;
        } else if self.heap.0 != heap(self.bags) && over(Some(&main), self.heap) {
            self.heap = (heap(self.bags), BEFORE);
        }
        if self.load.0 != IDLE && over(Some(&main), self.load) {
            self.load = match self.load.0 {
                k @ (LOAD..FIN) => (k - LOAD + FIN, BEFORE),
                k @ OTHER_LOAD.. => (k - OTHER_LOAD + FIN, BEFORE),
                _ => (IDLE, BEFORE),
            };
        }
        let go = |a: &mut Act| Played::on(a.0, &mut a.1, dt);
        let made = self.make.iter_mut().map(go).collect();
        let load = go(&mut self.load);
        let own = if self.annex {
            let [a, b] = &mut self.far;
            vec![load, go(a), go(b)]
        } else {
            [&mut self.mail, &mut self.heap, &mut self.bridge].map(go).into()
        };
        self.people.iter_mut().for_each(|(_, a)| a.1 += dt);
        self.plays = [own, made];
        (changed, down)
    }
}

#[derive(Default)]
pub struct Stands {
    depots: Depots,
    kinds: HashMap<String, Option<Rc<Kind>>>,
    /// Those who walk over footbridges, and those who wait on platforms.
    walkers: Option<(Looks, Looks)>,
    /// Seconds since the last world tick.
    clock: f32,
    /// Those the last frame has seen; a station whose model is missing is not among them.
    stands: Vec<Stand>,
    /// Whether there was a game before this frame: its stations are not new.
    known: bool,
    /// Goes up whenever what stands there changes its shape for good.
    pub version: usize,
}

impl Stands {
    pub fn new(depots: Depots) -> Self {
        Self { depots, ..Default::default() }
    }

    /// Forget it all (another game was loaded).
    pub fn clear(&mut self) {
        self.stands.clear();
        self.known = false;
        self.version += 1;
    }

    fn kind(&mut self, assets: &Assets, name: &str) -> Option<Rc<Kind>> {
        if !self.kinds.contains_key(name) {
            // (a type the scenario names no model for is a small depot)
            let def = self.depots.called(name).filter(|d| !d.kfm.is_empty()).or_else(|| self.depots.called("Depot"));
            let kind = def.and_then(|d| {
                let make = Some(&d.create).filter(|k| !k.is_empty()).and_then(|k| Body::load(assets, k, &EVENTS)).map(Rc::new);
                let main = Rc::new(Body::load(assets, &d.kfm, &EVENTS)?);
                let hidden: Vec<_> =
                    [BRIDGE_OFF, FAR[1][0]].iter().filter_map(|&k| main.acts[k].as_ref()).flat_map(|a| a.hidden.iter().cloned()).collect();
                let points = main.model.plain_points(&hidden);
                Some(Rc::new(Kind {
                    main,
                    make,
                    others: d.others.clone(),
                    solid: crate::frustum::Solid::new(points.into_iter().map(Vec3::from).collect()),
                }))
            });
            self.kinds.insert(name.to_string(), kind);
        }
        self.kinds[name].clone()
    }

    /// Go on by `dt` seconds, seen in `view`. `places`: where each station's building stands;
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        cache: &mut ModelCache,
        assets: &Assets,
        game: &mut Game,
        places: &[(usize, Mat4)],
        fx: &mut Effects,
        view: Mat4,
        dt: f32,
    ) {
        let looks = self.walkers.get_or_insert_with(|| {
            let over =
                ["passenger_opass_man_A.kfm", "passenger_opass_man_B.kfm", "passenger_opass_woman_A.kfm", "passenger_opass_woman_B.kfm"];
            (over.iter().filter_map(|k| Body::load(assets, k, &EVENTS)).map(Rc::new).collect(), crate::people::looks(assets))
        });
        let (walkers, looks) = looks.clone();
        let sees = Frustum::new(view);
        self.clock += dt;
        let tick = self.clock >= TICK;
        if tick {
            self.clock %= TICK;
        }
        // whose is whose: pieces and stations are numbered anew when one goes
        let mut old = std::mem::take(&mut self.stands);
        let calls = std::mem::take(&mut game.handled);
        for &(si, root) in places {
            let st = &game.net.stations[si];
            let annex = matches!(st.serves, Serves::Industry(_));
            let def = if annex { st.name.clone() } else { st.def.name.clone() };
            let tracks = game.net.station_tracks(si).len();
            let near = |s: &Stand| s.root.w_axis.distance(root.w_axis);
            let same = (0..old.len())
                .filter(|&k| old[k].serves == st.serves && near(&old[k]) < 500.0)
                .min_by(|&a, &b| near(&old[a]).total_cmp(&near(&old[b])));
            let mut s = match same {
                Some(k) => old.swap_remove(k),
                None => {
                    let Some(kind) = self.kind(assets, &def) else { continue };
                    let mut s = Stand::new(st.serves, kind, def.clone(), root, tracks, game.mail_bags(si).unwrap_or(0));
                    if self.known {
                        s.create();
                    }
                    self.version += 1;
                    s
                }
            };
            calls.iter().filter(|c| c.station == si).for_each(|c| s.call(game, c, &looks));
            let bigger = (s.def != def).then(|| self.kind(assets, &def)).flatten();
            if s.root != root {
                (s.root, s.actor, s.maker) = (root, None, None);
                (s.over, s.crowd) = Default::default();
                self.version += 1;
            }
            if tracks > s.tracks {
                s.tracks = tracks;
                s.add_track(tracks);
            } else if tracks < s.tracks {
                s = Stand { actor: s.actor, crowd: s.crowd, ..Stand::new(s.serves, s.kind, s.def, root, tracks, s.bags) };
                self.version += 1;
            }
            if bigger.is_some() && !s.make.iter().any(|a| a.0 == DECAY) {
                s.upgrade();
                self.version += 1;
            }
            let (changed, down) = s.tick(tick.then(|| game.mail_bags(si).unwrap_or(0)), dt);
            if down && let Some(kind) = bigger {
                (s.kind, s.def, s.actor, s.maker) = (kind, def, None, None);
                s.create();
            }
            if changed {
                self.version += 1;
            }
            // people come and go over the bridge while there is one
            let bridge = !annex && !s.hidden && s.bridge.0 == BRIDGE_ON;
            if bridge && s.people.is_empty() && !walkers.is_empty() {
                s.people = PEOPLE
                    .map(|act| (rand::gen_range(0, walkers.len()), act))
                    .map(|(w, act)| (w, (act, rand::gen_range(0.0, walkers[w].lasts(act)))))
                    .collect();
                s.over.clear();
            } else if !bridge {
                s.people.clear();
                s.over.clear();
            }
            let on = sees.sees_sphere(root.w_axis.truncate(), 0.0);
            if s.hidden {
                s.actor = None;
            } else {
                s.actor.get_or_insert_with(|| Actor::new(cache, assets, s.kind.main.clone(), root)).play(fx, &s.plays[0], None, &sees, dt);
            }
            match s.kind.make.as_ref().filter(|_| !s.make.is_empty()) {
                Some(make) => {
                    s.maker.get_or_insert_with(|| Actor::new(cache, assets, make.clone(), root)).play(fx, &s.plays[1], None, &sees, dt)
                }
                None => s.maker = None,
            }
            if on && s.over.len() != s.people.len() {
                s.over = s.people.iter().map(|p| Actor::new(cache, assets, walkers[p.0].clone(), root)).collect();
            }
            for (a, p) in s.over.iter_mut().zip(&s.people) {
                a.pose(&[p.1], &sees);
            }
            if tick && !annex {
                let n = game.people(si).0;
                let spots = s.spots(n);
                s.crowd.tick(&looks, n, &spots);
            }
            s.crowd.live(cache, assets, dt, on.then_some(&sees));
            s.station = si;
            self.stands.push(s);
        }
        self.version += old.len();
        self.known = true;
    }

    /// The first building on the ray from `o` along `d`, by the box of its model, and how many
    /// times `d` away it is.
    pub fn under_ray(&self, o: Vec3, d: Vec3) -> Option<(usize, f32)> {
        let hits = self.stands.iter().filter_map(|s| Some((s.station, s.kind.solid.met(s.root, o, d)?)));
        hits.min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// All that water mirrors of stations: the models that make them and the people
    /// on their footbridges.
    pub fn mirrored(&self) -> impl Iterator<Item = Drawn<'_>> {
        self.stands.iter().flat_map(|s| s.maker.iter().chain(&s.over).filter_map(Actor::drawn))
    }

    /// `chosen`: the station whose building is lit up.
    pub fn drawn(&self, chosen: Option<usize>) -> impl Iterator<Item = Drawn<'_>> {
        let buildings = self.stands.iter().filter_map(move |s| s.actor.as_ref()?.shown(chosen == Some(s.station)));
        buildings.chain(self.stands.iter().flat_map(|s| s.maker.iter().chain(&s.over).filter_map(Actor::drawn).chain(s.crowd.drawn())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Put up `name` with `tracks` tracks as it stands.
    fn stand(assets: &Assets, all: &mut Stands, name: &str, annex: bool, tracks: usize) -> Stand {
        let kind = all.kind(assets, name).unwrap();
        Stand::new(if annex { Serves::Industry(0) } else { Serves::City(0) }, kind, name.into(), Mat4::IDENTITY, tracks, 0)
    }

    /// Go on for so many seconds; how often its lasting look changed.
    fn go(s: &mut Stand, secs: f32) -> usize {
        (0..(secs / 0.05).round() as usize).filter(|_| s.tick(None, 0.05).0).count()
    }

    /// The mouse finds the building it points at, the nearer of two, and not the rails beside one.
    #[test]
    #[ignore = "needs the original game"]
    fn a_building_is_found_under_the_mouse() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let assets = Assets::open(&install).unwrap();
        let mut all = Stands::new(Depots::load(&install, None).unwrap());
        // a station between them whose model is missing
        for (x, name, station) in [(0.0, "Depot", 0), (1000.0, "Station", 2)] {
            let mut s = stand(&assets, &mut all, name, false, 1);
            (s.root, s.station) = (Mat4::from_translation(vec3(x, 0.0, 500.0)), station);
            all.stands.push(s);
        }
        let down = |x: f32| all.under_ray(vec3(x, 0.0, 1500.0), vec3(1e-6, 1e-6, -1.0)).map(|h| h.0);
        assert_eq!([0.0, 150.0, 600.0, 1000.0, 1150.0].map(down), [None, Some(0), None, None, Some(2)]);
        let along = |x: f32, by: f32| all.under_ray(vec3(x, 0.0, 530.0), vec3(by, 1e-4, 1e-4)).unwrap();
        assert_eq!((along(-500.0, 100.0).0, along(2000.0, -100.0).0), (0, 2));
        assert!((along(-500.0, 100.0).1 - 5.47).abs() < 0.05, "{:?}", along(-500.0, 100.0));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn stations_are_put_up_grow_and_load() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let assets = Assets::open(&install).unwrap();
        let mut all = Stands::new(Depots::load(&install, None).unwrap());
        assert_eq!(all.depots.all().count(), 15);
        for d in all.depots.clone().all() {
            let kind = all.kind(&assets, &d.name).unwrap();
            let make = kind.make.as_ref().unwrap_or_else(|| panic!("{}: nothing makes it", d.name));
            let has = |b: &Body, acts: &[usize]| acts.iter().all(|&a| b.lasts(a) > 0.0);
            if ["Depot", "Station", "Terminal"].contains(&d.name.as_str()) {
                assert!(has(&kind.main, &[MAIL_IDLE, MAIL_LOAD, BRIDGE_ON, heap(4), heap_step(3, 4), heap_step(1, 0)]), "{}", d.name);
                assert!(has(make, &[CREATE, DECAY, BRIDGE_CREATE, BRIDGE_DECAY]), "{}", d.name);
            } else {
                assert!(has(&kind.main, &[LOAD, LOAD + 1, LOAD + 2, FIN, FIN + 1, FIN + 2]), "{}", d.name);
                assert!(has(make, &[ANNEX_CREATE]), "{}", d.name);
                // (many add nothing for a further track)
                assert!((0..2).all(|k| has(&kind.main, &FAR[k][1..2]) == has(make, &FAR[k][2..3])), "{}", d.name);
                // eight world ticks
                assert!((kind.main.lasts(LOAD) - 2.0).abs() < 0.01, "{}: {}", d.name, kind.main.lasts(LOAD));
            }
        }

        let mut s = stand(&assets, &mut all, "Depot", false, 1);
        s.create();
        assert!(s.hidden && s.make.len() == 2);
        assert_eq!(go(&mut s, 30.0), 1);
        assert!(!s.hidden && s.make.is_empty() && s.bridge.0 == BRIDGE_OFF);
        // the second track brings the footbridge
        s.tracks = 2;
        s.add_track(2);
        assert_eq!(go(&mut s, 30.0), 1);
        assert!(s.make.is_empty() && s.bridge.0 == BRIDGE_ON);
        // bags come out one in a tick and go the same way
        for n in 1..=3 {
            s.tick(Some(3), 0.25);
            assert_eq!(s.bags, n);
        }
        go(&mut s, 10.0);
        assert_eq!(s.heap.0, heap(3));
        s.tick(Some(0), 0.25);
        assert_eq!((s.bags, s.heap.0), (2, heap_step(3, 2)));
        // a bigger one: this one is taken down first
        s.upgrade();
        assert!(s.hidden && (0..600).any(|_| s.tick(None, 0.05).1));

        let mut s = stand(&assets, &mut all, "Oil Well Annex", true, 1);
        s.create();
        go(&mut s, 30.0);
        assert!(!s.hidden && s.make.is_empty() && s.load.0 == IDLE && s.far[0].0 == FAR[0][0]);
        s.load = (LOAD, BEFORE);
        go(&mut s, 1.9);
        assert_eq!(s.load.0, LOAD);
        go(&mut s, 0.2);
        assert_eq!(s.load.0, FIN);
        go(&mut s, 10.0);
        assert_eq!(s.load.0, IDLE);
        s.tracks = 3;
        s.add_track(3);
        assert_eq!(go(&mut s, 30.0), 1);
        assert!(s.make.is_empty() && s.far[1].0 == FAR[1][1]);
    }
}
