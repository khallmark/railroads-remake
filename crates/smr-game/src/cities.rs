//! City buildings laid out on the city's 32x32 grid as the game does:
//! per-cell random model/rotation picks, the same for every city, and room looked for from its
//! middle out, for the large buildings first.

use crate::world::{City, RecipeDef, read_xml};
use anyhow::{Context, Result};
use std::path::Path;
use std::sync::LazyLock;

pub const GRID: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Large,
    Medium,
    Small,
    Landmark,
}

#[derive(Clone, Debug)]
pub struct BuildingModel {
    pub nif: String,
    pub kind: Kind,
    pub height: u32,
    /// Footprint width (bColumn per Row) and depth (number of Rows).
    pub w: usize,
    pub h: usize,
    /// Landmark placement class: 0 before large, 1 before medium, 2 before small.
    pub class: u8,
}

/// Every city is drawn this much larger than its models and grid.
pub const CITY_SCALE: f32 = 1.25;

#[derive(Clone, Debug, Default)]
pub struct CityModels {
    /// Width of a grid cell in the world: `<BuildingSpacing>` × [`CITY_SCALE`].
    pub spacing: f32,
    pub models: Vec<BuildingModel>,
    pub large: Vec<usize>,
    pub medium: Vec<usize>,
    pub small: Vec<usize>,
}

/// A kind of city (`CityType`). Its size is the level of a city of that kind.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CityType {
    pub name: String,
    pub size: u32,
    /// Large, medium and small buildings.
    pub buildings: [usize; 3],
    pub recipes: Vec<RecipeDef>,
}

/// The kinds of cities of a scenario, in the order of the original's table: the common
/// list (Village, Town, City, Metropolis) under the scenario's own, which leaves only its kinds.
pub fn types(install: &Path, scenario_cities: &Path) -> Result<Vec<CityType>> {
    types_for_layout(install, scenario_cities, true)
}

pub(crate) fn types_for_layout(install: &Path, scenario_cities: &Path, inherit: bool) -> Result<Vec<CityType>> {
    let common = if inherit { crate::lists::city_defaults(install)? } else { crate::lists::tree(install, "RRT_Cities.xml")? };
    let own = read_xml(scenario_cities)?.tree;
    let mut all: Vec<CityType> = Vec::new();
    let mut listed: Vec<String> = Vec::new();
    for (list, theirs) in [(&common, false), (&own, true)] {
        let mut defs = Vec::new();
        list.descendants("CityType", &mut defs);
        for d in defs {
            let name = d.value("szName").unwrap_or_default();
            let k = all.iter().position(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(all.len());
            if k == all.len() {
                all.push(CityType { name: name.into(), ..Default::default() });
            }
            if theirs {
                listed.push(all[k].name.clone());
            }
            let n = |tag: &str| d.number::<usize>(tag).ok().flatten();
            let t = &mut all[k];
            t.size = n("Size").map_or(t.size, |n| n as u32);
            for (b, tag) in t.buildings.iter_mut().zip(["NumLargeBuildings", "NumMediumBuildings", "NumSmallBuildings"]) {
                *b = n(tag).unwrap_or(*b);
            }
            if let Some(m) = d.child("ProductionModifiers").filter(|m| m.child("Resource").is_some()) {
                t.recipes.clear();
                for r in m.named("Resource") {
                    let def = RecipeDef::parse(r, 0.0)?;
                    // a modifier replaces the recipe with the same input and output
                    t.recipes.retain(|x| !(x.input == def.input && x.output == def.output));
                    t.recipes.push(def);
                }
            }
        }
    }
    let order: Vec<String> =
        crate::tables::order(&all.iter().map(|t| t.name.as_str()).collect::<Vec<_>>()).into_iter().map(String::from).collect();
    all.sort_by_key(|t| order.iter().position(|n| *n == t.name));
    all.retain(|t| listed.is_empty() || listed.contains(&t.name));
    Ok(all)
}

/// `<BuildingSpacing>`: the scenario's file may override it (105 on the European maps).
fn block_in<'a>(files: impl IntoIterator<Item = &'a smr_data::XmlElement>) -> f32 {
    files.into_iter().find_map(|x| x.child("GridSize")?.number::<f32>("BuildingSpacing").ok().flatten()).unwrap_or(80.0)
}

