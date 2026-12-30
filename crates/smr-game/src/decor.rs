//! What else stands on a map: rocks, rapids, reefs, fields, animals, the smoke of a volcano
//! (`RRT_Decorations.xml` and the scenario's own list).

use crate::actors::{Act, Actor, Body};
use crate::anim::Sequence;
use crate::assets::Assets;
use crate::cues::{BEFORE, Played};
use crate::files::file;
use crate::frustum::Frustum;
use crate::fx::Effects;
use crate::meshes::{Drawn, GpuModel};
use crate::mirror::NEAR;
use crate::model::{Model, Xf};
use crate::render_model::ModelCache;
use crate::world::{SPACING, World, read_xml};
use macroquad::prelude::*;
use smr_data::XmlElement;
use smr_nif::Nif;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

const COMMON: &str = "Assets/XML/RRT_Decorations.xml";

/// What an animal does for a while.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    id: i32,
    /// The animation it does it with (EventCode of the KFM), if any.
    event: Option<i32>,
    /// Seconds it takes, at least and at most; none: as long as the animation.
    lasts: Option<[f32; 2]>,
    /// What may come next, and its chances out of 100.
    next: Vec<(i32, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kind {
    pub name: String,
    /// A NIF, or a KFM of what moves.
    pub model: String,
    scale: f32,
    /// It lies on the ground as a cloth would (fields).
    drapes: bool,
    states: Vec<State>,
    /// Where: column and row of the map, turn in degrees, scale if not the usual one.
    spots: Vec<(i32, i32, f32, Option<f32>)>,
}

impl Kind {
    /// Take what `e` says; it leaves the rest as it is.
    fn read(&mut self, e: &XmlElement) {
        let said = |name: &str| e.value(name).filter(|v| !v.is_empty());
        if let Some(m) = said("szModel") {
            self.model = m.rsplit(['/', '\\']).next().unwrap_or(m).to_string();
        }
        if let Some(s) = number(e, "fScale") {
            self.scale = s;
        }
        if let Some(d) = said("bContourGeometry") {
            self.drapes = matches!(d.to_lowercase().as_str(), "1" | "true");
        }
        if let Some(a) = e.child("Animations") {
            self.states = a.named("State").map(State::read).collect();
        }
        if let Some(l) = e.child("Locations") {
            let spot = |l: &XmlElement| {
                Some((number(l, "StartX")?, number(l, "StartY")?, number(l, "Rotation").unwrap_or(0.0), number(l, "Scale")))
            };
            self.spots = l.named("Location").filter_map(spot).collect();
        }
    }
}

fn number<T: std::str::FromStr>(e: &XmlElement, name: &str) -> Option<T> {
    e.value(name)?.parse().ok()
}

impl State {
    fn read(e: &XmlElement) -> Self {
        let [min, max] = ["fMinPlayTime", "fMaxPlayTime"].map(|n| number(e, n).unwrap_or(0.0f32).max(0.0));
        let next = |t: &XmlElement| Some((number(t, "State")?, number(t, "Chance").unwrap_or(0)));
        Self {
            id: number(e, "ID").unwrap_or(0),
            event: number(e, "SequenceID").filter(|&s| s != 0),
            lasts: (max > 0.0).then_some([min.min(max), max]),
            next: e.child("Transitions").map(|t| t.named("Transition").filter_map(next).collect()).unwrap_or_default(),
        }
    }
}

/// One of them on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub kind: usize,
    pub at: [f32; 3],
    /// Radians, against the clock.
    pub turn: f32,
    pub scale: f32,
}

/// All of a scenario's.
#[derive(Clone, Debug, Default)]
pub struct Decor {
    pub kinds: Vec<Kind>,
    pub places: Vec<Place>,
}

/// The common list with the scenario's over it: of a kind that both know the scenario's word
/// counts, and one it does not name at all is not there, unless it names none.
fn joined(common: &XmlElement, own: Option<&XmlElement>) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = Vec::new();
    let mut lay = |list: &XmlElement| -> Vec<String> {
        let mut names = Vec::new();
        for e in list.named("RRTDecoration") {
            let Some(name) = e.value("szName").filter(|n| !n.is_empty()) else { continue };
            names.push(name.to_lowercase());
            let k = kinds.iter().position(|k| k.name.eq_ignore_ascii_case(name)).unwrap_or_else(|| {
                kinds.push(Kind { name: name.to_string(), scale: 1.0, ..Default::default() });
                kinds.len() - 1
            });
            kinds[k].read(e);
        }
        names
    };
    lay(common);
    let named = own.map(&mut lay).unwrap_or_default();
    if !named.is_empty() {
        kinds.retain(|k| named.contains(&k.name.to_lowercase()));
    }
    kinds
}

