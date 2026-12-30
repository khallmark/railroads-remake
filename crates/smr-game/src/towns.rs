//! The cities and the yards of the industries outside them
//! as they stand on the map: what the ground, the track
//! and the stations take of each one's grid, what is laid out in the rest of it, the stones the
//! cities stand on and the trees that had to go.

use crate::actors::Body;
use crate::assets::Assets;
use crate::cities::{self, CITY_SCALE, CityModels, CityPlan, Lcg, Placed};
use crate::depots::Depot;
use crate::earthworks::{GRAVEL, Rect, union};
use crate::industries;
use crate::network::{Clearance, Curve, Grid, Network, Serves, nearest_point};
use crate::stands::BRIDGE_HIDDEN;
use crate::structures::Span;
use crate::terrain_mat::{CITY_LEFT, CITY_STONE, MATERIALS};
use crate::world::{City, SPACING, World};
use anyhow::Result;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, SQRT_2};
use std::path::Path;
use std::sync::Arc;

const SIDE: usize = cities::GRID;
/// Steepest ground a building stands on.
const STEEP: f32 = 30.0;

/// Ground a building takes, in its model's own space: the low and the high corner.
type Area = [f32; 4];
/// A station's building: where, how it is turned, the ground it takes.
type Building = ([f32; 2], f32, Area);

/// The ground a kind of station takes.
#[derive(Clone, Copy)]
struct Footing {
    /// While one is put up, beside a single track and over more, with its footbridge.
    raised: [Area; 2],
    /// As it stands in a game just loaded.
    standing: Area,
}