/// Width of a block of the cities of a scenario, before [`CITY_SCALE`].
pub fn block(install: &Path, scenario_cities: Option<&Path>) -> f32 {
    let scenario = scenario_cities.and_then(|f| read_xml(f).ok()).map(|x| x.tree);
    let common = crate::lists::tree(install, "RRT_Cities.xml").ok();
    block_in(scenario.iter().chain(&common))
}

impl CityModels {
    /// Load the merged city models, keeping the scenario's selection and any landmarks its cities use.
    pub fn load(install: &Path, scenario_cities: &Path) -> Result<Self> {
        let common = crate::lists::tree(install, "RRT_Cities.xml")?;
        let scenario = read_xml(scenario_cities)?.tree;
        let spacing = block_in([&scenario, &common]) * CITY_SCALE;
        let mut wanted: Vec<String> = scenario
            .child("RRTModels")
            .map(|m| m.named("Model").filter_map(|x| x.value("szNifName")).map(str::to_lowercase).collect())
            .unwrap_or_default();
        if !wanted.is_empty() {
            // (some players' maps leave out the landmark of a city)
            wanted.extend(scenario.named("City").filter_map(|c| c.value("szLandmark")).map(str::to_lowercase));
        }
        let mut models = Vec::new();
        let all = common.child("RRTModels").context("RRT_Cities.xml: no RRTModels")?;
        let known: Vec<&str> = all.named("Model").filter_map(|m| m.value("szNifName")).collect();
        for m in all.named("Model") {
            let Some(nif) = m.value("szNifName") else { continue };
            if !wanted.is_empty() && !wanted.contains(&nif.to_lowercase()) {
                continue;
            }
            if models.iter().any(|x: &BuildingModel| x.nif.eq_ignore_ascii_case(nif)) {
                continue;
            }
            let rows: Vec<usize> =
                m.child("FootPrint").map(|f| f.named("Row").map(|r| r.named("bColumn").count()).collect()).unwrap_or_default();
            // the patch counts it out
            let side = |tag: &str| m.number::<usize>(tag).ok().flatten();
            models.push(BuildingModel {
                nif: nif.to_string(),
                kind: match m.value("Type") {
                    Some("Large") => Kind::Large,
                    Some("Medium") => Kind::Medium,
                    Some("Landmark") => Kind::Landmark,
                    _ => Kind::Small,
                },
                height: m.number::<u32>("iHeight").ok().flatten().unwrap_or(1),
                w: side("iWidth").or(rows.first().copied()).unwrap_or(1).max(1),
                h: side("iLength").unwrap_or(rows.len()).max(1),
                class: 0,
            });
        }
        // the table holds every model, those the scenario leaves out are taken off again
        let order = crate::tables::order(&known);
        models.sort_by_key(|m| order.iter().position(|o| o.eq_ignore_ascii_case(&m.nif)));
        let of = |k: Kind| -> Vec<usize> { (0..models.len()).filter(|&i| models[i].kind == k).collect() };
        let (large, medium, small) = (of(Kind::Large), of(Kind::Medium), of(Kind::Small));
        let max_h = |l: &[usize]| l.iter().map(|&i| models[i].height).max().unwrap_or(0);
        let (max_small, max_medium) = (max_h(&small), max_h(&medium));
        for m in models.iter_mut().filter(|m| m.kind == Kind::Landmark) {
            m.class = if m.height < max_small {
                2
            } else if m.height < max_medium {
                1
            } else {
                0
            };
        }
        Ok(Self { spacing, models, large, medium, small })
    }

    /// The model of the city's landmark.
    pub fn landmark(&self, city: &City) -> Option<usize> {
        let name = city.landmark.as_deref()?;
        self.models.iter().position(|m| m.nif.eq_ignore_ascii_case(name))
    }
}

