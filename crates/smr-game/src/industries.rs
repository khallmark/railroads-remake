//! Industries placed at scenario start as the game does: city industries
//! assigned to shuffled cities, rural ones dropped at random points at a set distance
//! from a consumer, then terrain stamps (farm fields, yards) pressed into the map.

use crate::cities::Lcg;
use crate::network::Grid;
use crate::producers::Owner;
use crate::world::{RecipeDef, SPACING, World, read_xml};
use anyhow::Result;
use std::path::Path;
use std::sync::LazyLock;

#[cfg_attr(test, derive(Default))]
#[derive(Clone, Debug)]
pub struct IndustryType {
    pub name: String,
    /// `szModel` (a .kfm naming the NIF).
    pub kfm: String,
    /// `szGrowKFM`: the model shown while it grows.
    pub grow: Option<String>,
    /// Model scale: |fScale| * 1.75.
    pub scale: f32,
    /// |fScale| * 1.75 for every model: the game measures the box before laying out the site.
    pub own_scale: f32,
    pub in_city: bool,
    pub coastal: bool,
    pub mountainous: bool,
    /// Grain grows around it.
    pub fields: bool,
    /// `<Locations>`: fixed places (position, clockwise degrees, level, city name or empty).
    pub locations: Vec<([f32; 2], f32, u32, String)>,
    pub stamp: Option<String>,
    /// `szSecondaryModel` (.kfm) placed around the industry by its site object.
    pub secondary: Option<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// `<Production>` resources (ratio defaults to 1.0; storage is 4·(L+1+InCity)).
    pub recipes: Vec<RecipeDef>,
    /// `iCost`: price to build one in a city (−1 = cannot be built).
    pub cost: i64,
    /// `<DisplayNames>`: an industry outside the cities is called one of these, after the nearest
    /// city (`@CITY`).
    pub names: Vec<String>,
    /// `szReportImage`: its picture in the Industries report.
    pub picture: Option<String>,
    /// `szAuctionImage`: its picture in the auction window.
    pub auction: Option<String>,
    /// `szIcon`: its 32 px picture.
    pub icon: Option<String>,
    /// Half the 3D diagonal of the model bounding box at game scale (station catchment).
    pub half_diag: f32,
    /// The model's box from above at |fScale| * 1.75 (min x, min y, max x, max y): no track there.
    pub bounds: [f32; 4],
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Industry {
    pub ty: usize,
    /// Where it is for the payments and the rivals' plans: the middle of its yard, or its building in
    /// a city, from the first time that is laid out (since version 1.1).
    pub pos: [f32; 2],
    pub yaw: f32,
    pub level: u32,
    pub city: Option<usize>,
    /// Secondary models (stockpiles, derricks, cows) around a rural industry.
    pub site: Vec<SiteEntry>,
    /// Where its building stands and how it is turned: laid out by its city, or beside what is in the
    /// way in its own yard. A mine or a fishery has none, it stays at `pos`.
    #[serde(default)]
    pub lot: Option<([f32; 2], f32)>,
    /// Which of its type's names it bears.
    #[serde(default)]
    pub called: u32,
}

impl Industry {
    /// Where its building stands and its yaw; None of one its city has not laid out yet.
    pub fn stands(&self) -> Option<([f32; 2], f32)> {
        self.lot.or_else(|| self.city.is_none().then_some((self.pos, self.yaw)))
    }

    /// Where it is for all else: at its building.
    pub fn at(&self) -> [f32; 2] {
        self.stands().map_or(self.pos, |s| s.0)
    }
}

/// The industry whose building's box `p` is in.
pub fn building_at(world: &World, p: [f32; 2]) -> Option<&Industry> {
    world.industries.iter().find(|i| {
        let Some((at, yaw)) = i.stands() else { return false };
        let b = world.industry_types[i.ty].bounds;
        let (dx, dy) = (p[0] - at[0], p[1] - at[1]);
        // farther than its farthest corner
        if dx * dx + dy * dy > (b[0].abs().max(b[2].abs()).powi(2) + b[1].abs().max(b[3].abs()).powi(2)) * 1.01 + 1.0 {
            return false;
        }
        let (s, c) = yaw.sin_cos();
        let (x, y) = (dx * c + dy * s, dy * c - dx * s);
        x >= b[0] && x < b[2] && y >= b[1] && y < b[3]
    })
}

/// One secondary model of an industry site.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SiteEntry {
    pub pos: [f32; 2],
    /// Radians.
    pub yaw: f32,
    /// The cell (row, column) its search for a place starts from and its cells each way; missing
    /// in older saves.
    #[serde(default)]
    from: Option<([i64; 2], i64)>,
}

/// Site grid: 60×60 cells of 60 units, the industry at the
/// corner of cell (30, 30). Rows run along world x, columns along world y.
const SITE: usize = 60;
const CELL: f32 = 60.0;
/// Secondary model scale (f64), without fScale.
pub const SITE_SCALE: f32 = 1.5;
/// Track that passes this close to an industry matters to its yard.
pub const YARD_REACH: f32 = 1800.0 * std::f32::consts::SQRT_2;
/// The ground of the industry's own building: its first cell and its cells each way.
const MAIN: ([i64; 2], i64) = ([26, 26], 8);

impl SiteEntry {
    /// The `k`th thing of a yard by the dice `rand` (0..=n): the way it is turned, the way it lies
    /// (a quarter each in turn) and how far. When a yard grows it is known what lies there: a
    /// fishery's nets take four cells each way, ore and coal lie nearer to the mine.
    pub fn drawn(ty: &IndustryType, at: [f32; 2], k: usize, grows: bool, rand: &mut dyn FnMut(u32) -> u32) -> Self {
        let degree = std::f64::consts::PI as f32 / 180.0;
        let yaw = -(rand(360) as f32 * degree);
        let way = ((k & 3) * 90) as f32 * degree + rand(90) as f32 * degree;
        if grows && ty.coastal {
            rand(800);
        }
        let far = if grows && ty.mountainous { rand(1000) as f32 * 0.5 } else { (rand(800) + 200) as f32 };
        let cell = |v: f64| ((v as f32 * far) as i64 + 1800) / 60;
        let from = [cell((way as f64).cos()), cell((way as f64).sin())];
        let side = if grows && ty.coastal { 4 } else { 2 };
        Self { pos: middle(at, from, side), yaw, from: Some((from, side)) }
    }
}

