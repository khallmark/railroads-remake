//! "Randomize landscape" and "Randomize city locations" of the new game screen: the original's
//! generators, run on the scenario's own map before industries are placed.

use crate::cities::Lcg;
use crate::terrain_mat::MATERIALS;
use crate::world::{GRID, SPACING, World};

/// What sets one game's map apart from another of the same scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    /// Seeds industries, buildings and both generators.
    pub seed: u32,
    pub land: bool,
    pub cities: bool,
    /// Map size (ours, `bigmap`): 0 the scenario's own.
    #[serde(default)]
    pub size: u8,
    /// Industries placed draw for draw as in the original, cities and types in the order of its
    /// tables. Older saves stand on the map of our first generator.
    #[serde(default)]
    pub exact: bool,
    /// Rural industries placed by the rule of version 1.1: around the one that takes what they make
    /// and away from the cities. Older saves stand on a map made by the older rule.
    #[serde(default)]
    pub apart: bool,
    /// The last try to find a place for a rural industry is drawn as well, though never taken, as
    /// in the original. Older saves stand on a map drawn one try short for each that found none.
    #[serde(default)]
    pub last_try: bool,
    /// Rural industries stand only on the part of the terrain that is played on. In older saves some
    /// may stand beyond its edge, where the camera does not go.
    #[serde(default)]
    pub on_map: bool,
    /// Older saves rebuild their stations and industries around the original New Jersey site.
    #[serde(default)]
    pub manhattan: bool,
    /// Rebuild pre-audit saves with their original city sites and generated towns.
    #[serde(default)]
    pub regional: bool,
    /// City sizes affect the spacing and random draws of generated towns.
    /// Older scenario overlays replaced the common city types before inheriting missing fields.
    #[serde(default)]
    pub inherit_city_types: bool,
}

impl Layout {
    /// New games can use the scenario coordinates or the geographic corrections.
    /// Keep the two historical save flags independent when loading existing games.
    pub fn has_enhanced_sites(folder: &str) -> bool {
        crate::geography::region(folder).is_some()
    }

    pub fn with_original_sites(mut self, folder: &str, original: bool) -> Self {
        if original && !self.land && !self.cities && Self::has_enhanced_sites(folder) {
            self.regional = false;
            self.manhattan = false;
        }
        self
    }

    /// Reference fixtures recorded with the original 1.0 game.
    #[cfg(test)]
    pub(crate) fn original(seed: u32) -> Self {
        Self { seed, apart: false, manhattan: false, regional: false, inherit_city_types: false, ..Self::default() }
    }

    /// What a save that does not say was played on.
    pub fn old() -> Self {
        Self {
            exact: false,
            apart: false,
            last_try: false,
            on_map: false,
            manhattan: false,
            regional: false,
            inherit_city_types: false,
            ..Self::default()
        }
    }
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            seed: 1830,
            land: false,
            cities: false,
            size: 0,
            exact: true,
            apart: true,
            last_try: true,
            on_map: true,
            manhattan: true,
            regional: true,
            inherit_city_types: true,
        }
    }
}

/// Generators work on every fourth sample.
const STEP: i32 = 4;
/// Not yet decided (the `known` plane).
const OPEN: u8 = 0xFF;

/// `rand_int(n)`: 0..=n.
fn rand_int(rng: &mut Lcg, n: i32) -> i32 {
    below(rng, n + 1)
}

/// trunc(n · r / 32768).
fn below(rng: &mut Lcg, n: i32) -> i32 {
    (rng.next() as f32 * n as f32 / 32768.0) as i32
}

struct Land<'a> {
    rng: &'a mut Lcg,
    /// Samples per side.
    n: i32,
    height: Vec<u8>,
    material: Vec<u8>,
    /// Level at which a sample was decided, [`OPEN`] before.
    known: Vec<u8>,
    /// 1 near a mountain, 2 the scenario's own high ground, from 20 on a river.
    mark: Vec<u8>,
    tree: Vec<u8>,
}