impl Decor {
    /// Everything stands on the land of `world` as the game begins, or on the water over it.
    pub fn load(install: &Path, own: Option<&Path>, world: &World) -> anyhow::Result<Self> {
        let mut common = read_xml(&file(install, COMMON))?.tree;
        for more in crate::lists::added(install, "RRT_Decorations.xml").iter().filter_map(|p| read_xml(p).ok()) {
            common.children.extend(more.tree.children);
        }
        let own = own.map(read_xml).transpose()?;
        let kinds = joined(&common, own.as_ref().map(|o| &o.tree));
        let mut places = Vec::new();
        for (kind, k) in kinds.iter().enumerate() {
            for &(col, row, turn, scale) in &k.spots {
                // (some players' maps have places that are not numbers of this world)
                let Ok(p) = smr_map::city_world_xy_single([col, row], SPACING) else { continue };
                let p = p.map(|v| v * world.spread());
                places.push(Place {
                    kind,
                    at: [p[0], p[1], world.surface_at(p).0],
                    // the original's matrix turns clockwise
                    turn: -turn.to_radians(),
                    scale: scale.unwrap_or(k.scale).abs(),
                });
            }
        }
        Ok(Self { kinds, places })
    }
}

/// What an animal is doing.
#[derive(Clone, Debug, Default, PartialEq)]
struct Mood {
    /// Which of its states; None before the first.
    state: Option<usize>,
    /// Seconds until the next one.
    left: f32,
    /// The state whose animation it is to play.
    wish: Option<usize>,
    /// The animation that plays and the seconds into it.
    act: Option<Act>,
    /// The one it is leaving for that, and how much of the way it has come (0 to 1).
    from: Option<(usize, f32)>,
}

impl Mood {
    /// Which state follows for a roll of 1 to 100.
    fn next(&self, states: &[State], roll: i32) -> usize {
        let Some(now) = self.state.and_then(|s| states.get(s)) else { return 0 };
        if now.next.is_empty() {
            return states.len() * (roll - 1).min(99) as usize / 100;
        }
        let mut sum = 0;
        let to = now.next.iter().find(|n| {
            sum += n.1;
            roll <= sum
        });
        to.and_then(|t| states.iter().position(|s| s.id == t.0)).or(self.state).unwrap_or(0)
    }

    /// Go on by `dt` seconds; `lasts`: how long the animation of a state is;
    /// `passes`: the seconds in which one passes into another, if it may. None: nothing plays.
    fn tick(
        &mut self,
        states: &[State],
        lasts: impl Fn(usize) -> f32,
        passes: impl Fn(usize, usize) -> Option<f32>,
        dt: f32,
    ) -> Option<Played> {
        self.left -= dt;
        if self.left <= 0.0 && !states.is_empty() {
            let s = self.next(states, rand::gen_range(1, 101)).min(states.len() - 1);
            self.state = Some(s);
            if states[s].event.is_some() {
                self.wish = Some(s);
            }
            self.left = states[s].lasts.map_or_else(|| self.wish.map_or(0.0, &lasts), |[a, b]| rand::gen_range(a, b.max(a + 1e-3)));
        }
        let to = self.wish?;
        let (now, at) = self.act.get_or_insert((to, BEFORE));
        // (on its way it stands still in both, and what it is to do next waits)
        if let Some((from, share)) = &mut self.from {
            *share += dt / passes(*from, *now).unwrap_or(0.0);
            if *share <= 1.0 {
                return None;
            }
            self.from = None;
        } else if states[*now].event != states[to].event && passes(*now, to).is_some() {
            self.from = Some((*now, 0.0));
            (*now, *at) = (to, BEFORE);
            return None;
        }
        Some(Played::on(*now, at, dt))
    }
}

/// How one is drawn.
enum Shape {
    /// Its model has particles alone.
    Air,
    Still(Rc<GpuModel>, Mat4),
    Moving(Actor),
    /// Its corners are where they are on the map.
    Draped(GpuModel),
}