/// The middle of `side` cells each way from `cell` on.
fn middle(at: [f32; 2], cell: [i64; 2], side: i64) -> [f32; 2] {
    std::array::from_fn(|k| at[k] + (cell[k] as f32 - 30.0 + side as f32 * 0.5) * CELL)
}

/// The cells of the yard around `at`.
pub fn yard_grid(at: [f32; 2]) -> Grid {
    Grid { at, turn: 0.0, scale: 1.0, side: SITE, step: CELL, around: 2 }
}

/// Cells in the yard of industry `i` where the ground itself lets nothing stand; its slopes are those of the height bytes `heights`.
pub fn unfit(world: &World, heights: &[u8], i: usize) -> Vec<bool> {
    let ind = &world.industries[i];
    let ty = &world.industry_types[ind.ty];
    let flat = |p: [f32; 2]| world.facing_over(heights, p)[2];
    let fit = |k: usize, p: [f32; 2]| {
        if ty.coastal {
            world.height_at(p) <= 576.0
        } else if ty.mountainous {
            // coal and ore stick to the steep face behind the mine
            let far = ((k / SITE) as f32 - 30.0).hypot((k % SITE) as f32 - 30.0) * CELL;
            world.height_at(p) > 600.0 && flat(p) <= 45f32.to_radians().cos() && far <= 600.0
        } else {
            !world.near_shore(p, SPACING) && flat(p) >= 30f32.to_radians().cos()
        }
    };
    yard_grid(ind.pos).cells().enumerate().map(|(k, p)| !fit(k, p)).collect()
}

/// No trees or rocks on the face behind a mine; `touch` is
/// told of each sample that had some.
pub fn clear_face(world: &mut World, i: usize, unfit: &[bool], touch: &mut dyn FnMut(&mut World, usize, usize)) {
    if !world.industry_types[world.industries[i].ty].mountainous {
        return;
    }
    let at = world.industries[i].pos;
    for k in (0..SITE * SITE).filter(|&k| !unfit[k] && k / SITE < SITE - 1 && k % SITE < SITE - 1) {
        let low = middle(at, [k / SITE, k % SITE].map(|v| v as i64), -1);
        crate::towns::clear(world, low, low.map(|v| v + 3.0 * CELL), touch);
    }
}

/// Lay out the yard of industry `i` on the cells not `taken` (1.1): its own building, but for a mine or a fishery, which stay in the middle, then all
/// that stands around it, each at the free place nearest to where it starts. What finds none stays
/// where it was. All of it is `taken` afterwards.
pub fn lay_yard(world: &mut World, i: usize, taken: &mut [bool]) {
    static STEPS: LazyLock<Vec<[i64; 2]>> = LazyLock::new(|| crate::cities::steps(SITE as i64));
    let ty = &world.industry_types[world.industries[i].ty];
    let (stays, steep) = (ty.coastal || ty.mountainous, ty.mountainous);
    let at = world.industries[i].pos;
    let mut stand = |start: [i64; 2], side: i64, search: bool| {
        let all = |[r, c]: [i64; 2]| (0..side * side).map(move |k| ((r + k / side) * SITE as i64 + c + k % side) as usize);
        // (never in the last row and column)
        let free = |p: &[i64; 2]| p.iter().all(|&v| v >= 0 && v + side < SITE as i64) && all(*p).all(|k| !taken[k]);
        let cell = if search { STEPS.iter().map(|s| [start[0] + s[0], start[1] + s[1]]).find(free)? } else { start };
        all(cell).for_each(|k| taken[k] = true);
        Some(middle(at, cell, side))
    };
    let main = stand(MAIN.0, MAIN.1, !stays).filter(|_| !stays);
    let mut site = std::mem::take(&mut world.industries[i].site);
    for e in &mut site {
        let (from, side) = *e.from.get_or_insert_with(|| (std::array::from_fn(|k| ((e.pos[k] - at[k]) / CELL + 29.25).round() as i64), 2));
        if let Some(p) = stand(from, side, true) {
            e.pos = p;
            if steep {
                // +Y into the slope
                let up = world.facing_at(p);
                e.yaw = up[0].atan2(-up[1]);
            }
        }
    }
    let ind = &mut world.industries[i];
    ind.site = site;
    if let Some(p) = main {
        ind.lot = Some((p, 0.0));
    }
}