/// New heights, materials and woods. The scenario keeps its shape in one way: the
/// sea only comes in where its own ground was low.
pub fn randomize_land(world: &mut World, trees: &[u8], rng: &mut Lcg) {
    let (size, n) = (world.grid * world.grid, world.grid as i32);
    let mut l = Land {
        rng,
        n,
        height: std::mem::take(&mut world.source),
        material: vec![0; size],
        known: vec![OPEN; size],
        mark: vec![0; size],
        tree: vec![0; size],
    };
    for y in (0..n).step_by(STEP as usize) {
        for x in (0..n).step_by(STEP as usize) {
            let i = l.at(x, y);
            if l.height[i] > 50 {
                l.mark[i] = 2;
            }
        }
    }
    l.mountains();
    l.hills();
    l.sea();
    l.fill();
    l.rivers();
    for _ in 0..400 + below(l.rng, 301) {
        let (x, y) = (below(l.rng, n), below(l.rng, n));
        let (a, b) = (below(l.rng, 121), below(l.rng, 121));
        l.wood(trees, x, y, a, b);
    }
    world.source = l.height;
    world.material = l.material.iter().map(|&m| MATERIALS[(m as usize).min(MATERIALS.len() - 1)].0).collect();
    world.tint.fill([255; 3]);
    world.clutter_tree = l.tree;
    world.clutter_rock.fill(0);
}