impl Shape {
    fn drawn(&self) -> Option<Drawn<'_>> {
        match self {
            Self::Air => None,
            Self::Still(m, at) => Some(Drawn { at: *at, ..(&**m).into() }),
            Self::Moving(a) => a.drawn(),
            Self::Draped(m) => Some(m.into()),
        }
    }
}

struct There {
    shape: Shape,
    /// Near water, so that this shows it.
    by_water: bool,
    mood: Mood,
    /// Whose particles they are, and where they stand.
    owner: Rc<()>,
    root: Xf,
}

/// The decorations as they are drawn.
#[derive(Default)]
pub struct Scenery {
    bodies: HashMap<usize, Option<Rc<Body>>>,
    there: Vec<There>,
}

/// Nothing but particles, as the smoke of a volcano.
pub(crate) fn of_air(nif: &Nif) -> bool {
    !nif.blocks.iter().any(|b| b.ty == "NiTriShape" || b.ty == "NiTriStrips")
}

/// A model with what it does: the animations of its states, or what its NIF does by itself.
fn body(assets: &Assets, kind: &Kind) -> anyhow::Result<Option<Body>> {
    if kind.model.to_lowercase().ends_with(".kfm") {
        let events: Vec<i32> = kind.states.iter().map(|s| s.event.unwrap_or(-1)).collect();
        return Ok(Body::load(assets, &kind.model, &events));
    }
    let nif = Nif::parse(&assets.read(&kind.model)?)?;
    if of_air(&nif) {
        return Ok(None);
    }
    Ok(Some(Body {
        nif: kind.model.clone(),
        model: Model::load(assets, &kind.model)?,
        acts: vec![Sequence::inside(&nif)],
        passes: HashMap::new(),
    }))
}

impl Scenery {
    /// Forget where they stood (another game was loaded).
    pub fn clear(&mut self) {
        self.there.clear();
    }

    fn build(&mut self, cache: &mut ModelCache, assets: &Assets, world: &World) {
        for p in &world.decor.places {
            let kind = &world.decor.kinds[p.kind];
            let load = || body(assets, kind).map_err(|e| eprintln!("decoration {}: {e:#}", kind.name)).ok().flatten().map(Rc::new);
            let body = self.bodies.entry(p.kind).or_insert_with(load).clone();
            // the file's root turns with it; where it was and how large does not count
            let own = body.as_ref().and_then(|b| b.model.nodes.first()).map_or(Xf::ID, |n| n.local);
            let turn = Xf { rot: std::array::from_fn(|r| std::array::from_fn(|c| Mat3::from_rotation_z(p.turn).col(c)[r])), ..Xf::ID };
            let root = Xf { trans: p.at, scale: p.scale, ..turn.then(&Xf { trans: [0.0; 3], scale: 1.0, ..own }) };
            let at = Xf { trans: p.at, scale: p.scale / own.scale, ..turn }.matrix() * Mat4::from_translation(-Vec3::from(own.trans));
            let shape = match body {
                None => Shape::Air,
                Some(b) if kind.drapes => cache.draped(assets, &b.model, at, world).map_or(Shape::Air, Shape::Draped),
                Some(b) if b.acts.iter().any(Option::is_some) => Shape::Moving(Actor::new(cache, assets, b, at)),
                Some(b) => cache.get(assets, &b.nif).map_or(Shape::Air, |m| Shape::Still(m, at)),
            };
            let by_water = world.near_shore([p.at[0], p.at[1]], NEAR);
            self.there.push(There { shape, by_water, mood: Mood::default(), owner: Rc::default(), root });
        }
    }

    /// Go on by `dt` seconds, seen in `view`.
    pub fn update(&mut self, cache: &mut ModelCache, assets: &Assets, world: &World, fx: &mut Effects, view: Mat4, dt: f32) {
        let places = &world.decor.places;
        if self.there.len() != places.len() {
            self.there.clear();
            self.build(cache, assets, world);
        }
        let sees = Frustum::new(view);
        for (t, p) in self.there.iter_mut().zip(places) {
            let kind = &world.decor.kinds[p.kind];
            let mut seen = true;
            match &mut t.shape {
                Shape::Moving(actor) => {
                    let played = if kind.states.is_empty() {
                        // (a NIF's own movement goes on and on)
                        let (act, at) = t.mood.act.get_or_insert((0, BEFORE));
                        Some(Played::on(*act, at, dt))
                    } else {
                        let body = actor.body.clone();
                        t.mood.tick(&kind.states, |s| body.lasts(s), |a, b| body.passes.get(&[a, b]).copied(), dt)
                    };
                    seen = actor.seen(&sees);
                    match (t.mood.from, t.mood.act) {
                        (Some((from, share)), Some((to, _))) => actor.pass([from, to], share, &sees),
                        _ => actor.play(fx, played.as_slice(), None, &sees, dt),
                    }
                }
                Shape::Still(m, at) => seen = m.seen_at(&sees, *at),
                Shape::Draped(_) | Shape::Air => {}
            }
            fx.stand_by(&kind.model, &t.owner, t.root, seen);
        }
    }