/// Scenario industry types, in RRT_Industries.xml order and then those only the scenario has, or in that of
/// the original's table (`exact`).
/// A field the scenario gives replaces the general one, its `<Production>` as a whole.
pub fn load_types(install: &Path, scenario: &Path, exact: bool) -> Result<Vec<IndustryType>> {
    let scen = read_xml(scenario)?;
    let common = crate::lists::with_scenario(install, "RRT_Industries.xml", Some(&scen.tree))?;
    let wanted: Vec<String> = scen
        .tree
        .child("Industries")
        .map(|l| l.named("RRTIndustry").filter_map(|i| i.value("szName")).map(str::to_string).collect())
        .unwrap_or_default();
    let own: Vec<_> = scen.tree.child("Industries").map(|l| l.named("RRTIndustry").collect()).unwrap_or_default();
    let mut found = Vec::new();
    common.descendants("RRTIndustry", &mut found);
    let mut out = Vec::new();
    for t in found {
        let Some(name) = t.value("szName") else { continue };
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let own = own.iter().find(|i| i.value("szName") == Some(name)).copied();
        let value = |k: &str| own.and_then(|o| o.value(k)).filter(|v| !v.is_empty()).or_else(|| t.value(k));
        let flag = |k: &str| value(k).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut recipes = Vec::new();
        if let Some(p) = own.and_then(|o| o.child("Production")).or_else(|| t.child("Production")) {
            for r in p.named("Resource") {
                recipes.push(RecipeDef::parse(r, 1.0)?);
                for (k, list) in [("Input", &mut inputs), ("Output", &mut outputs)] {
                    if let Some(v) = r.value(k).filter(|v| !v.is_empty() && *v != "None")
                        && !list.iter().any(|x| x == v)
                    {
                        list.push(v.to_string());
                    }
                }
            }
        }
        let mut locations = Vec::new();
        if let Some(l) = own.and_then(|o| o.child("Locations")) {
            for p in l.named("Location") {
                let num = |k: &str| p.number::<f32>(k).ok().flatten().unwrap_or(0.0);
                // (the editor has written some that are nowhere)
                let Ok(at) = smr_map::city_world_xy_single([num("StartX") as i32, num("StartY") as i32], crate::world::SPACING) else {
                    continue;
                };
                let city = p.value("InCity").unwrap_or_default().to_string();
                locations.push((at, num("Rotation"), num("Size") as u32, city));
            }
        }
        let rural = !flag("bInCity") && !flag("bIsCoastal") && !flag("bIsMountainous");
        out.push(IndustryType {
            name: name.to_string(),
            kfm: value("szModel").unwrap_or_default().to_string(),
            grow: value("szGrowKFM").filter(|s| !s.is_empty()).map(str::to_string),
            // laying out the site gives ordinary rural models the scale of site models
            scale: if rural { SITE_SCALE } else { value("fScale").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(1.0).abs() * 1.75 },
            in_city: flag("bInCity"),
            coastal: flag("bIsCoastal"),
            mountainous: flag("bIsMountainous"),
            fields: flag("bHasFields"),
            locations,
            stamp: value("szTerrainmap").filter(|s| !s.is_empty()).map(str::to_string),
            secondary: value("szSecondaryModel").filter(|s| !s.is_empty()).map(str::to_string),
            inputs,
            outputs,
            recipes,
            half_diag: 0.0,
            bounds: [0.0; 4],
            own_scale: value("fScale").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(1.0).abs() * 1.75,
            cost: value("iCost").and_then(|v| v.trim().parse().ok()).unwrap_or(-1),
            picture: value("szReportImage").map(|v| v.trim().to_string()),
            auction: value("szAuctionImage").map(|v| v.trim().to_string()),
            icon: t.child("szIcon").and_then(|i| i.value("szFile")).map(|v| v.trim().to_string()),
            names: t
                .child("DisplayNames")
                .map(|d| d.named("szDisplayName").map(|n| n.text.trim().to_string()).collect())
                .unwrap_or_default(),
        });
    }
    if exact {
        // the table holds every type, those the scenario leaves out are taken off again; its order goes
        // by how many there are, and saved games know a type by its place
        let table = crate::lists::with_scenario_alone(install, "RRT_Industries.xml", Some(&scen.tree))?;
        let mut all = Vec::new();
        table.descendants("RRTIndustry", &mut all);
        let mut names: Vec<&str> = all.iter().filter_map(|t| t.value("szName")).collect();
        // Patch 1.1 strikes the fort off, which no scenario has. It is counted all the same: a seed
        // gives one map and a type has one number, which saved games hold, on every copy of the game.
        if !names.contains(&"Fort") {
            names.push("Fort");
        }
        let order = crate::tables::order(&names);
        out.sort_by_key(|t: &IndustryType| order.iter().position(|o| *o == t.name));
    }
    Ok(out)
}