impl Land<'_> {
    fn at(&self, x: i32, y: i32) -> usize {
        (y.clamp(0, self.n - 1) * self.n + x.clamp(0, self.n - 1)) as usize
    }

    /// A random sample of the coarse grid.
    fn spot(&mut self) -> (i32, i32) {
        let n = (self.n - 1) / STEP + 1;
        let x = below(self.rng, n) * STEP;
        (x, below(self.rng, n) * STEP)
    }

    /// Within `n` samples of (x, y).
    fn near(&mut self, (x, y): (i32, i32), n: i32) -> (i32, i32) {
        let dx = below(self.rng, 2 * n + 1) - n;
        (x + dx, y + below(self.rng, 2 * n + 1) - n)
    }

    fn mountains(&mut self) {
        for _ in 0..14 {
            let c = self.spot();
            let n = 3 + below(self.rng, 6);
            for _ in 0..n {
                let (x, y) = self.near(c, n);
                let d = (((x - c.0).pow(2) + (y - c.1).pow(2)) as f32).sqrt() as i32;
                let i = self.at(x, y);
                self.material[i] = 9;
                self.height[i] = (200 - 2 * d + below(self.rng, 51)) as u8;
                self.known[i] = 1;
                // the original divides by the step here and so marks the map's corner
                let (gx, gy) = (x / STEP, y / STEP);
                for (dx, dy) in [(0, 0), (STEP, 0), (0, STEP), (STEP, STEP)] {
                    let i = self.at(gx + dx, gy + dy);
                    self.mark[i] = 1;
                }
            }
        }
    }

    /// Ponds, hills, low hills and single points.
    fn hills(&mut self) {
        for _ in 0..4 {
            let (x, y) = self.spot();
            if self.mark[self.at(x, y)] == 0 {
                let i = self.at(x, y);
                self.height[i] = 0;
                let i = self.at(x, y);
                self.known[i] = 1;
            }
        }
        for (count, base, spread) in [(200, 100, 31), (40, 65, 21)] {
            for _ in 0..count {
                let c = self.spot();
                if self.mark[self.at(c.0, c.1)] != 0 {
                    continue;
                }
                let n = 3 + below(self.rng, 7);
                for _ in 0..n {
                    let (x, y) = self.near(c, n);
                    let i = self.at(x, y);
                    self.material[i] = [0, 1, 2, 13, 14, 25, 26, 27][below(self.rng, 8) as usize];
                    self.height[i] = (base + below(self.rng, spread)) as u8;
                    self.known[i] = 1;
                }
            }
        }
        for _ in 0..1000 {
            let (x, y) = self.spot();
            let i = self.at(x, y);
            if self.mark[i] != 1 {
                self.height[i] = (50 + below(self.rng, 16)) as u8;
                self.material[i] = [0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 1, 2, 25, 26, 27][below(self.rng, 15) as usize];
                self.known[i] = 1;
            }
        }
    }

    /// The sea enters from one place on every side.
    fn sea(&mut self) {
        let quarter = (self.n - 1) / (STEP * 4) * STEP;
        let far = (self.n - 1) / STEP * STEP;
        for (side, a, b) in [(0, 60, 150), (1, 200, 400), (2, 60, 200), (3, 200, 400)] {
            let k = quarter + below(self.rng, (self.n - 1) / (STEP * 2) + 1) * STEP;
            let (x, y) = [(0, k), (k, 0), (far, k), (k, far)][side];
            self.flood(x, y, a, b);
        }
    }

    fn flood(&mut self, x: i32, mut y: i32, mut a: i32, mut b: i32) {
        while (0..self.n).contains(&x) && (0..self.n).contains(&y) {
            let i = self.at(x, y);
            let (h, set) = (self.height[i] as i32, self.known[i] == 1);
            if (set && h == 0) || self.mark[i] != 0 || (h > 90 && set && h < rand_int(self.rng, 345) - 90) {
                return;
            }
            (a, b) = (a.max(0), b.max(0));
            self.known[i] = 1;
            self.height[i] = 0;
            self.material[i] = 5;
            if a > 20 || rand_int(self.rng, a) > 4 {
                self.flood(x - STEP, y, a - 1, b - 2);
                self.flood(x + STEP, y, a - 1, b - 2);
            }
            if b < 21 && rand_int(self.rng, b) < 5 {
                return;
            }
            (a, b) = (a - 2, b - 1);
            self.flood(x, y - STEP, a, b);
            y += STEP;
        }
    }

    /// The rest, coarse to fine: every open sample takes the mean of the decided ones within
    /// `reach`, near ones counting most, give or take how much they differ.
    fn fill(&mut self) {
        for y in 0..self.n {
            for x in 0..self.n {
                let (gx, gy) = (x / STEP * STEP, y / STEP * STEP);
                let wet = |(dx, dy): (i32, i32)| {
                    let i = self.at(gx + dx, gy + dy);
                    self.height[i] == 0 && self.known[i] == 1
                };
                if [(0, 0), (STEP, 0), (0, STEP), (STEP, STEP)].into_iter().all(wet) {
                    let i = self.at(x, y);
                    self.height[i] = 0;
                }
            }
        }
        for (pass, reach) in [41, 29, 19, 13, 7, 5, 3, 2].into_iter().enumerate() {
            let level = pass as u8 + 2;
            for y in (0..self.n).step_by(reach as usize / 2) {
                for x in (0..self.n).step_by(reach as usize / 2) {
                    if self.known[self.at(x, y)] == OPEN {
                        self.fill_one(x, y, reach, level);
                    }
                }
            }
        }
    }

    fn fill_one(&mut self, x: i32, y: i32, reach: i32, level: u8) {
        let (x0, x1, y0, y1) = ((x - reach).max(0), (x + reach).min(self.n), (y - reach).max(0), (y + reach).min(self.n));
        let far = (((x - x0).pow(2) + (y - y0).pow(2)) as f32).sqrt();
        let weight = |xx: i32, yy: i32| (far - (((xx - x).pow(2) + (yy - y).pow(2)) as f32).sqrt()).powi(2);
        let (mut total, mut sum, mut mats) = (0.0f32, 0.0f32, [0.0f32; 38]);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let i = self.at(xx, yy);
                if self.known[i] < level && (xx, yy) != (x, y) {
                    let w = weight(xx, yy);
                    total += w;
                    sum += self.height[i] as f32 * w;
                    mats[self.material[i] as usize] += w;
                }
            }
        }
        let mean = sum / total;
        let mut off = 0.0f32;
        for yy in y0..y1 {
            for xx in x0..x1 {
                let i = self.at(xx, yy);
                if self.known[i] < level && (xx, yy) != (x, y) {
                    let w = weight(xx, yy);
                    off += (self.height[i] as f32 - mean).powi(2) * w;
                }
            }
        }
        let rough = (off / total).sqrt() * 1.25;
        let h = (mean as i32 + below(self.rng, rough as i32 + 1) - (rough * 0.5) as i32).clamp(0, 255);
        let i = self.at(x, y);
        self.height[i] = h as u8;
        let mut scale = |ids: &[usize], f: f32| ids.iter().for_each(|&m| mats[m] *= f);
        if h > 115 {
            scale(&[8, 9, 10], 20.0);
        }
        if h < 90 {
            scale(&[8, 9, 10], 0.1);
        }
        if rough < 30.0 {
            scale(&[18, 20], 0.05);
        }
        if h < 52 {
            scale(&[5, 6], 20.0);
        }
        if h > 55 {
            scale(&[5, 6], 0.1);
        }
        let t = self.rng.next() as f32 * mats.iter().sum::<f32>() / 32768.0;
        let (mut m, mut passed) = (0, 0.0f32);
        while m < 37 && !(passed <= t && t < passed + mats[m] + 0.1) {
            passed += mats[m];
            m += 1;
        }
        self.material[i] = self.settle(m as u8, rough as i32, h);
        self.known[i] = level;
    }

    /// Rough mountain ground turns to cliffs, high grass to rocky grass.
    fn settle(&mut self, mut m: u8, rough: i32, h: i32) -> u8 {
        if m == 9 {
            if h >= 205 {
                return m;
            }
            m = if rand_int(self.rng, 1) == 0 { 10 } else { 8 };
        }
        for from in [8, 10] {
            if m == from {
                if rough <= 30 {
                    return m;
                }
                m = if rand_int(self.rng, 1) == 0 { 20 } else { 18 };
            }
        }
        if matches!(m, 0 | 1 | 25 | 26 | 27) && h > 90 { 2 } else { m }
    }

    /// Two rivers across and two down, then their banks.
    fn rivers(&mut self) {
        for id in 20..24 {
            let (a, b) = (below(self.rng, self.n), below(self.rng, self.n));
            let (from, to) = if id < 22 { ((0, a), (self.n - 1, b)) } else { ((a, 0), (b, self.n - 1)) };
            self.river(from, to, id);
        }
        for y in 0..self.n {
            for x in 0..self.n {
                if self.mark[self.at(x, y)] < 20 {
                    continue;
                }
                for dx in -3..=3i32 {
                    for dy in -3..=3i32 {
                        let i = self.at(x + dx, y + dy);
                        let h = self.height[i];
                        self.height[i] = if dx.abs() < 3 && dy.abs() < 3 {
                            1
                        } else if h < 101 {
                            h / 2
                        } else {
                            h - 50
                        };
                        self.material[i] = 13;
                    }
                }
            }
        }
    }

    /// A walk with momentum towards `to`, round ground of 96 and more.
    fn river(&mut self, from: (i32, i32), to: (i32, i32), id: u8) {
        let side = |d: i32| if d > 0 { 1 } else { -1 };
        let towards = (side(to.0 - from.0), side(to.1 - from.1));
        let mut v = (towards.0 as f32 * 5.0, towards.1 as f32 * 5.0);
        let (mut x, mut y) = from;
        let mut left = 10_000;
        loop {
            let (ax, ay) = ((to.0 - x).abs(), (to.1 - y).abs());
            let mut moved = false;
            for _ in 0..100 {
                left -= 1;
                if left < 0 {
                    return;
                }
                let (a, b) = (below(self.rng, ax + 1), below(self.rng, ay + 1));
                let ratio = a as f32 / (b as f32 + 1.0);
                let both = ratio > 0.8 && ratio < 1.4;
                if both || a > b {
                    v.0 += towards.0 as f32;
                }
                if both || a <= b {
                    v.1 += towards.1 as f32;
                }
                if below(self.rng, 26) == 0 {
                    v.0 += self.rng.next() as f32 * 60.0 / 32768.0 + 0.1;
                    v.1 += self.rng.next() as f32 * 60.0 / 32768.0 + 0.1;
                }
                let s = 30.0 / (v.0 * v.0 + v.1 * v.1).sqrt();
                v = (v.0 * s, v.1 * s);
                let c = v.0.abs() * self.rng.next() as f32 / 32768.0 / (self.rng.next() as f32 * v.1.abs() / 32768.0 + 1.0);
                let dir = (if v.0 > 0.0 { 1 } else { -1 }, if v.1 > 0.0 { 1 } else { -1 });
                let (nx, ny) = if c > 0.5 && c < 2.0 {
                    (x + dir.0, y + dir.1)
                } else if a > b {
                    (x + dir.0, y)
                } else {
                    (x, y + dir.1)
                };
                if !(0..self.n).contains(&nx) || !(0..self.n).contains(&ny) {
                    return;
                }
                let i = self.at(nx, ny);
                if self.height[i] == 1 && self.mark[i] != id {
                    return;
                }
                if self.height[i] < 96 {
                    self.height[i] = 1;
                    self.mark[i] = id;
                    self.material[i] = 5;
                    (x, y) = (nx, ny);
                    moved = true;
                    break;
                }
                if self.height[self.at(x + dir.0, y)] > 95 {
                    v.0 -= dir.0 as f32 * 10.0;
                }
                if self.height[self.at(x, y + dir.1)] > 95 {
                    v.1 -= dir.1 as f32 * 10.0;
                }
            }
            if !moved {
                return;
            }
        }
    }

    /// A wood spreads over ground between 50 and 100.
    fn wood(&mut self, trees: &[u8], x: i32, mut y: i32, mut a: i32, mut b: i32) {
        while (0..self.n).contains(&x) && (0..self.n).contains(&y) && self.tree[self.at(x, y)] == 0 {
            let i = self.at(x, y);
            (a, b) = (a.max(0), b.max(0));
            if !(50..=100).contains(&self.height[i]) {
                return;
            }
            self.material[i] = 24;
            if trees.is_empty() {
                return;
            }
            self.tree[i] = trees[rand_int(self.rng, trees.len() as i32 - 1) as usize];
            if rand_int(self.rng, a) > 10 {
                for side in [-1, 1] {
                    let d = rand_int(self.rng, 2);
                    self.wood(trees, x + side * d, y, a - 2, b - 1);
                }
            }
            if rand_int(self.rng, b) < 11 {
                return;
            }
            (a, b) = (a - 1, b - 2);
            let d = rand_int(self.rng, 2);
            self.wood(trees, x, y - d, a, b);
            y += rand_int(self.rng, 2);
        }
    }
}