    pub fn drawn(&self) -> impl Iterator<Item = Drawn<'_>> {
        self.there.iter().filter_map(|t| t.shape.drawn())
    }

    /// Those near water, which its pictures have.
    pub fn by_water(&self) -> impl Iterator<Item = Drawn<'_>> {
        self.there.iter().filter(|t| t.by_water).filter_map(|t| t.shape.drawn())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::landscape::Layout;

    fn xml(text: &str) -> XmlElement {
        smr_data::parse_xml("test", text.as_bytes(), smr_data::DecodePolicy::ObservedGame).unwrap().tree
    }

    #[test]
    fn a_scenario_says_which_and_where() {
        let common = xml("<L><RRTDecoration><szName>Rock</szName><szModel>rock01.nif</szModel><fScale>1.2</fScale></RRTDecoration>
             <RRTDecoration><szName>Crop</szName><szModel>crop_01.nif</szModel><bContourGeometry>1</bContourGeometry></RRTDecoration>
             <RRTDecoration><szName>Wolf</szName><szModel>wolf.kfm</szModel></RRTDecoration></L>");
        let own = xml(
            "<L><RRTDecoration><szName>crop</szName></RRTDecoration>
             <RRTDecoration><szName>Rock</szName><Locations><Location><StartX>28</StartX><StartY>3</StartY><Rotation>-79.0</Rotation></Location></Locations></RRTDecoration>
             <RRTDecoration><szName>Whale</szName><szModel>Assets\\Sea\\whale.kfm</szModel></RRTDecoration></L>",
        );
        let names = |k: &[Kind]| k.iter().map(|k| k.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&joined(&common, None)), ["Rock", "Crop", "Wolf"]);
        assert_eq!(names(&joined(&common, Some(&xml("<L/>")))), ["Rock", "Crop", "Wolf"]);
        let k = joined(&common, Some(&own));
        assert_eq!(names(&k), ["Rock", "Crop", "Whale"], "the wolf is not named");
        assert_eq!((k[0].model.as_str(), k[0].scale, &k[0].spots), ("rock01.nif", 1.2, &vec![(28, 3, -79.0, None)]));
        assert!(k[1].drapes && !k[0].drapes);
        assert_eq!((k[2].model.as_str(), k[2].scale), ("whale.kfm", 1.0));
    }

    #[test]
    fn an_animal_goes_from_one_thing_to_another() {
        let list = xml(
            "<A><State><ID>1</ID><SequenceID>1000</SequenceID><fMinPlayTime>1.0</fMinPlayTime><fMaxPlayTime>2.0</fMaxPlayTime>
             <Transitions><Transition><State>2</State><Chance>30</Chance></Transition><Transition><State>3</State><Chance>70</Chance></Transition></Transitions></State>
             <State><ID>2</ID><SequenceID>1001</SequenceID><Transitions><State>1</State><Chance>100</Chance></Transitions></State>
             <State><ID>3</ID></State></A>",
        );
        let states: Vec<State> = list.named("State").map(State::read).collect();
        assert_eq!((states[0].lasts, &states[0].next), (Some([1.0, 2.0]), &vec![(2, 30), (3, 70)]));
        assert_eq!((states[1].lasts, states[1].next.len()), (None, 0), "those without their own tag are not read");
        let in_state = |s| Mood { state: s, ..Default::default() };
        assert_eq!(in_state(None).next(&states, 77), 0, "the first comes first");
        assert_eq!([1, 30, 31, 100].map(|r| in_state(Some(0)).next(&states, r)), [1, 1, 2, 2]);
        assert_eq!([1, 34, 35, 100].map(|r| in_state(Some(1)).next(&states, r)), [0, 0, 1, 2], "any of them");
        // it changes when the time is up; without a time when the animation is over
        let mut m = Mood::default();
        let (mut seen, mut since) = (Vec::new(), 0.0);
        for _ in 0..8000 {
            let (was, left) = (m.state, m.left);
            let played = m.tick(&states, |s| [9.0, 4.0, 0.5][s], |_, _| Some(0.1), 0.05);
            assert_eq!(played.is_none(), m.from.is_some());
            since += 0.05;
            // (it may be the same one again)
            if m.left > left {
                if let Some(w) = was {
                    seen.push((w, since));
                }
                since = 0.0;
            }
        }
        assert!(seen.len() > 30 && (0..3).all(|s| seen.iter().any(|x| x.0 == s)));
        for (s, t) in seen {
            // (the third has no animation: the one before goes on, and its length counts)
            let (a, b) = [(1.0, 2.0), (4.0, 4.0), (4.0, 9.0)][s];
            assert!((a - 0.06..=b + 0.06).contains(&t), "{s} for {t}");
        }
    }

    #[test]
    fn an_animal_goes_on_with_what_it_does() {
        // the whales of the players' maps: one state that follows itself within a second
        let whale = xml("<A><State><ID>1</ID><SequenceID>1</SequenceID><fMinPlayTime>0.0</fMinPlayTime><fMaxPlayTime>1</fMaxPlayTime>
             <Transitions><Transition><State>1</State><Chance>0</Chance></Transition></Transitions></State></A>");
        let states: Vec<State> = whale.named("State").map(State::read).collect();
        let mut m = Mood::default();
        for _ in 0..100 {
            m.tick(&states, |_| 7.3, |_, _| None, 0.05);
        }
        let (act, at) = m.act.unwrap();
        assert!(act == 0 && (at - 5.0).abs() < 0.1, "{at}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn the_games_maps_have_theirs() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let assets = Assets::open(&install).unwrap();
        for (map, want) in [
            ("US_East", vec![("Rock", 9), ("River Rapids", 6)]),
            ("US_Northwest", vec![("Rock", 9), ("Volcano Smoke", 1)]),
            ("Germany", vec![]),
        ] {
            let w = World::load_layout(&install, map, Layout::default()).unwrap();
            let count = |k: usize| w.decor.places.iter().filter(|p| p.kind == k).count();
            let have: Vec<_> = w.decor.kinds.iter().enumerate().map(|(k, d)| (d.name.as_str(), count(k))).filter(|x| x.1 > 0).collect();
            assert_eq!(have, want, "{map}");
            for k in &w.decor.kinds {
                assert_eq!(body(&assets, k).unwrap().is_some(), k.name != "Volcano Smoke", "{}", k.name);
            }
        }
        // a random landscape has none
        let w = World::load_layout(&install, "US_East", Layout { land: true, ..Layout::default() }).unwrap();
        assert!(w.decor.places.is_empty());
        // the animals of the Tutorial have something to do
        let w = World::load_layout(&install, "Tutorial", Layout::default()).unwrap();
        let wolf = w.decor.kinds.iter().find(|k| k.name == "Wolf").unwrap();
        let b = body(&assets, wolf).unwrap().unwrap();
        assert_eq!(wolf.states.len(), 2);
        assert!((0..2).all(|s| b.lasts(s) > 0.5), "{} {}", b.lasts(0), b.lasts(1));
        // and pass from one thing to the other in a tenth of a second
        assert_eq!(b.passes, HashMap::from([([0, 1], 0.1), ([1, 0], 0.1)]));
        let [rests, moves] = [0, 1].map(|s| b.acts[s].as_ref().unwrap());
        let bones = |p: crate::meshes::Pose| p.0.into_iter().flat_map(|h| h.bones).flatten().collect::<Vec<f32>>();
        let [from, half, to] = [0.0, 0.5, 1.0].map(|share| bones(b.model.passing((rests, 0.7), (moves, 0.0), share)));
        let far = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(far(&from, &bones(b.pose(&[(0, 0.7)]))) < 1e-2 && far(&to, &bones(b.pose(&[(1, 0.0)]))) < 1e-2);
        let way = far(&from, &to);
        assert!(way > 0.1 && far(&from, &half) < way * 0.8 && far(&half, &to) < way * 0.8, "{way}");
    }
}