/// The game's LCG (`s = s*0x41C64E6D + 0x3039`, value `(s>>16)&0x7FFF`).
#[derive(Clone, Copy, Debug)]
pub struct Lcg(pub u32);

impl Lcg {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        (self.0 >> 16) & 0x7FFF
    }
    /// `trunc(r*n/32768)`.
    pub fn pick(&mut self, n: usize) -> usize {
        (self.next() as f32 * n as f32 / 32768.0) as usize
    }
}

/// A city's random picks.
#[derive(Clone, Debug, Default)]
pub struct CityPlan {
    /// Per cell (r-major): model picks for large, medium, small, and rotation 0..3.
    pub cells: Vec<[usize; 4]>,
    /// Where the last draw of large buildings began.
    pub large_seed: u32,
    /// The large models, one after another.
    pub large: Vec<usize>,
}

impl CityPlan {
    /// The draws made when a city comes to be, in a new game or a loaded one. They have a
    /// generator of their own, which starts anew for each city.
    pub fn new(models: &CityModels, counts: [usize; 3], rng: &mut Lcg) -> Self {
        *rng = Lcg(0);
        let (nl, nm, ns) = (models.large.len(), models.medium.len(), models.small.len());
        let cells = (0..GRID * GRID)
            .map(|_| {
                let l = rng.pick(nl);
                let m = rng.pick(nm);
                let s = rng.pick(ns);
                let rot = (rng.next() as f32 / 8192.0) as usize;
                [l, m, s, rot]
            })
            .collect();
        let mut plan = Self { cells, ..Default::default() };
        plan.draw_large(models, counts, rng);
        plan
    }

    /// The large models are drawn again whenever the city grows or shrinks, with
    /// what the generator has come to by then.
    pub fn draw_large(&mut self, models: &CityModels, counts: [usize; 3], rng: &mut Lcg) {
        self.large_seed = rng.0;
        let n = models.large.len();
        self.large = (0..if n > 0 { counts[0] } else { 0 }).map(|_| models.large[rng.pick(n) % n]).collect();
    }
}

/// A building on the city grid; `centre` is relative to the city position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Building model index, or `usize::MAX` for a city industry.
    pub model: usize,
    /// For a city industry: which of the city's.
    pub industry: Option<usize>,
    pub cell: (usize, usize),
    pub rot: usize,
    pub centre: [f32; 2],
}

/// Cells a city industry takes on a side, whatever its size.
const WORKS: usize = 3;

/// The middle of `w` x `h` cells at (r, c) turned `rot` quarters, in cells from the city.
fn middle((w, h): (usize, usize), r: usize, c: usize, rot: usize) -> [f32; 2] {
    let (r, c, w, h) = (r as f32 - 16.0, c as f32 - 16.0, w as f32, h as f32);
    match rot {
        0 => [r + w * 0.5, c + h * 0.5],
        1 => [r + h * 0.5, c + w * 0.5],
        2 => [r + h - w * 0.5, c + h * 0.5],
        _ => [r + h * 0.5, c + h - w * 0.5],
    }
}

/// The cells of the grid that something stands on.
struct Lots(Vec<bool>);

impl Lots {
    /// The cells `w` x `h` turned `rot` quarters stands on at (r, c), off the grid as well.
    fn cells((w, h): (usize, usize), r: usize, c: usize, rot: usize) -> impl Iterator<Item = (usize, usize)> {
        let n = w.max(h);
        (0..n * n).map(move |k| (k / n, k % n)).filter_map(move |(i, j)| {
            let (across, along) = match rot {
                0 => (i, j),
                1 => (j, n - 1 - i),
                2 => (n - 1 - i, n - 1 - j),
                _ => (n - 1 - j, i),
            };
            (across < w && along < h).then_some((r + i, c + j))
        })
    }