/// `rand_int(n) = trunc(r*(n+1)/32768)`.
fn rand_int(rng: &mut Lcg, n: u32) -> u32 {
    (rng.next() as f32 * (n + 1) as f32 / 32768.0) as u32
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Two industries clash in one city when one consumes what the other makes or they
/// share an input.
fn clashes(a: &IndustryType, b: &IndustryType) -> bool {
    let any = |x: &[String], y: &[String]| x.iter().any(|v| y.contains(v));
    any(&a.outputs, &b.inputs) || any(&a.inputs, &b.outputs) || any(&a.inputs, &b.inputs)
}

/// Sample distance (in samples) to the shoreline for land; water samples count as 0.
pub(crate) fn shore_distance(world: &World, exact: bool) -> Vec<u32> {
    let mut d = vec![u32::MAX; world.grid * world.grid];
    let mut queue = std::collections::VecDeque::new();
    let wet = |c, r| if exact { world.flooded(c, r) } else { world.is_wet(c, r) };
    for r in 0..world.grid {
        for c in 0..world.grid {
            if wet(c, r) {
                d[world.index(c, r)] = 0;
                queue.push_back((c, r));
            }
        }
    }
    while let Some((c, r)) = queue.pop_front() {
        let here = d[world.index(c, r)];
        for (dc, dr) in [(-1i64, -1i64), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (nc, nr) = (c as i64 + dc, r as i64 + dr);
            if nc < 0 || nr < 0 || nc >= world.grid as i64 || nr >= world.grid as i64 {
                continue;
            }
            let k = world.index(nc as usize, nr as usize);
            if d[k] == u32::MAX {
                d[k] = here + 1;
                queue.push_back((nc as usize, nr as usize));
            }
        }
    }
    d
}

/// Whether 1.0 has a place over the `sea`: it goes by the plane through three samples around it, each
/// the higher of ground and water, so one dry one is enough.
fn first_dry(world: &World, p: [f32; 2], sea: f32) -> bool {
    let g = world.to_grid(p);
    let ([c, r], [fx, fy]) = (g.map(|x| x as usize), g.map(f32::fract));
    let z = |c: usize, r: usize| world.heights[world.index(c, r)].max(world.water_level(c, r));
    let (near, far) = (z(c, r), z(c + 1, r + 1));
    let h = if fx >= fy {
        let side = z(c + 1, r);
        near + (side - near) * fx + (far - side) * fy
    } else {
        let side = z(c, r + 1);
        near + (far - side) * fx + (side - near) * fy
    };
    h > sea
}

/// Up to 18 rays from `from`, 20° apart, in steps of 25; a ray
/// counts once it has run 40 steps over water and open water lies on one side of its first wet
/// point: more than 7 of 24 directions in a row, before one that is closed. The search keeps to
/// the playable area. Returns whether it did; `at` (that point) and `yaw` (the middle of the open side,
/// clockwise) are written at the first wet step of every ray, as the game does.
fn find_coast(world: &World, from: [f32; 2], rng: &mut Lcg, at: &mut Option<[f32; 2]>, yaw: &mut f32) -> bool {
    let half = world.map_half();
    let inside = |p: [f32; 2]| p[0] > -half && p[0] < half && p[1] > -half && p[1] < half;
    let sea = world.water_level(0, 0);
    let dry = |p: [f32; 2]| if world.layout.apart { world.surface_at(p).0 > sea } else { first_dry(world, p, sea) };
    let ray = |a: f32| [a.sin(), a.cos()]; // clockwise from +Y
    let start = rng.next() as f32 * std::f32::consts::TAU / 32768.0;
    for turn in 0..18 {
        let a = start + turn as f32 * 20f32.to_radians();
        let d = ray(a);
        let mut wet = 0;
        for i in 0..(half * 2.0 * 0.04).round() as i32 {
            let p = [from[0] + d[0] * 25.0 * i as f32, from[1] + d[1] * 25.0 * i as f32];
            if !inside(p) {
                break;
            }
            if dry(p) {
                wet = 0;
                continue;
            }
            if wet == 0 {
                *at = Some(p);
                *yaw = a;
            }
            wet += 1;
            if wet < 40 {
                continue;
            }
            let Some(s) = *at else { continue };
            let mut run = 0;
            for k in 0..24 {
                let e = ray((k + 1) as f32 * 15f32.to_radians());
                // 12 points over 1000 units; the edge of the area counts as open water
                let open = (0..12)
                    .map(|j| [s[0] + e[0] * 1000.0 / 12.0 * j as f32, s[1] + e[1] * 1000.0 / 12.0 * j as f32])
                    .take_while(|&q| inside(q))
                    .all(|q| !dry(q));
                if open {
                    run += 1;
                } else {
                    if run > 7 {
                        *yaw = (k as f32 - run as f32 * 0.5) * 15f32.to_radians();
                        return true;
                    }
                    run = 0;
                }
            }
        }
    }
    false
}

/// The name a new industry gets.
fn draw_name(rng: &mut Lcg, t: &IndustryType) -> u32 {
    if t.names.is_empty() { 0 } else { rand_int(rng, t.names.len() as u32 - 1) }
}

/// The places given by the scenario, only the names random.
fn place_fixed(world: &World, types: &[IndustryType], rng: &mut Lcg) -> Vec<Industry> {
    let mut out = Vec::new();
    // the scenario's places lie further apart on a larger map
    let k = world.spread();
    let region = if world.layout.regional && world.layout.manhattan { crate::geography::region(&world.files.folder) } else { None };
    for (ti, t) in types.iter().enumerate() {
        for (at, turn, level, city) in &t.locations {
            let city = crate::world::city_tagged(&world.cities, city);
            let called = draw_name(rng, t);
            out.push(Industry {
                ty: ti,
                pos: if let Some(delta) = city.and_then(|id| region?.factory_offset(&world.cities[id], k)) {
                    [(at[0] + delta[0]) * k, (at[1] + delta[1]) * k]
                } else {
                    at.map(|v| v * k)
                },
                yaw: -turn.to_radians(),
                level: *level,
                city,
                site: Vec::new(),
                lot: None,
                called,
            });
        }
    }
    out
}

/// What stands in the yard of a new industry: 4·(level + 1) things.
fn first_site(rng: &mut Lcg, ty: &IndustryType, level: u32) -> Vec<SiteEntry> {
    let n = if ty.secondary.is_some() { 4 * (level as usize + 1) } else { 0 };
    (0..n).map(|k| SiteEntry::drawn(ty, [0.0; 2], k, false, &mut |n| rand_int(rng, n))).collect()
}

/// the original (in 1.1). What stands in their yards is laid out
/// once the ground is final.
pub fn place(world: &World, types: &[IndustryType], rng: &mut Lcg) -> Vec<Industry> {
    let crate::landscape::Layout { exact, apart, last_try, on_map, .. } = world.layout;
    if types.iter().any(|t| !t.locations.is_empty()) {
        let mut out = place_fixed(world, types, rng);
        for i in out.iter_mut().filter(|i| i.city.is_none()) {
            i.site = first_site(rng, &types[i.ty], i.level);
        }
        return out;
    }
    let mut out: Vec<Industry> = Vec::new();
    let n_cities = world.cities.len();
    // a map stretched by `bigmap` gets more of them (ours)
    let richness = crate::bigmap::richness(world.layout.size);
    // phase 1: city industries, each type three times
    let mut used = vec![false; n_cities];
    // shuffled on from industry to industry, never put back in order
    let mut order: Vec<usize> = (0..n_cities).collect();
    for (ti, t) in types.iter().enumerate().filter(|(_, t)| t.in_city) {
        for _ in 0..(3.0 * richness).round() as usize {
            if n_cities == 0 {
                break;
            }
            if !exact {
                order.sort_unstable();
            }
            for i in 0..n_cities {
                let j = (n_cities as f32 * rng.next() as f32 / 32768.0) as usize;
                order.swap(i, j);
            }
            if used.iter().all(|&u| u) {
                used.iter_mut().for_each(|u| *u = false);
            }
            let ok = |c: usize| !out.iter().filter(|i| i.city == Some(c)).any(|i| clashes(&types[i.ty], t));
            let Some(&city) = order.iter().find(|&&c| !used[c] && ok(c)) else { continue };
            used[city] = true;
            let called = draw_name(rng, t);
            let cp = world.cities[city].pos;
            // beside the city; the second one on the other side, the third above
            let mut pos = [cp[0] + 250.0, cp[1] - 50.0 + (rng.next() as f32 * 101.0 / 32768.0).trunc()];
            let taken = |p: [f32; 2]| out.iter().any(|i| dist(i.pos, p) < 150.0);
            if exact && taken(pos) {
                pos[0] = cp[0] - 250.0;
                if taken(pos) {
                    pos[1] = cp[1] + 250.0;
                }
            }
            out.push(Industry { ty: ti, pos, yaw: 0.0, level: 0, city: Some(city), site: Vec::new(), lot: None, called });
        }
    }
    // phase 2: rural industries near a consumer
    let shore = shore_distance(world, exact);
    let near_shore = |p: [f32; 2]| {
        let g = world.to_grid(p).map(|v| if exact { v } else { v.round() }.clamp(0.0, (world.grid - 1) as f32) as usize);
        (750.0 / 64.0) >= shore[world.index(g[0], g[1])] as f32
    };
    let w = (0.9f32 * 0.7 * (world.grid - 1) as f32 * 64.0) as u32;
    // no place beyond the edge of the map in play
    let half = if on_map { world.map_half() } else { (world.grid - 1) as f32 * crate::world::SPACING / 2.0 };
    // within `reach` of a city, counted from about its edge
    let beside = |c: &crate::world::City, p: [f32; 2], reach: f32| {
        let up = world.height_at(c.pos) - world.height_at(p);
        dist(c.pos, p).powi(2) + up * up - (100.0 * c.level as f32 + 300.0).powi(2) < reach * reach
    };
    for pass in 0..(4.0 * richness).round() as usize {
        for (ti, t) in types.iter().enumerate().filter(|(_, t)| !t.in_city) {
            // the game makes one just to look at its type, then the real one (the things on its lot first, then its name)
            let create = |rng: &mut Lcg, level: u32| {
                if exact {
                    return (first_site(rng, t, level), draw_name(rng, t));
                }
                let name = draw_name(rng, t);
                (first_site(rng, t, level), name)
            };
            if exact {
                create(rng, 0);
            }
            let mut yaw = rng.next() as f32 * std::f32::consts::TAU / 32768.0;
            let level = (rng.next() as f32 * 3.0 / 32768.0) as u32;
            let (site, called) = create(rng, level);
            let Some(first_out) = t.outputs.first() else { continue };
            // since 1.1 the buyer may also be a city; their kinds are numbered after those of industries
            let towns = world.cities.iter().filter(|_| apart).map(|c| (c.pos, types.len() + c.level as usize));
            let all: Vec<([f32; 2], usize)> = towns.chain(out.iter().map(|i| (i.pos, i.ty))).collect();
            let takes = |kind: usize| match types.get(kind) {
                Some(i) => i.inputs.contains(first_out),
                None => world
                    .city_type((kind - types.len()) as u32)
                    .is_some_and(|c| c.recipes.iter().any(|r| r.input.as_ref() == Some(first_out))),
            };
            let candidates: Vec<([f32; 2], usize)> = all.iter().copied().filter(|x| takes(x.1)).collect();
            if candidates.is_empty() {
                continue;
            }
            let (from, partner_ty) = candidates[pass % candidates.len()];
            let tries = if apart { 1500 } else { 1000 + !exact as u32 } + last_try as u32;
            let over = |k: u32| last_try && k + 1 == tries;
            if t.coastal {
                let mut coast = None;
                for k in 1..tries {
                    find_coast(world, from, rng, &mut coast, &mut yaw);
                    yaw += (rng.next() as f32 * 60.0 / 32768.0 + 150.0).to_radians();
                    if over(k) {
                        break;
                    }
                    let Some(p) = coast else { continue };
                    let kf = k as f32;
                    if all.iter().any(|x| dist(x.0, p) < if apart { 2300.0 } else { 2000.0 } - 0.5 * kf)
                        || !out.iter().any(|i| i.ty == partner_ty && dist(i.pos, p) < 12000.0 + kf)
                    {
                        continue;
                    }
                    out.push(Industry { ty: ti, pos: p, yaw: -yaw, level, city: None, site, lot: None, called });
                    break;
                }
                continue;
            }
            for k in 1..tries {
                let kf = k as f32;
                let p = if apart {
                    // some way off the buyer, farther with every try
                    let (off, turn) = (1500.0 + 1.5 * kf, |rng: &mut Lcg| rng.next() as f32 / 32768.0);
                    let (s, c) = (turn(rng) * std::f32::consts::TAU).sin_cos();
                    let off = off + off * turn(rng);
                    [from[0] + off * c, from[1] + off * s]
                } else {
                    let x = rand_int(rng, w) as f32 - (w / 2) as f32;
                    [x, rand_int(rng, w) as f32 - (w / 2) as f32]
                };
                if over(k) {
                    break;
                }
                if p.iter().any(|v| v.abs() >= half) {
                    continue;
                }
                let crowded = out.iter().any(|i| dist(i.pos, p) < 2000.0 - 0.5 * kf);
                let partner_d = all.iter().filter(|x| x.1 == partner_ty).map(|x| dist(x.0, p)).fold(f32::MAX, f32::min);
                if crowded || partner_d < 5000.0 - kf || partner_d > if apart { 12_000.0 } else { 5000.0 } + kf {
                    continue;
                }
                if apart && world.cities.iter().any(|c| beside(c, p, 3000.0 - kf / 3.0)) {
                    continue;
                }
                if world.height_at(p) > 1000.0 + 0.5 * kf || near_shore(p) {
                    continue;
                }
                out.push(Industry {
                    ty: ti,
                    pos: p,
                    // the game turns clockwise, we the other way
                    yaw: if exact { -yaw } else { yaw },
                    level,
                    city: None,
                    site,
                    lot: None,
                    called,
                });
                break;
            }
        }
    }
    out
}

/// Gamebryo's quick arctangent, up to 1e-5 off: a stamp is turned by the angle read
/// back from its industry's matrix.
fn quick_atan2(y: f32, x: f32) -> f32 {
    use std::f64::consts::{FRAC_PI_2, PI};
    let (y, x) = (y as f64, x as f64);
    let steep = y.abs() > x.abs();
    let t = if steep {
        x / y
    } else if x == 0.0 {
        0.0
    } else {
        y / x
    };
    let t2 = t * t;
    let near = ((((0.020_835_1 * t2 - 0.085_133) * t2 + 0.180_141) * t2 - 0.330_299_5) * t2 + 0.999_866) * t;
    let a = match (steep, t) {
        (true, t) if t < 0.0 => -FRAC_PI_2 - near,
        (true, _) => FRAC_PI_2 - near,
        _ => near,
    };
    // (the axes themselves are exact)
    match (steep, t == 0.0) {
        (true, true) => FRAC_PI_2.copysign(y) as f32,
        (false, true) => {
            if x < 0.0 {
                PI as f32
            } else {
                0.0
            }
        }
        _ if x < 0.0 => (a + PI.copysign(y)) as f32,
        _ => a as f32,
    }
}

/// Press each industry's terrain stamp into the map: the square
/// of samples around it, each taking the pixel under it of the stamp turned as the industry is.
/// Heights go by weight to the stamp's over the untouched map's height at the industry, field
/// materials are scattered by weight, rock and shrub IDs replaced. Away from the coast each of the
/// nine samples around that is under water takes a ninth of the weight. `read` loads a stamp file
/// by name; `rng` goes on from placing the industries.
pub fn apply_stamps(
    world: &mut World,
    industries: &[Industry],
    types: &[IndustryType],
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
    rng: &mut Lcg,
) -> Result<()> {
    let base = world.source.clone();
    let last = world.grid as i64 - 1;
    for ind in industries {
        let Some(name) = types[ind.ty].stamp.as_deref() else { continue };
        let Some(raw) = read(name) else { continue };
        // five squares under one another
        let Some(stamp) = crate::tga::decode(&raw).filter(|s| s.width > 0 && s.height >= 5 * s.width) else {
            eprintln!("stamp {name}: not one");
            continue;
        };
        let (n, pixels) = (stamp.width, stamp.pixels.as_chunks::<4>().0);
        let plane = |p: usize, row: usize, col: usize| -> [u8; 3] {
            let [r, g, b, _] = pixels[(p * n + row) * n + col];
            [r, g, b]
        };
        let g = world.to_grid(ind.pos).map(|v| v.round_ties_even() as i64);
        if g.iter().any(|v| !(0..=last).contains(v)) {
            continue;
        }
        let centre = base[world.index(g[0] as usize, g[1] as usize)] as f32;
        let half = n as i64 / 2;
        let (s, c) = quick_atan2(ind.yaw.sin(), ind.yaw.cos()).sin_cos();
        let size = n as f32;
        let pixel = |v: f32| ((v * size) as i64).clamp(0, n as i64 - 1) as usize;
        for col in (g[0] - half).max(0)..(g[0] + half).min(last + 1) {
            for row in (g[1] - half).max(0)..(g[1] + half).min(last + 1) {
                let p = world.grid_to_world([col as f32, row as f32]);
                let (dx, dy) = (p[0] - ind.pos[0], p[1] - ind.pos[1]);
                let (u, v) = ((dx * c + dy * s) / (size * 64.0), (dy * c - dx * s) / (size * 64.0));
                let (scol, srow) = (pixel(u + 0.5), pixel(0.5 - v));
                let mut weight = plane(4, srow, scol)[0] as f32 / 255.0;
                if !types[ind.ty].coastal {
                    let around = |v: i64| [v - 1, v, v + 1].map(|x| x.clamp(0, last) as usize);
                    let wet = around(col).iter().flat_map(|&a| around(row).map(|b| (a, b))).filter(|&(a, b)| world.is_wet(a, b)).count();
                    weight *= 1.0 - wet as f32 / 9.0;
                }
                let i = world.index(col as usize, row as usize);
                let h = plane(0, srow, scol)[0] as f32;
                let now = world.source[i] as f32;
                world.source[i] = ((centre - 48.0 + h) * weight + (1.0 - weight) * now).round_ties_even().clamp(0.0, 255.0) as u8;
                if (rng.next() as f32 / 32768.0) < weight {
                    world.material[i] = plane(1, srow, scol);
                }
                if let Some(r) = world.clutter_rock.get_mut(i) {
                    *r = plane(3, srow, scol)[0];
                }
            }
        }
    }
    world.rebuild_heights()
}

/// Load the scenario's industry types, place them and press their stamps into `world`.
pub fn setup(world: &mut World, install: &Path) -> Result<()> {
    let scen = world.files.industries.clone().unwrap_or_default();
    let types = load_types(install, &scen, world.layout.exact)?;
    world.shore = shore_distance(world, world.layout.exact);
    let mut rng = Lcg(world.layout.seed);
    let mut placed = place(world, &types, &mut rng);
    // laying out the site turns ordinary rural industries square to the map: those with site
    // models before their stamp is pressed, the others (farms) only after
    let square = |t: &IndustryType| !t.in_city && !t.coastal && !t.mountainous;
    for i in placed.iter_mut().filter(|i| square(&types[i.ty]) && types[i.ty].secondary.is_some()) {
        i.yaw = 0.0;
    }
    let assets = crate::assets::Assets::open(install)?;
    let mut types = types;
    for t in &mut types {
        let nif = assets.kfm_nif(&t.kfm);
        if let Some(m) = nif.and_then(|n| crate::model::Model::load(&assets, &n).ok()) {
            let d: f32 = (0..3).map(|k| (m.max[k] - m.min[k]).powi(2)).sum();
            t.half_diag = d.sqrt() * 0.5 * t.own_scale;
            t.bounds = [m.min[0], m.min[1], m.max[0], m.max[1]].map(|v| v * t.own_scale);
        }
    }
    apply_stamps(world, &placed, &types, &|n| assets.read(n).ok(), &mut rng)?;
    for i in placed.iter_mut().filter(|i| square(&types[i.ty])) {
        i.yaw = 0.0;
    }
    world.industry_types = types;
    world.industries = placed;
    let rural: Vec<usize> = (0..world.industries.len()).filter(|&i| world.industries[i].city.is_none()).collect();
    // roads are drawn to where the buildings are as long as all the ground counts as good
    //
    for &i in &rural {
        lay_yard(world, i, &mut [false; SITE * SITE]);
    }
    paint_roads(world);
    for &i in &rural {
        let mut ground = unfit(world, &world.source, i);
        clear_face(world, i, &ground, &mut |_, _, _| {});
        lay_yard(world, i, &mut ground);
    }
    Ok(())
}

/// Dirt roads: from every city, and from it for every industry in
/// it, to the nearest industry outside the cities, within 5000, that makes each of the goods they
/// take in.
fn paint_roads(world: &mut World) {
    let all = crate::producers::producers(world);
    let mut roads = Vec::new();
    for p in &all {
        let city = match p.owner {
            Owner::City(c) => c,
            Owner::Industry(i) => match world.industries[i].city {
                Some(c) => c,
                None => continue,
            },
        };
        let from = world.cities[city].pos;
        // (passengers and mail go everywhere)
        for good in p.recipes.iter().filter_map(|r| r.input).filter(|&g| world.goods[g].class > 1) {
            let makers = all.iter().filter(|q| !q.in_city && q.makes(good)).filter_map(|q| match q.owner {
                Owner::Industry(i) => Some(world.industries[i].at()),
                Owner::City(_) => None,
            });
            let nearest = makers.min_by(|a, b| dist(*a, from).total_cmp(&dist(*b, from)));
            roads.extend(nearest.filter(|&q| dist(q, from) < 5000.0).map(|q| (from, q)));
        }
    }
    for (a, b) in roads {
        let [[sx, sy], [tx, ty]] = [a, b].map(|p| world.to_grid(p).map(|v| v.round_ties_even() as i64));
        let (dx, dy) = (((tx - sx) << 16) + 1, ((ty - sy) << 16) + 1);
        // a step along the longer way, and what goes with it along the other, in 1/65536
        let along = dx.abs() > dy.abs();
        let (long, short) = if along { (dx, dy) } else { (dy, dx) };
        // both at one sample: nowhere to go
        if long >> 16 == 0 {
            continue;
        }
        let (step, slope) = (0x10000 * long.signum(), (short / (long >> 16)).abs() * short.signum());
        let (mut u, mut v, end) = if along { (sx << 16, sy << 16, tx) } else { (sy << 16, sx << 16, ty) };
        while u >> 16 != end {
            let cell = if along { [u >> 16, v >> 16] } else { [v >> 16, u >> 16] };
            let [col, row] = cell.map(|v| v.clamp(0, world.grid as i64 - 1) as usize);
            let i = world.index(col, row);
            world.material[i] = crate::terrain_mat::MATERIALS[crate::terrain_mat::ROAD as usize].0;
            for plane in [&mut world.clutter_tree, &mut world.clutter_rock] {
                if let Some(c) = plane.get_mut(i) {
                    *c = 0;
                }
            }
            v += slope;
            u += step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::install_dir;

    /// Derricks and the well itself make way for track and come back once it is gone.
    #[test]
    #[ignore = "needs the original game"]
    fn a_yard_makes_way_for_track() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut world = World::load_us_east(&install).unwrap();
        let i = world.industries.iter().position(|i| world.industry_types[i.ty].name == "Oil Well").unwrap();
        let at = world.industries[i].pos;
        let mut ground = unfit(&world, &world.source, i);
        let before = world.industries[i].clone();
        assert_eq!(before.site.len(), 4 * (before.level as usize + 1));
        // track right through the middle
        let on_track = |p: [f32; 2]| (p[0] - at[0]).abs() < 85.0;
        let mut taken: Vec<bool> = ground.iter().zip(yard_grid(at).cells()).map(|(g, p)| *g || on_track(p)).collect();
        lay_yard(&mut world, i, &mut taken);
        let now = &world.industries[i];
        assert!((now.lot.unwrap().0[0] - at[0]).abs() > 85.0 + 4.0 * CELL - 60.0, "the well stands beside it");
        for (k, e) in now.site.iter().enumerate() {
            assert!((e.pos[0] - at[0]).abs() > 85.0 + 30.0 - 60.0, "derrick {k} at {:?}", e.pos);
            assert!(now.site[..k].iter().all(|o| (0..2).any(|a| (o.pos[a] - e.pos[a]).abs() >= 2.0 * CELL)), "derrick {k} on another");
        }
        lay_yard(&mut world, i, &mut ground);
        assert_eq!((&world.industries[i].site, world.industries[i].lot), (&before.site, before.lot));
    }

    /// Every sixth industry of a saved game of the original, started with the seed it had.
    #[test]
    #[ignore = "needs the original game"]
    fn a_seed_starts_the_same_game_as_in_the_original() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        // (by the rule of 1.0, which made it)
        let layout = crate::landscape::Layout { seed: 0xA5C8_2CBC, apart: false, ..Default::default() };
        let world = World::load_layout(&install, "US_East", layout).unwrap();
        let want = [
            ("Furniture Plant", 0, [-3488.0, -3600.0]),
            ("Steel Mill", 0, [6394.0, -3023.0]),
            ("Power Plant", 0, [7879.0, 5421.0]),
            ("Food Plant", 0, [-313.0, -2424.0]),
            ("Newspaper", 0, [7379.0, 5337.0]),
            ("Cattle Ranch", 0, [-535.0, -9854.0]),
            ("Coal Mine", 1, [4550.0, 3868.0]),
            ("Oil Well", 0, [-2473.0, -10325.0]),
        ];
        assert_eq!(world.industries.len(), 47);
        for (i, w) in world.industries.iter().skip(1).step_by(6).zip(want) {
            let got = (world.industry_types[i.ty].name.as_str(), i.level, i.pos.map(f32::round));
            assert_eq!(got, w);
        }
    }

    /// Two kinds find no place in the last round here. What comes after them is drawn as in the
    /// original only when the last try is drawn too.
    #[test]
    #[ignore = "needs the original game"]
    fn an_industry_without_a_place_does_not_shift_the_next_ones() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        // (by the rule of 1.0, which made it)
        let layout = crate::landscape::Layout { seed: 0x1B2C_3D4E, apart: false, ..Default::default() };
        let levels = |layout| {
            let world = World::load_layout(&install, "Multiplayer_01", layout).unwrap();
            world.industries.iter().filter(|i| i.city.is_none()).map(|i| i.level).collect::<Vec<_>>()
        };
        assert_eq!(levels(layout), [0, 2, 0, 1, 0, 1, 2, 1, 0, 2, 2, 2, 1, 1, 0, 0, 0, 0]);
        // a save from before keeps its map
        let mut saved = serde_json::to_value(layout).unwrap();
        saved.as_object_mut().unwrap().remove("last_try");
        let old: crate::landscape::Layout = serde_json::from_value(saved).unwrap();
        assert!(!old.last_try);
        assert_ne!(levels(old), levels(layout));
    }

    /// Since 1.1 what the land gives stands clear of the cities and near one that takes it, which
    /// may be a city itself.
    #[test]
    #[ignore = "needs the original game"]
    fn rural_industries_stand_clear_of_the_cities() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut world = World::load_us_east(&install).unwrap();
        let rural: Vec<&Industry> = world.industries.iter().filter(|i| i.city.is_none()).collect();
        assert_eq!(rural.len(), 20);
        for i in rural {
            let ty = &world.industry_types[i.ty];
            let clear = |c: &crate::world::City| {
                let up = world.height_at(c.pos) - world.height_at(i.pos);
                dist(c.pos, i.pos).powi(2) + up * up >= (100.0 * c.level as f32 + 300.0).powi(2) + 2500.0f32.powi(2)
            };
            assert!(world.cities.iter().all(clear), "{} at {:?}", ty.name, i.pos);
            let mut buyers = world.industries.iter().filter(|o| world.industry_types[o.ty].inputs.contains(&ty.outputs[0]));
            assert!(buyers.any(|o| dist(o.pos, i.pos) < 13_500.0), "{}", ty.name);
        }
        // grain that only the cities take
        let mut types = world.industry_types.clone();
        types.iter_mut().for_each(|t| t.inputs.retain(|g| g != "Grain"));
        for t in &mut world.city_types {
            t.recipes.push(RecipeDef { input: Some("Grain".into()), output: None, ratio: 1.0, max: 4.0 });
        }
        let farms = |w: &World| place(w, &types, &mut Lcg(7)).iter().filter(|i| types[i.ty].name == "Grain Farm").count();
        assert_eq!(farms(&world), 4);
        world.layout.apart = false;
        assert_eq!(farms(&world), 0);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn fisheries_stand_on_the_shore_of_the_playable_area() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut found = 0;
        for map in ["UK", "US_Northwest", "France"] {
            let w = World::load_scenario(&install, map).unwrap();
            for i in w.industries.iter().filter(|i| w.industry_types[i.ty].coastal) {
                assert!(i.pos.iter().all(|x| x.abs() < w.map_half()), "{map} {:?}", i.pos);
                assert!(w.surface_at(i.pos).0 <= w.water_level(0, 0), "{map} {:?}", i.pos);
                found += 1;
            }
        }
        assert!(found > 0);
    }

    /// The camera goes everywhere an industry may stand; a save from before keeps its map.
    #[test]
    #[ignore = "needs the original game"]
    fn rural_industries_stand_on_the_map_in_play() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let beyond = |layout| {
            let w = World::load_layout(&install, "Multiplayer_06", layout).unwrap();
            w.industries.iter().filter(|i| i.pos.iter().any(|x| x.abs() >= w.map_half())).count()
        };
        let (mut now, mut before) = (0, 0);
        for seed in 1830..1836 {
            let layout = crate::landscape::Layout { seed, ..Default::default() };
            now += beyond(layout);
            let mut saved = serde_json::to_value(layout).unwrap();
            saved.as_object_mut().unwrap().remove("on_map");
            before += beyond(serde_json::from_value(saved).unwrap());
        }
        assert_eq!(now, 0);
        assert!(before > 0);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn an_industry_lies_in_the_city_of_its_tag() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let w = World::load_scenario(&install, "Tutorial").unwrap();
        let tags = |i: &Industry| i.city.map(|c| w.cities[c].tag.as_str());
        assert!(w.industries.iter().any(|i| tags(i) == Some("TAG_US_NORTHEAST_NAME_EASTON_MD")));
    }

    /// A copy of the game that has patch 1.1 in it does without the fort. The other types keep their
    /// numbers, which saved games hold, and a seed its map.
    #[test]
    #[ignore = "needs the original game"]
    fn a_table_without_the_fort_has_the_same_order() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let all = std::fs::read(crate::files::file(&install, "Assets/XML/RRT_Industries.xml")).unwrap();
        let all = String::from_utf8_lossy(&all).replace("\r\n", "\n");
        // the kinds one by one, and what stands before and after them
        let begin = all.find("<RRTIndustry>").unwrap();
        let end = all.rfind("</RRTIndustry>").unwrap() + "</RRTIndustry>".len();
        let mut kinds: Vec<&str> = all[begin..end].split_inclusive("</RRTIndustry>").filter(|k| !k.contains("<szName>Fort<")).collect();
        let dir = std::env::temp_dir().join(format!("smr-fort-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Assets/XML")).unwrap();
        let scenario = |map: &str| install.join(format!("Assets/XML/_SCENARIOS_/{map}/RRT_Industries_{map}.xml"));
        let read = |kinds: &[&str]| {
            std::fs::write(dir.join("Assets/XML/RRT_Industries.xml"), [&all[..begin], &kinds.concat(), &all[end..]].concat()).unwrap();
            ["US_East", "US_Southwest"]
                .map(|map| load_types(&dir, &scenario(map), true).unwrap().into_iter().map(|t| t.name).collect::<Vec<_>>())
        };
        let without = read(&kinds);
        let k = kinds.iter().position(|k| k.contains("<szName>Refinery<")).unwrap();
        kinds.insert(k + 1, "<RRTIndustry><szName>Fort</szName></RRTIndustry>");
        let with = read(&kinds);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(without, with);
        assert_eq!(with[0][..4], ["Coal Mine", "Furniture Plant", "Refinery", "Oil Well"]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn us_east_industries() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let scen = install.join("Assets/XML/_SCENARIOS_/US_East/RRT_Industries_US_East.xml");
        let types = load_types(&install, &scen, true).unwrap();
        assert_eq!(types.len(), 14);
        let farm = types.iter().find(|t| t.name == "Grain Farm").unwrap();
        assert_eq!(farm.outputs, ["Grain"]);
        assert!(!farm.in_city && farm.stamp.is_some());
        let mut world = World::load_us_east(&install).unwrap();
        let mut rng = Lcg(1830);
        let placed = place(&world, &types, &mut rng);
        let city = placed.iter().filter(|i| i.city.is_some()).count();
        let rural = placed.len() - city;
        eprintln!("city {city}, rural {rural}");
        assert!(city >= 20 && rural >= 8, "city {city} rural {rural}");
        let assets = crate::assets::Assets::open(&install).unwrap();
        let before = world.material.clone();
        apply_stamps(&mut world, &placed, &types, &|n| assets.read(n).ok(), &mut rng).unwrap();
        let changed = before.iter().zip(&world.material).filter(|(a, b)| a != b).count();
        eprintln!("{changed} samples repainted");
        assert!(changed > 100);
    }
}