/// Those of all kinds a city can have, by name.
fn footings(install: &Path, world: &World) -> Result<HashMap<String, Footing>> {
    let assets = Assets::open(install)?;
    // without its model a station takes nothing
    let area = |kfm: &str, bridge: bool| {
        let body = Some(kfm).filter(|k| !k.is_empty()).and_then(|k| Body::load(&assets, k, &[BRIDGE_HIDDEN]));
        let hidden = body.as_ref().and_then(|b| b.acts[0].as_ref()).filter(|_| !bridge).map_or(&[][..], |a| &a.hidden);
        body.as_ref().map_or([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b| {
            let (low, high) = b.model.plain_box(hidden);
            [low[0], low[1], high[0], high[1]]
        })
    };
    let of = |d: &Depot| {
        let maker = if d.create.is_empty() { &d.kfm } else { &d.create };
        let own = |a: Area| a.map(|v| v * d.scale.abs());
        Footing { raised: [own(area(maker, false)), own(area(maker, true))], standing: own(area(&d.kfm, true)) }
    };
    Ok(world.depots.all().filter(|d| !d.annex).map(|d| (d.name.clone(), of(d))).collect())
}

/// Whether a building, `half` a cell around it included, stands over `p`.
fn stands_over((at, yaw, area): &Building, half: f32, p: [f32; 2]) -> bool {
    let (s, c) = yaw.sin_cos();
    let (dx, dy) = (p[0] - at[0], p[1] - at[1]);
    let (x, y) = (dx * c + dy * s, dy * c - dx * s);
    x > area[0] - half && y > area[1] - half && x < area[2] + half && y < area[3] + half
}

/// Track that came or went.
enum News {
    /// Laid by the player, or by a rival.
    Laid(Curve, Vec<Span>, bool),
    Gone(Curve),
}

/// A grid of ground shared with the track.
struct Plot {
    grid: Grid,
    /// Track within this of its middle matters to it.
    reach: f32,
    /// The middles of its cells.
    cells: Vec<[f32; 2]>,
    /// Cells where the ground itself lets nothing stand.
    ground: Vec<bool>,
    /// Cells the track keeps free, and those that what is being planned would take.
    track: Vec<bool>,
    planned: Vec<bool>,
    /// It is to be laid out again, looking over its ground.
    stale: bool,
    full: bool,
    /// The slopes are those from before the track that the player has just laid.
    before: bool,
}

impl Plot {
    fn new(grid: Grid, reach: f32) -> Self {
        let none = vec![false; grid.side * grid.side];
        Self {
            grid,
            reach,
            cells: grid.cells().collect(),
            ground: none.clone(),
            track: none.clone(),
            planned: none,
            stale: true,
            full: true,
            before: false,
        }
    }

    /// Mark all the track there is; whether there is any.
    fn mark_track(&mut self, world: &World, net: &Network) -> bool {
        self.track.fill(false);
        let mut any = false;
        for c in net.clearances(&world.structures).iter().filter(|c| c.near(self.grid.at, self.reach)) {
            c.mark(&self.grid, &mut self.track);
            any = true;
        }
        any
    }

    /// The track laid and taken up, after
    /// which all the rest is marked anew; whether any of it is near. Only what takes a cell has it
    /// laid out again.
    fn hear(&mut self, news: &[News], world: &World, net: &Network) -> bool {
        let (mut near, mut gone) = (false, false);
        for n in news {
            match n {
                News::Laid(curve, spans, player) => {
                    let c = Clearance::new(&world.structures, curve, spans);
                    if c.near(self.grid.at, self.reach) {
                        near = true;
                        if c.mark(&self.grid, &mut self.track) {
                            self.stale = true;
                            self.before |= player;
                        }
                    }
                }
                News::Gone(curve) => gone |= nearest_point(curve, self.grid.at).1 < self.reach,
            }
        }
        if gone {
            near |= self.mark_track(world, net);
            self.stale = true;
        }
        near
    }

    /// Make way for the last piece of this track, since version 1.1 forgets the others as it comes
    /// to it, and for what `also` takes; whether any of the track is near.
    fn plan(&mut self, track: &[Clearance], also: Option<&dyn Fn([f32; 2]) -> bool>) -> bool {
        let near = |c: &&Clearance| c.near(self.grid.at, self.reach);
        let (last, any) = (track.last().filter(near), track.iter().any(|c| near(&c)));
        if last.is_none() && also.is_none() && !self.planned.contains(&true) {
            return any;
        }
        let mut now: Vec<bool> = self.cells.iter().map(|&p| also.is_some_and(|f| f(p))).collect();
        if let Some(c) = last {
            c.mark(&self.grid, &mut now);
        }
        if now != self.planned {
            self.planned = now;
            self.stale = true;
        }
        any
    }

    /// The height bytes its slopes come from this time.
    fn slopes<'a>(&mut self, before: &'a [u8], now: &'a [u8]) -> &'a [u8] {
        if std::mem::take(&mut self.before) { before } else { now }
    }

    fn taken(&self) -> Vec<bool> {
        (0..self.cells.len()).map(|k| self.ground[k] || self.track[k] || self.planned[k]).collect()
    }
}

/// How many large, medium and small ones a city has.
fn buildings(world: &World, city: &City) -> [usize; 3] {
    world.city_type(city.level).map_or([0; 3], |t| t.buildings)
}

struct Town {
    level: u32,
    /// How many industries it has.
    works: usize,
    plan: CityPlan,
    plot: Plot,
    /// Cells kept free in the last layout, before any buildings went in.
    blocked: Vec<bool>,
    /// Cells with the city's stones on them.
    paved: Vec<bool>,
    /// Station footprints for the next layout. Loading drops those of stations that are gone.
    stations: Vec<Building>,
    placed: Vec<Placed>,
}

/// One bit per cell of a city's 32 by 32 grid.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Rows([u32; SIDE]);

impl Rows {
    fn from_cells(cells: &[bool]) -> Self {
        let mut rows = [0; SIDE];
        for (k, &taken) in cells.iter().enumerate() {
            if taken {
                rows[k / SIDE] |= 1 << (k % SIDE);
            }
        }
        Self(rows)
    }

    fn cells(&self) -> Vec<bool> {
        self.0.iter().flat_map(|row| (0..SIDE).map(move |c| row & (1 << c) != 0)).collect()
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SavedTown {
    large_seed: u32,
    blocked: Rows,
    paved: Rows,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Saved {
    rng: u32,
    cities: Vec<SavedTown>,
}

/// The yard of an industry outside the cities.
struct Yard {
    /// Whose it is, and how much stands in it.
    of: usize,
    things: usize,
    plot: Plot,
}

pub struct Towns {
    models: CityModels,
    footings: HashMap<String, Footing>,
    list: Vec<Town>,
    yards: Vec<Yard>,
    /// Goes on from the last city's draws.
    rng: Lcg,
    news: Vec<News>,
    /// The city and the level of every station seen, and whether it had more than one track, by its
    /// owner and its place in that one's list: a railroad that bought another may have two in a city.
    stations: HashMap<(usize, usize), (usize, Arc<Depot>, bool)>,
    /// The height bytes as they were when the cities were looked at last.
    heights: Vec<u8>,
    /// Goes up whenever a building of a city changes.
    pub version: u32,
}

impl Towns {
    /// Of a new game, or of one just loaded with this track and these stations.
    pub fn new(install: &Path, world: &World, net: &Network) -> Result<Self> {
        let models = CityModels::load(install, world.files.cities.as_deref().unwrap_or(Path::new("")))?;
        Ok(Self::with_models(world, net, models, footings(install, world)?))
    }

    fn with_models(world: &World, net: &Network, models: CityModels, footings: HashMap<String, Footing>) -> Self {
        let mut rng = Lcg(0);
        // a city minds track that passes this close
        let far = models.spacing / CITY_SCALE * 16.0 * SQRT_2 * 2.2;
        let town = |city: &City| Town {
            level: city.level,
            works: 0,
            plan: CityPlan::new(&models, buildings(world, city), &mut rng),
            plot: Plot::new(
                Grid { at: city.pos, turn: city.turn, scale: CITY_SCALE, side: SIDE, step: models.spacing / CITY_SCALE, around: 1 },
                far,
            ),
            blocked: Vec::new(),
            paved: vec![false; SIDE * SIDE],
            stations: Vec::new(),
            placed: Vec::new(),
        };
        let list = world.cities.iter().map(town).collect();
        let outside = world.industries.iter().enumerate().filter(|(_, i)| i.city.is_none());
        let yard = |(of, i): (usize, &industries::Industry)| Yard {
            of,
            things: i.site.len(),
            plot: Plot::new(industries::yard_grid(i.pos), industries::YARD_REACH),
        };
        let yards = outside.map(yard).collect();
        let mut out = Self {
            models,
            footings,
            list,
            yards,
            rng,
            news: Vec::new(),
            stations: HashMap::new(),
            heights: world.source.clone(),
            version: 0,
        };
        for plot in out.list.iter_mut().map(|t| &mut t.plot).chain(out.yards.iter_mut().map(|y| &mut y.plot)) {
            plot.mark_track(world, net);
        }
        out.see_stations(net, true);
        out
    }

    pub(crate) fn save(&self) -> Saved {
        let city = |t: &Town| SavedTown {
            large_seed: t.plan.large_seed,
            blocked: Rows::from_cells(&t.blocked),
            paved: Rows::from_cells(&t.paved),
        };
        Saved { rng: self.rng.0, cities: self.list.iter().map(city).collect() }
    }

    /// How many buildings stand in city `c`.
    pub fn houses(&self, c: usize) -> usize {
        self.list[c].placed.len()
    }

    /// Track was laid, by the player or by a rival.
    pub fn laid(&mut self, curve: &Curve, spans: &[Span], player: bool) {
        self.news.push(News::Laid(curve.clone(), spans.to_vec(), player));
    }

    /// Track was taken up.
    pub fn gone(&mut self, curve: &Curve) {
        self.news.push(News::Gone(curve.clone()));
    }

    /// How much has come and gone, to forget what a rival only tried.
    pub fn heard(&self) -> usize {
        self.news.len()
    }

    pub fn forget(&mut self, since: usize) {
        self.news.truncate(since);
    }

    /// Half a cell of the cities' grids at the scale of a station.
    fn half(&self) -> f32 {
        self.models.spacing / CITY_SCALE * 0.5
    }

    /// The track laid and taken up since.
    fn hear(&mut self, world: &World, net: &Network) {
        if self.news.is_empty() {
            return;
        }
        let news = std::mem::take(&mut self.news);
        for t in &mut self.list {
            t.plot.full |= t.plot.hear(&news, world, net);
        }
        for y in &mut self.yards {
            // a yard looks over its ground only when that has it laid out again
            let was = std::mem::take(&mut y.plot.stale);
            y.plot.hear(&news, world, net);
            y.plot.full |= y.plot.stale;
            y.plot.stale |= was;
        }
    }

    /// Stations built, joined by a second track or made bigger (then it is the old building that
    /// is measured).
    fn see_stations(&mut self, net: &Network, loaded: bool) {
        let mut there = 0;
        for (s, st) in net.stations.iter().enumerate() {
            let Serves::City(c) = st.serves else { continue };
            there += 1;
            let over = !st.extra.is_empty();
            let kind = match self.stations.insert((st.owner, st.slot), (c, st.def.clone(), over)).filter(|old| old.0 == c) {
                Some((_, old, _)) if old.name != st.def.name => old,
                Some((_, _, was)) if was || !over => continue,
                _ => st.def.clone(),
            };
            let Some(f) = self.footings.get(&kind.name) else { continue };
            let area = if loaded { f.standing } else { f.raised[usize::from(over)] };
            let at = net.station_building(s);
            let yaw = net.station_heading(s) + if st.flip { FRAC_PI_2 } else { -FRAC_PI_2 };
            if let Some(town) = self.list.get_mut(c) {
                town.stations.push(([at[0], at[1]], yaw, area));
                (town.plot.stale, town.plot.full) = (true, true);
            }
        }
        if self.stations.len() > there {
            self.stations.retain(|&key, old| net.stations.iter().any(|s| (s.owner, s.slot) == key && s.serves == Serves::City(old.0)));
        }
    }

    /// Make way for the track being planned and for the depot at the cursor: the city it is for, its place and the way its track runs.
    pub fn plan(&mut self, world: &World, net: &Network, track: &[(Curve, Vec<Span>)], depot: Option<(usize, [f32; 2], f32)>) {
        self.hear(world, net);
        let track: Vec<_> = track.iter().map(|(c, s)| Clearance::new(&world.structures, c, s)).collect();
        let half = self.half();
        let depot = depot.and_then(|(city, at, h)| {
            Some((city, (at, h - FRAC_PI_2, self.footings.get(&world.new_station(Serves::City(city), 0).name)?.raised[0])))
        });
        for (i, t) in self.list.iter_mut().enumerate() {
            let over = depot.as_ref().filter(|d| d.0 == i).map(|d| move |p: [f32; 2]| stands_over(&d.1, half, p));
            if t.plot.plan(&track, over.as_ref().map(|f| f as &dyn Fn([f32; 2]) -> bool)) {
                // the ground of track laid just before is not looked over any more
                t.plot.full = false;
            }
        }
        for y in &mut self.yards {
            y.plot.plan(&track, None);
        }
    }

    /// Lay out again the cities and the yards something has changed in. Returns the ground this
    /// repainted.
    pub fn tick(&mut self, world: &mut World, net: &Network) -> Option<Rect> {
        self.tick_with(world, net, None)
    }

    pub(crate) fn tick_with(&mut self, world: &mut World, net: &Network, saved: Option<&Saved>) -> Option<Rect> {
        if let Some(s) = saved {
            self.rng = Lcg(s.rng);
            // Rural buildings and their yards are already in the saved industries.
            for y in &mut self.yards {
                y.plot.stale = false;
            }
        }
        self.hear(world, net);
        self.see_stations(net, false);
        let rect = union(self.tick_cities(world, saved), self.tick_yards(world));
        self.heights.copy_from_slice(&world.source);
        rect
    }

    fn tick_cities(&mut self, world: &mut World, saved: Option<&Saved>) -> Option<Rect> {
        let mut works = vec![Vec::new(); self.list.len()];
        for (k, ind) in world.industries.iter().enumerate() {
            if let Some(of) = ind.city.and_then(|c| works.get_mut(c)) {
                of.push(k);
            }
        }
        let (half, mut rect) = (self.half(), None);
        for (i, works) in works.iter().enumerate() {
            let counts = buildings(world, &world.cities[i]);
            let level = world.cities[i].level;
            let town = &mut self.list[i];
            if town.level != level {
                town.level = level;
                town.plan.draw_large(&self.models, counts, &mut self.rng);
                town.plot.stale = true;
            }
            town.plot.stale |= town.works != works.len();
            town.works = works.len();
            if !std::mem::take(&mut town.plot.stale) {
                continue;
            }
            let full = std::mem::take(&mut town.plot.full);
            let city = world.cities[i].clone();
            if full {
                let heights = town.plot.slopes(&self.heights, &world.source);
                let steep = STEEP.to_radians().cos();
                town.plot.ground =
                    town.plot.cells.iter().map(|&p| world.near_shore(p, SPACING) || world.facing_over(heights, p)[2] < steep).collect();
            }
            // Growth draws the large buildings anew. The slopes and station footprints
            // seen then can differ from those on the finished map.
            let saved = saved.and_then(|s| s.cities.get(i));
            if let Some(s) = saved {
                town.plan.draw_large(&self.models, counts, &mut Lcg(s.large_seed));
                town.blocked = s.blocked.cells();
                town.paved = s.paved.cells();
            } else {
                town.blocked = town.plot.taken();
                for (t, &p) in town.blocked.iter_mut().zip(&town.plot.cells) {
                    *t = *t || town.stations.iter().any(|b| stands_over(b, half, p));
                }
            }
            let mut taken = town.blocked.clone();
            let placed = cities::layout(&self.models, &town.plan, counts, self.models.landmark(&city), works.len(), &mut taken);
            if full && saved.is_none() {
                rect = union(rect, self.pave(i, &city, &taken, world));
            }
            for p in &placed {
                if let Some(k) = p.industry {
                    let (at, yaw) = stand(&city, p);
                    let ind = &mut world.industries[works[k]];
                    (ind.pos, ind.lot) = (at, Some((at, yaw)));
                }
            }
            let town = &mut self.list[i];
            if full || placed != town.placed {
                self.version += 1;
            }
            town.placed = placed;
        }
        rect
    }

    /// A rural site that opens later has to make room for existing track too.
    pub(crate) fn add_yard(&mut self, world: &World, net: &Network, of: usize) {
        let i = &world.industries[of];
        let mut plot = Plot::new(industries::yard_grid(i.pos), industries::YARD_REACH);
        plot.mark_track(world, net);
        self.yards.push(Yard { of, things: i.site.len(), plot });
    }

    fn tick_yards(&mut self, world: &mut World) -> Option<Rect> {
        let mut rect = None;
        for y in &mut self.yards {
            // one that grew looks over its ground too
            let things = world.industries[y.of].site.len();
            y.plot.stale |= things != y.things;
            y.plot.full |= things > y.things;
            y.things = things;
            if !std::mem::take(&mut y.plot.stale) {
                continue;
            }
            if std::mem::take(&mut y.plot.full) {
                let heights = y.plot.slopes(&self.heights, &world.source);
                y.plot.ground = industries::unfit(world, heights, y.of);
                industries::clear_face(world, y.of, &y.plot.ground, &mut |w, col, row| changed(w, &mut rect, col, row));
            }
            industries::lay_yard(world, y.of, &mut y.plot.taken());
        }
        rect
    }

    /// Stones under all that is `taken`, but for the bare ground, the track and its gravel; no trees or rocks there and right beside it.
    fn pave(&mut self, i: usize, city: &City, taken: &[bool], world: &mut World) -> Option<Rect> {
        let Town { plot, paved, .. } = &mut self.list[i];
        let built = |k: usize| taken[k] && !plot.ground[k] && !plot.track[k];
        let mut rect = None;
        let last = world.grid as i64 - 1;
        for (k, &p) in plot.cells.iter().enumerate() {
            let material = match (built(k), paved[k]) {
                (true, _) => CITY_STONE,
                (false, true) => CITY_LEFT,
                _ => continue,
            };
            paved[k] = material == CITY_STONE;
            let [col, row] = world.to_grid(p).map(|v| (v as i64).clamp(0, last) as usize);
            let (at, colour) = (world.index(col, row), MATERIALS[material as usize].0);
            if world.material[at] != GRAVEL && world.material[at] != colour {
                world.material[at] = colour;
                changed(world, &mut rect, col, row);
            }
        }
        let corners = cities::corners(&self.models, city, 16.0).zip(cities::corners(&self.models, city, 15.0));
        for (_, (low, high)) in corners.enumerate().filter(|&(k, _)| k / SIDE < SIDE - 1 && k % SIDE < SIDE - 1 && built(k)) {
            clear(world, low, high, &mut |w, col, row| changed(w, &mut rect, col, row));
        }
        rect
    }

    /// Every building but the industries: its model, where it stands and how it is turned.
    pub fn buildings<'a>(&'a self, world: &'a World) -> impl Iterator<Item = (usize, &'a str, [f32; 2], f32)> {
        world.cities.iter().zip(&self.list).enumerate().flat_map(move |(k, (city, town))| {
            town.placed.iter().filter_map(move |p| {
                let (at, yaw) = stand(city, p);
                Some((k, self.models.models.get(p.model)?.nif.as_str(), at, yaw))
            })
        })
    }

    /// Half the size of each city.
    pub fn halves(&self) -> Vec<f32> {
        self.list.iter().map(|t| cities::half_diagonal(&self.models, &t.placed)).collect()
    }
}

/// Where a building of `city` stands on the map and how it is turned.
fn stand(city: &City, p: &Placed) -> ([f32; 2], f32) {
    (city.at(p.centre), city.turn - p.rot as f32 * PI / 2.0)
}

/// A sample is not as the map has it: saves keep it, and the ground is to be drawn anew there.
fn changed(world: &mut World, rect: &mut Option<Rect>, col: usize, row: usize) {
    world.reshaped.insert(world.index(col, row));
    *rect = union(*rect, Some((col, col + 1, row, row + 1)));
}

/// No trees or rocks on the samples between two corners, nor on those right beside them; `touch`
/// is told of each that had some.
pub(crate) fn clear(world: &mut World, a: [f32; 2], b: [f32; 2], touch: &mut dyn FnMut(&mut World, usize, usize)) {
    let (a, b) = (world.to_grid(a), world.to_grid(b));
    let last = world.grid as i64 - 1;
    let span = |k: usize| {
        let (x, y) = (a[k].round_ties_even() as i64, b[k].round_ties_even() as i64);
        (x.min(y) - 1..=x.max(y) + 1).map(move |v| v.clamp(0, last) as usize)
    };
    for col in span(0) {
        for row in span(1) {
            let i = world.index(col, row);
            if world.clutter_tree.get(i).is_some_and(|&t| t != 0) || world.clutter_rock.get(i).is_some_and(|&r| r != 0) {
                (world.clutter_tree[i], world.clutter_rock[i]) = (0, 0);
                touch(world, col, row);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;
    use crate::landscape::Layout;
    use crate::world::install_dir;

    fn town_world() -> World {
        let n = 65 * 65;
        let city = City {
            name: "Town".into(),
            tag: String::new(),
            level: 0,
            first_level: 0,
            pos: [0.0; 2],
            landmark: None,
            start: true,
            turn: 0.0,
            songs: Vec::new(),
        };
        let kind = |size| cities::CityType { size, buildings: [1, 0, 12], ..Default::default() };
        let works = |ty| industries::Industry { ty, pos: city.pos, yaw: 0.0, level: 0, city: Some(0), site: vec![], lot: None, called: 0 };
        let factory = industries::IndustryType { in_city: true, ..Default::default() };
        let farm = industries::Industry { city: None, pos: [1300.0, 0.0], ..works(2) };
        World {
            grid: 65,
            heights: vec![120.0; n],
            source: vec![10; n],
            blend: vec![0; n],
            water: vec![0; n],
            material: vec![[0; 3]; n],
            tint: vec![[255; 3]; n],
            turns_per_month: smr_sim::MONTH_TICKS,
            city_types: vec![kind(0), kind(1)],
            industry_types: vec![factory.clone(), factory, Default::default()],
            industries: vec![works(0), works(1), farm],
            cities: vec![city],
            ..Default::default()
        }
    }

    fn open(g: &mut Game) {
        use cities::Kind::{Large, Small};
        let model = |kind, side| cities::BuildingModel { nif: String::new(), kind, height: 1, w: side, h: side, class: 0 };
        let models = CityModels {
            spacing: 100.0,
            models: vec![model(Large, 1), model(Large, 3), model(Small, 1)],
            large: vec![0, 1],
            small: vec![2],
            ..Default::default()
        };
        let depot = Footing { raised: [[0.0, -120.0, 340.0, 120.0]; 2], standing: [0.0, -120.0, 120.0, 120.0] };
        g.towns = Some(Towns::with_models(&g.world, &g.net, models, HashMap::from([("Depot".into(), depot)])));
        g.tend_towns();
    }

    fn reload(g: &Game, name: &str, old: bool) -> Game {
        let path = format!("{name}-{}.json", std::process::id());
        let path = Path::new(&path);
        g.save_game(path).unwrap();
        if old {
            let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            // Also check that a reader that doesn't know the field ignores it.
            file["unknown"] = file.as_object_mut().unwrap().remove("towns").unwrap();
            std::fs::write(path, serde_json::to_vec(&file).unwrap()).unwrap();
        }
        assert_eq!(Game::bad_save(path), None);
        let mut loaded = Game::load_game(town_world(), path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(serde_json::to_value(&loaded.world.industries).unwrap(), serde_json::to_value(&g.world.industries).unwrap());
        open(&mut loaded);
        loaded
    }

    fn same_town(g: &Game, loaded: &Game) {
        let places = |g: &Game| g.world.industries.iter().map(|i| (i.pos, i.stands())).collect::<Vec<_>>();
        assert_eq!(places(loaded), places(g));
        let (before, after) = (g.towns.as_ref().unwrap(), loaded.towns.as_ref().unwrap());
        assert_eq!(after.list[0].placed, before.list[0].placed);
        assert_eq!(serde_json::to_value(after.save()).unwrap(), serde_json::to_value(before.save()).unwrap());
        assert_eq!(serde_json::to_value(&loaded.net).unwrap(), serde_json::to_value(&g.net).unwrap());
        assert_eq!(loaded.world.material, g.world.material);
        for (a, b) in loaded.producers.iter().zip(&g.producers) {
            assert_eq!(a.pos, b.pos);
        }
    }

    #[test]
    fn factories_stay_put_after_a_city_grows_and_is_loaded() {
        let mut g = Game::new(town_world());
        open(&mut g);
        let first = g.world.industries[0].stands();
        g.set_city_level(0, 1);
        g.tend_towns();
        assert_ne!(g.world.industries[0].stands(), first);
        let loaded = reload(&g, "growth", false);
        same_town(&g, &loaded);
        same_town(&loaded, &reload(&loaded, "growth", false));

        // Without the plan a grown city starts its draws over, as before.
        let old = reload(&g, "growth", true);
        assert_eq!(old.world.industries[0].stands(), first);
        same_town(&old, &reload(&old, "growth", false));
    }

    #[test]
    fn a_depot_keeps_the_room_it_had_when_built() {
        let mut g = Game::new(town_world());
        open(&mut g);
        g.net.build_station_for(&g.world, [150.0, 500.0], 0.0, Serves::City(0)).unwrap();
        g.towns.as_mut().unwrap().laid(&g.net.pieces[0].curve, &[], true);
        g.tend_towns();
        let curve = &g.net.pieces[0].curve;
        let depot = g.towns.as_ref().unwrap().list[0].stations[0];
        assert!(under(&g, 0).iter().all(|&p| !stands_over(&depot, 0.0, p) && nearest_point(curve, p).1 > 85.0));
        let loaded = reload(&g, "depot", false);
        same_town(&g, &loaded);
        same_town(&loaded, &reload(&loaded, "depot", false));
        let old = reload(&g, "depot", true);
        assert_ne!(under(&old, 0), under(&g, 0));
    }

    #[test]
    fn track_being_planned_at_save_time_moves_neither_factory_nor_farm_on_load() {
        let mut g = Game::new(town_world());
        open(&mut g);
        let curve = Curve::new([-600.0, 200.0, 120.0], 0.0, [1900.0, 200.0, 120.0], 0.0).unwrap();
        g.plan_towns(&[(curve, vec![])], None);
        g.tend_towns();
        assert_ne!(g.world.industries[2].at(), g.world.industries[2].pos);
        same_town(&g, &reload(&g, "planned", false));
    }

    /// The cells the buildings of city `i` stand on: those round the middle of each.
    fn under(g: &Game, i: usize) -> Vec<[f32; 2]> {
        let (t, city) = (g.towns.as_ref().unwrap(), &g.world.cities[i]);
        let mut out = Vec::new();
        for p in &t.list[i].placed {
            let cells = t.models.models.get(p.model).map_or(2, |m| m.w.min(m.h));
            let (at, far) = (city.at(p.centre), cells as f32 * t.models.spacing * 0.5);
            out.extend(t.list[i].plot.cells.iter().filter(|c| (c[0] - at[0]).hypot(c[1] - at[1]) < far - 1.0));
        }
        out
    }

    fn sample(world: &World, p: [f32; 2]) -> usize {
        let [col, row] = world.to_grid(p).map(|v| v as usize);
        world.index(col, row)
    }

    /// After a takeover a railroad may have two stations of different levels in a city. Each is seen
    /// once: a city laid out anew in every frame took more and more time for it.
    #[test]
    #[ignore = "needs the original game"]
    fn two_stations_of_a_railroad_are_told_apart() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.open_towns(&install);
        g.start_cities(None);
        g.tend_towns();
        let first = g.net.stations.iter().find(|s| s.owner == 0).unwrap().clone();
        let Serves::City(c) = first.serves else { panic!("{}", first.name) };
        let kind = g.world.depots.all().find(|d| !d.annex && d.name != first.def.name).unwrap().clone();
        let seen = |g: &Game| g.towns.as_ref().map(|t| (t.version, t.list[c].stations.len())).unwrap();
        let before = seen(&g).1;
        g.net.stations.push(crate::network::Station { slot: g.net.free_slot(0), def: kind, ..first });
        g.tend_towns();
        let after = seen(&g);
        assert_eq!(after.1, before + 1);
        g.tend_towns();
        assert_eq!(seen(&g), after);
    }

    /// Much as in a save of 1.0, six ticks into a game on the map of the same seed; its yards and houses
    /// stand a little otherwise.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_game_is_the_original_s() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        // (the patch has another terminal)
        let _version = crate::files::First::version();
        // (and its industries stand by the rule of 1.0)
        let world = World::load_layout(&install, "US_East", Layout { seed: 0x29e1_300e, apart: false, ..Layout::default() }).unwrap();
        let count = |m: u8, g: &Game| g.world.material.iter().filter(|&&x| x == MATERIALS[m as usize].0).count();
        let mut g = Game::new(world);
        let home = g.world.cities.iter().position(|c| c.name == "Dover").unwrap();
        g.open_towns(&install);
        g.start_cities(Some(home));
        g.tend_towns();
        let some = |plane: &[u8]| plane.iter().filter(|&&v| v != 0).count();
        let near = |n: usize, save: usize| assert!(n.abs_diff(save) * 100 <= save * 11, "{n}, not {save}");
        near(count(crate::terrain_mat::ROAD, &g), 719);
        near(count(CITY_STONE, &g), 1469);
        near(some(&g.world.clutter_tree), 50820);
        near(some(&g.world.clutter_rock), 3046);

        // houses stand on stones, no tree or rock between them
        for p in under(&g, home) {
            let i = sample(&g.world, p);
            // (gravel beside the start track stays)
            assert!([MATERIALS[CITY_STONE as usize].0, GRAVEL].contains(&g.world.material[i]), "{p:?}");
            assert_eq!((g.world.clutter_tree[i], g.world.clutter_rock[i]), (0, 0), "{p:?}");
        }

        // they make way for track that is only planned, and come back when it is not laid
        let before = g.towns.as_ref().unwrap().list[home].placed.clone();
        let city = g.world.cities[home].clone();
        let line = [-900.0, 900.0].map(|x| city.at([x, 300.0]));
        let h = (line[1][1] - line[0][1]).atan2(line[1][0] - line[0][0]);
        let [a, b] = line.map(|p| [p[0], p[1], g.world.height_at(p)]);
        let curve = Curve::new(a, h, b, h).unwrap();
        let on_track = |p: [f32; 2]| nearest_point(&curve, p).1 < 85.0;
        assert!(under(&g, home).iter().any(|&p| on_track(p)));
        g.plan_towns(&[(curve.clone(), Vec::new())], None);
        g.tend_towns();
        assert!(!under(&g, home).iter().any(|&p| on_track(p)));
        assert!(g.towns.as_ref().unwrap().list[home].placed.len() > before.len() / 2);
        g.plan_towns(&[], None);
        g.tend_towns();
        assert_eq!(g.towns.as_ref().unwrap().list[home].placed, before);

        // so with the depot at the cursor
        let at = city.at([-300.0, -300.0]);
        let depot = (at, city.turn - FRAC_PI_2, g.towns.as_ref().unwrap().footings["Depot"].raised[0]);
        assert!(under(&g, home).iter().any(|&p| stands_over(&depot, 0.0, p)));
        g.plan_towns(&[], Some((home, at, city.turn)));
        g.tend_towns();
        assert!(!under(&g, home).iter().any(|&p| stands_over(&depot, 0.0, p)));
        g.plan_towns(&[], None);
        g.tend_towns();
        assert_eq!(g.towns.as_ref().unwrap().list[home].placed, before);

        // and more of them when the city grows
        let version = g.towns.as_ref().unwrap().version;
        g.world.cities[home].level = 3;
        g.tend_towns();
        let t = g.towns.as_ref().unwrap();
        assert!(t.version > version && t.list[home].placed.len() > before.len());
    }
}