    /// Whether it may stand there; it may hang over the edge of the grid.
    fn free(&self, size: (usize, usize), (r, c): (usize, usize), rot: usize) -> bool {
        Self::cells(size, r, c, rot).filter(|x| x.1 <= GRID).all(|(r, c)| !self.0.get(r * GRID + c).copied().unwrap_or(false))
    }

    ///
    fn take(&mut self, size: (usize, usize), r: usize, c: usize, rot: usize) {
        for (r, c) in Self::cells(size, r, c, rot).filter(|x| x.0 < GRID) {
            if let Some(x) = self.0.get_mut(r * GRID + c) {
                *x = true;
            }
        }
    }
}

/// Steps from a cell to all those of a square of `side` around it, the nearest first: how version 1.1
/// looks for room (1.0 went along a spiral, and along circles for the small
/// houses). Those as far are in the order the sort of its C library leaves them in.
pub fn steps(side: i64) -> Vec<[i64; 2]> {
    let all = || (1 - side / 2..=side / 2).rev();
    let mut steps: Vec<_> = all().flat_map(|r| all().map(move |c| [r, c])).collect();
    let far = |s: [i64; 2]| s[0] * s[0] + s[1] * s[1];
    crt_sort(&mut steps, |a, b| far(a).cmp(&far(b)));
    steps
}

/// `qsort` of MSVCR71.dll: the middle one of three to divide by, up to eight by picking the greatest.
fn crt_sort<T: Copy>(a: &mut [T], cmp: impl Fn(T, T) -> std::cmp::Ordering) {
    let above = |x, y| cmp(x, y).is_gt();
    let mut todo = vec![(0, a.len())];
    while let Some((low, end)) = todo.pop() {
        if end - low <= 8 {
            for last in (low + 1..end).rev() {
                let max = (low + 1..=last).fold(low, |max, k| if above(a[k], a[max]) { k } else { max });
                a.swap(max, last);
            }
            continue;
        }
        let high = end - 1;
        let mut mid = low + (end - low) / 2;
        for (x, y) in [(low, mid), (low, high), (mid, high)] {
            if above(a[x], a[y]) {
                a.swap(x, y);
            }
        }
        let (mut l, mut h) = (low, high);
        loop {
            // (the one it is divided by is passed over)
            l += 1;
            while l < mid && !above(a[l], a[mid]) {
                l += 1;
            }
            if l == mid {
                l += 1;
            }
            while l > mid && l <= high && !above(a[l], a[mid]) {
                l += 1;
            }
            h -= 1;
            while h > mid && above(a[h], a[mid]) {
                h -= 1;
            }
            if h < l {
                break;
            }
            a.swap(l, h);
            if mid == h {
                mid = l;
            }
        }
        // those that are like it need no more sorting
        h += 1;
        if mid < h {
            h -= 1;
            while h > mid && cmp(a[h], a[mid]).is_eq() {
                h -= 1;
            }
        }
        if mid >= h {
            h -= 1;
            while h > low && cmp(a[h], a[mid]).is_eq() {
                h -= 1;
            }
        }
        todo.extend([(low, h + 1), (l, end)].into_iter().filter(|x| x.1 > x.0 + 1));
    }
}

/// A layout being made.
struct Building<'a> {
    models: &'a CityModels,
    plan: &'a CityPlan,
    lots: Lots,
    out: Vec<Placed>,
}

/// A cell of the grid and how what stands there is turned.
type Spot = ((usize, usize), usize);