/// the original with random places: cities in file order, each 3 000 from
/// the others (measured outside 100 · level + 300), less the longer it takes, 900 from water and on
/// ground neither high nor steep.
pub fn randomize_cities(world: &mut World, rng: &mut Lcg) {
    let shore = crate::industries::shore_distance(world, world.layout.exact);
    let mut done: Vec<([f32; 2], f32)> = Vec::new();
    for c in 0..world.cities.len() {
        // the original would look forever on a map without room; the city then keeps its place
        'look: for round in 0..2_000 {
            for tries in 1..=4_000 {
                let (x, y) = (below(rng, 301), below(rng, 301));
                let apart = (3000.0 - (tries + round / 20) as f32 * 0.5).max(1500.0);
                let Ok(p) = smr_map::city_world_xy_single([x, y], SPACING) else { continue };
                // the same draws over the whole of a larger map
                let k = (world.grid - 1) as f32 / (GRID - 1) as f32;
                let p = [p[0] * k, p[1] * k];
                let g = world.to_grid(p);
                let (col, row) = (g[0].round() as i32, g[1].round() as i32);
                let n = world.grid as i32;
                let at = |x: i32, y: i32| (y.clamp(0, n - 1) * n + x.clamp(0, n - 1)) as usize;
                let close = done.iter().any(|(q, r)| (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) - r * r < apart * apart);
                if close || !(0..n).contains(&col) || !(0..n).contains(&row) || 900.0 / SPACING >= shore[at(col, row)] as f32 {
                    continue;
                }
                let spots = || (row - 8..row + 8).flat_map(|y| (col - 8..col + 8).map(move |x| at(x, y)));
                let mean = spots().map(|i| world.source[i] as f32).sum::<f32>() / 256.0;
                let spread = (spots().map(|i| (world.source[i] as f32 - mean).powi(2)).sum::<f32>() / 256.0).sqrt();
                if mean < (round / 10 + 100) as f32 && spread < (round / 50 + 5) as f32 {
                    world.cities[c].pos = p;
                    break 'look;
                }
                // a place that fails only on its ground ends the round
                break;
            }
        }
        let level = world.cities[c].level as f32;
        done.push((world.cities[c].pos, 100.0 * level + 300.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::install_dir;

    #[test]
    #[ignore = "needs the original game"]
    fn random_maps_are_playable_and_repeat_with_their_seed() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let load = |layout| World::load_layout(&install, "US_East", layout).unwrap();
        let old = load(Layout::default());
        for seed in [1, 2] {
            let layout = Layout { seed, land: true, cities: true, ..Layout::default() };
            let t = std::time::Instant::now();
            let w = load(layout);
            let wet = |w: &World| (0..GRID * GRID).filter(|&i| w.water[i] > w.source[i]).count() as f32 / (GRID * GRID) as f32;
            let woods = w.clutter_tree.iter().filter(|&&t| t > 0).count();
            eprintln!(
                "seed {seed}: {:?}, wet {:.2} (was {:.2}), {woods} trees, {} industries",
                t.elapsed(),
                wet(&w),
                wet(&old),
                w.industries.len()
            );
            assert!((0.02..0.6).contains(&wet(&w)) && woods > 2_000);
            assert!(w.source.iter().any(|&h| h > 180), "there are mountains");
            for (i, c) in w.cities.iter().enumerate() {
                assert!(w.water_surface_at(c.pos).is_none(), "{} is dry", c.name);
                assert!(w.cities[..i].iter().all(|o| (o.pos[0] - c.pos[0]).hypot(o.pos[1] - c.pos[1]) > 1500.0), "{} has room", c.name);
            }
            assert_ne!(w.cities[0].pos, old.cities[0].pos);
            assert!(w.source == load(layout).source, "the same seed gives the same land");
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn every_scenario_takes_a_random_map_and_saves_it() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let layout = Layout { seed: 7, land: true, cities: true, ..Layout::default() };
        for (folder, name) in crate::world::scenarios(&install) {
            let w = World::load_layout(&install, &folder, layout).unwrap_or_else(|e| panic!("{folder}: {e:#}"));
            let dry = w.cities.iter().filter(|c| w.water_surface_at(c.pos).is_none()).count();
            let wet = (0..GRID * GRID).filter(|&i| w.water[i] > w.source[i]).count() as f32 / (GRID * GRID) as f32;
            eprintln!("{folder}: {dry} of {} cities dry, wet {wet:.2}, {} industries", w.cities.len(), w.industries.len());
            assert_eq!(dry, w.cities.len(), "{name}");
        }
        let g = crate::game::Game::new(World::load_layout(&install, "US_East", layout).unwrap());
        let path = std::env::temp_dir().join(format!("smr-random-map-{}.json", std::process::id()));
        g.save_game(&path).unwrap();
        assert_eq!(crate::game::Game::saved_map(&install, &path).unwrap(), (g.world.files.folder.clone(), layout));
        assert!(crate::game::Game::load_game(World::load_us_east(&install).unwrap(), &path).is_err(), "another map");
        let h = crate::game::Game::load_game(World::load_layout(&install, "US_East", layout).unwrap(), &path).unwrap();
        assert_eq!(h.world.cities[0].pos, g.world.cities[0].pos);
        std::fs::remove_file(path).ok();
    }
}