impl Building<'_> {
    fn size(&self, model: usize) -> (usize, usize) {
        (self.models.models[model].w, self.models.models[model].h)
    }

    fn put(&mut self, model: usize, industry: Option<usize>, (at, rot): Spot) {
        let size = if industry.is_some() { (WORKS, WORKS) } else { self.size(model) };
        self.lots.take(size, at.0, at.1, rot);
        let centre = middle(size, at.0, at.1, rot).map(|v| v * self.models.spacing);
        self.out.push(Placed { model, industry, cell: at, rot, centre });
    }

    /// The first place where there is room for what `size` says of its cell, looking from step `k`
    /// around (`from`, `from`) on, where the next search goes on. Else the turn of the last
    /// one looked at.
    fn find(&self, from: i64, k: &mut usize, size: impl Fn(usize) -> (usize, usize)) -> Result<Spot, usize> {
        static STEPS: LazyLock<Vec<[i64; 2]>> = LazyLock::new(|| steps(GRID as i64));
        let mut rot = 0;
        for (i, step) in STEPS.iter().enumerate().skip(*k) {
            *k = i;
            let [r, c] = step.map(|s| s + from);
            if (0..GRID as i64).contains(&r) && (0..GRID as i64).contains(&c) {
                let at = (r as usize, c as usize);
                let cell = at.0 * GRID + at.1;
                rot = self.plan.cells[cell][3];
                if self.lots.free(size(cell), at, rot) {
                    return Ok((at, rot));
                }
            }
        }
        Err(rot)
    }

    /// The landmark stands in the middle of the city when there is no room for it.
    fn landmark(&mut self, model: Option<usize>, class: u8) {
        if let Some(l) = model.filter(|&l| self.models.models[l].class == class) {
            let spot = self.find(14, &mut 0, |_| self.size(l)).unwrap_or_else(|rot| ((14, 14), rot));
            self.put(l, None, spot);
        }
    }

    /// Up to `count` houses, each cell having its own of `kinds` by the `k`th draw of the plan.
    fn houses(&mut self, kinds: &[usize], k: usize, count: usize, from: i64) {
        let of = |plan: &CityPlan, cell: usize| kinds[plan.cells[cell][k] % kinds.len()];
        let mut next = 0;
        for _ in 0..if kinds.is_empty() { 0 } else { count } {
            let Ok(spot) = self.find(from, &mut next, |cell| self.size(of(self.plan, cell))) else { break };
            self.put(of(self.plan, spot.0.0 * GRID + spot.0.1), None, spot);
        }
    }
}

/// Lay out a city (1.1): landmark class 0, large,
/// landmark class 1, medium, landmark class 2, the city's industries, small. `taken` marks cells
/// taken by the ground, track and stations; the buildings' own are added.
pub fn layout(
    models: &CityModels,
    plan: &CityPlan,
    counts: [usize; 3],
    landmark: Option<usize>,
    industries: usize,
    taken: &mut Vec<bool>,
) -> Vec<Placed> {
    taken.resize(GRID * GRID, false);
    let mut b = Building { models, plan, lots: Lots(std::mem::take(taken)), out: Vec::new() };
    b.landmark(landmark, 0);
    let mut next = 0;
    for &l in &plan.large {
        if let Ok(spot) = b.find(14, &mut next, |_| b.size(l)) {
            b.put(l, None, spot);
        }
    }
    b.landmark(landmark, 1);
    b.houses(&models.medium, 1, counts[1], 14);
    b.landmark(landmark, 2);
    // (one there is no room for stands off the grid)
    for k in 0..industries {
        let spot = b.find(16, &mut 0, |_| (WORKS, WORKS)).unwrap_or_else(|rot| ((GRID, GRID), rot));
        b.put(usize::MAX, Some(k), spot);
    }
    b.houses(&models.small, 2, counts[2], 15);
    *taken = b.lots.0;
    b.out
}

/// Half the diagonal of the bounding box of a city's buildings.
pub fn half_diagonal(models: &CityModels, placed: &[Placed]) -> f32 {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in placed {
        let half = match models.models.get(p.model) {
            Some(m) => m.w.max(m.h) as f32 * models.spacing * 0.5,
            None => models.spacing,
        };
        for k in 0..2 {
            lo[k] = lo[k].min(p.centre[k] - half);
            hi[k] = hi[k].max(p.centre[k] + half);
        }
    }
    if placed.is_empty() {
        return 0.0;
    }
    ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2)).sqrt() * 0.5
}

/// A corner of each cell of `city`: the low one for `middle` 16, the high one for 15.
pub(crate) fn corners<'a>(models: &CityModels, city: &'a City, middle: f32) -> impl Iterator<Item = [f32; 2]> + use<'a> {
    let s = models.spacing;
    (0..GRID * GRID).map(move |k| city.at([((k / GRID) as f32 - middle) * s, ((k % GRID) as f32 - middle) * s]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::install_dir;

    #[test]
    fn room_is_looked_for_from_the_middle_out() {
        let s = steps(GRID as i64);
        assert_eq!((s.len(), s[0], s[1023]), (1024, [0, 0], [16, 16]));
        assert!(s.is_sorted_by_key(|s| s[0] * s[0] + s[1] * s[1]));
        let mut all = s.clone();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 1024);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn us_east_has_its_buildings() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let dir = install.join("Assets/XML/_SCENARIOS_/US_East/RRT_Cities_US_East.xml");
        let models = CityModels::load(&install, &dir).unwrap();
        assert_eq!(models.spacing, 100.0);
        assert_eq!(models.large.len(), 4, "{:?}", models.models);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn kinds_of_cities_are_the_scenarios() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let brief = |t: &[CityType]| {
            let mut all: Vec<_> = t.iter().map(|t| (t.size, t.name.clone(), t.buildings, t.recipes.len())).collect();
            all.sort();
            all
        };
        let east = types(&install, &install.join("Assets/XML/_SCENARIOS_/US_East/RRT_Cities_US_East.xml")).unwrap();
        let want = [(0, "Village", [0, 0, 15]), (1, "Town", [0, 10, 20]), (2, "City", [1, 20, 50]), (3, "Metropolis", [10, 40, 70])];
        assert!(brief(&east).iter().map(|t| (t.0, t.1.as_str(), t.2)).eq(want), "{east:?}");
        // a list of one's own: other names and sizes; what it does not say of a known kind stays
        let dir = std::env::temp_dir().join(format!("smr-city-types-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let of = |name: &str, more: &str| format!("<CityType><szName>{name}</szName>{more}</CityType>");
        let food = "<ProductionModifiers><Resource><Input>Food</Input><Output>None</Output><InputOutputRatio>0.0</InputOutputRatio><MaxStorage>0.0</MaxStorage></Resource></ProductionModifiers>";
        let own = [
            of("Hamlet", &format!("<Size>0</Size><NumSmallBuildings>5</NumSmallBuildings>{food}")),
            of("Village", "<Size>1</Size><NumMediumBuildings>5</NumMediumBuildings>"),
            of("Grand City", "<Size>2</Size>"),
            of("Metropolis", ""),
        ];
        // (the first version says nothing of buildings in the common list, the patch does)
        let _first = crate::files::First::version();
        let (small, large) = if crate::files::patched_itself(&install) { (15, [10, 40, 70]) } else { (0, [0; 3]) };
        let file = dir.join("RRT_Cities_own.xml");
        std::fs::write(&file, format!("<RRTCities><RRTCityTypes>{}</RRTCityTypes></RRTCities>", own.concat())).unwrap();
        let own = types(&install, &file).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            brief(&own),
            [
                (0, "Hamlet".into(), [0, 0, 5], 1),
                (1, "Village".into(), [0, 5, small], 0),
                (2, "Grand City".into(), [0; 3], 0),
                (3, "Metropolis".into(), large, 0)
            ]
        );
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_landmark_need_not_be_among_the_models() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let list = std::env::temp_dir().join(format!("smr-cities-{}.xml", std::process::id()));
        std::fs::write(&list, "<L><City><szLandmark>StatueofLiberty.nif</szLandmark></City><RRTModels><Model><szNifName>EiffelTower.nif</szNifName></Model></RRTModels></L>").unwrap();
        let models = CityModels::load(&install, &list).unwrap();
        std::fs::remove_file(&list).unwrap();
        let names: Vec<&str> = models.models.iter().map(|m| m.nif.as_str()).collect();
        assert_eq!((names.len(), names.iter().all(|n| ["StatueofLiberty.nif", "EiffelTower.nif"].contains(n))), (2, true), "{names:?}");
    }
}
