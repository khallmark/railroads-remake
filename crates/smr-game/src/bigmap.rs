//! Larger maps (ours, not in the original): the scenario's own terrain stretched at load time
//! over a bigger grid, its cities moved apart with it and new ones founded in between, named
//! after cities of the other scenarios. Nothing of it is stored; a save only keeps the size.

use crate::cities::Lcg;
use crate::world::{City, SPACING, ScenarioFiles, World, display_name, read_xml, scenarios};
use std::path::Path;

/// Sizes a map can be made in: 0 original, 1 large (1.5 times the side), 2 huge (twice).
pub const SIZES: u8 = 3;

/// Height samples per side of a map of `size`.
pub fn grid_of(size: u8) -> usize {
    crate::world::GRID + 300 * size.min(SIZES - 1) as usize
}

/// How much more of everything that is counted per map a map of `size` gets (cities,
/// industries). Less than the area grows: the map is bigger, not just the same density more.
pub fn richness(size: u8) -> f32 {
    1.0 + 0.5 * size.min(SIZES - 1) as f32
}

/// A fixed "random" number in 0..1 for sample `i` of plane `salt`.
fn noise(i: usize, salt: u64) -> f32 {
    let mut x = (i as u64).wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Where sample (c, r) of the new grid lies on the old one: the four neighbours and weights.
fn corners(n: usize, k: f32, c: usize, r: usize) -> [(usize, f32); 4] {
    let (x, y) = (c as f32 / k, r as f32 / k);
    let (x0, y0) = ((x as usize).min(n - 1), (y as usize).min(n - 1));
    let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    [(y0 * n + x0, (1.0 - fx) * (1.0 - fy)), (y0 * n + x1, fx * (1.0 - fy)), (y1 * n + x0, (1.0 - fx) * fy), (y1 * n + x1, fx * fy)]
}

/// Stretch every terrain plane of `world` to `grid` samples a side. Heights are not filtered
/// again here: call [`World::rebuild_heights`] afterwards.
pub fn stretch(world: &mut World, grid: usize) {
    let n = world.grid;
    if grid == n {
        return;
    }
    let k = (grid - 1) as f32 / (n - 1) as f32;
    let size = grid * grid;
    let old_wet: Vec<bool> = (0..n * n).map(|i| world.water[i] > world.source[i]).collect();
    let (mut source, mut water, mut blend) = (vec![0u8; size], vec![0u8; size], vec![0u8; size]);
    let (mut material, mut tint) = (vec![[0u8; 3]; size], vec![[255u8; 3]; size]);
    let (mut tree, mut rock) = (vec![0u8; size], vec![0u8; size]);
    for r in 0..grid {
        for c in 0..grid {
            let i = r * grid + c;
            let at = corners(n, k, c, r);
            // wet and dry are told apart first, so that coasts and rivers keep their shape
            let wet = at.iter().filter(|a| old_wet[a.0]).map(|a| a.1).sum::<f32>() >= 0.5;
            let side = || at.iter().filter(|a| old_wet[a.0] == wet);
            let total: f32 = side().map(|a| a.1).sum::<f32>().max(1e-6);
            let mean = |p: &[u8]| side().map(|a| p[a.0] as f32 * a.1).sum::<f32>() / total;
            let (mut s, mut w) = (mean(&world.source).round() as u8, mean(&world.water).round() as u8);
            if wet && w <= s {
                s = w.saturating_sub(1);
                w = s + 1;
            } else if !wet && w > s {
                w = s;
            }
            (source[i], water[i]) = (s, w);
            let all = |p: &dyn Fn(usize) -> f32| at.iter().map(|a| p(a.0) * a.1).sum::<f32>().round() as u8;
            blend[i] = all(&|j| world.blend[j] as f32);
            tint[i] = std::array::from_fn(|ch| all(&|j| world.tint[j][ch] as f32));
            // materials, trees and rocks are kinds, not amounts: one neighbour, drawn so that
            // their edges stay ragged and as many trees grow on a square mile as before
            let pick = |salt: u64| {
                let x = (c as f32 / k + noise(i, salt)).floor() as usize;
                let y = (r as f32 / k + noise(i, salt + 1)).floor() as usize;
                y.min(n - 1) * n + x.min(n - 1)
            };
            material[i] = world.material[pick(1)];
            let j = pick(3);
            tree[i] = world.clutter_tree.get(j).copied().unwrap_or(0);
            rock[i] = world.clutter_rock.get(j).copied().unwrap_or(0);
        }
    }
    let had = [world.clutter_tree.len() == n * n, world.clutter_rock.len() == n * n];
    world.grid = grid;
    world.source = source;
    world.water = water;
    world.blend = blend;
    world.material = material;
    world.tint = tint;
    if had[0] {
        world.clutter_tree = tree;
    }
    if had[1] {
        world.clutter_rock = rock;
    }
}

/// Cities of the other scenarios, by name and tag, none of that name on this map already.
fn spare_names(install: &Path, world: &World) -> Vec<(String, String)> {
    let mut names: Vec<(String, String)> = Vec::new();
    for (folder, _) in scenarios(install) {
        // Keep the seeded name pool identical on installations with and without the Mac holiday map.
        if folder == "Santa" {
            continue;
        }
        let Ok(files) = ScenarioFiles::find(install, &folder) else { continue };
        let Some(Ok(xml)) = files.cities.as_ref().map(|p| read_xml(p)) else { continue };
        for node in xml.tree.named("City") {
            let Some(tag) = node.value("szName") else { continue };
            let name = display_name(tag);
            if !names.iter().any(|n| n.0 == name) && !world.cities.iter().any(|c| c.name == name) {
                names.push((name, tag.to_string()));
            }
        }
    }
    names
}

/// Found the extra cities of a large map: on dry, fairly level ground away from the others.
/// The room asked for shrinks the longer a place is looked for.
pub fn add_cities(world: &mut World, install: &Path, rng: &mut Lcg) {
    let wanted = ((world.cities.len() as f32) * (richness(world.layout.size) - 1.0)).round() as usize;
    if wanted == 0 {
        return;
    }
    let mut names = spare_names(install, world);
    let shore = crate::industries::shore_distance(world, world.layout.exact);
    let reach = world.map_half() * 0.9;
    let grid = world.grid as i64;
    let below = |rng: &mut Lcg, n: usize| ((rng.next() as f32 * n as f32 / 32768.0) as usize).min(n.saturating_sub(1));
    for _ in 0..wanted {
        if names.is_empty() {
            break;
        }
        let mut found = None;
        for tries in 0..20_000 {
            let p: [f32; 2] = std::array::from_fn(|_| (rng.next() as f32 / 32768.0 * 2.0 - 1.0) * reach);
            let apart = (4500.0 - tries as f32 * 0.25).max(2200.0);
            if world.cities.iter().any(|c| (c.pos[0] - p[0]).hypot(c.pos[1] - p[1]) < apart) {
                continue;
            }
            let g = world.to_grid(p);
            let (col, row) = (g[0].round() as i64, g[1].round() as i64);
            if col < 12 || row < 12 || col >= grid - 12 || row >= grid - 12 {
                continue;
            }
            if 900.0 / SPACING >= shore[world.index(col as usize, row as usize)] as f32 {
                continue;
            }
            let spots = || (row - 8..row + 8).flat_map(|y| (col - 8..col + 8).map(move |x| (x as usize, y as usize)));
            let mean = spots().map(|(x, y)| world.source[world.index(x, y)] as f32).sum::<f32>() / 256.0;
            let spread = (spots().map(|(x, y)| (world.source[world.index(x, y)] as f32 - mean).powi(2)).sum::<f32>() / 256.0).sqrt();
            if mean < (110 + tries / 200) as f32 && spread < (6 + tries / 1000) as f32 {
                found = Some(p);
                break;
            }
        }
        let Some(pos) = found else { break };
        let level = match below(rng, 10) {
            0 => 2,
            1..=3 => 1,
            _ => 0,
        };
        // one that the map has under another spelling gives way to the next (the draws stay as they were)
        let (drawn, n) = (below(rng, names.len()), names.len());
        let free = (0..n).map(|k| (drawn + k) % n).find(|&k| crate::world::city_tagged(&world.cities, &names[k].1).is_none());
        names.swap(drawn, free.unwrap_or(drawn));
        let (name, tag) = names.remove(drawn);
        let turn = below(rng, 8) as f32 * std::f32::consts::FRAC_PI_4;
        world.cities.push(City { name, tag, level, first_level: level, pos, landmark: None, start: false, turn, songs: Vec::new() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::landscape::Layout;
    use crate::world::install_dir;

    #[test]
    fn city_placement_only_changes_fixed_scenario_sites() {
        let current = Layout::default();
        let original = current.with_original_sites("US_East", true);
        assert_eq!(original, Layout { manhattan: false, regional: false, ..current });
        assert_eq!(current.with_original_sites("US_East", false), current);
        assert_eq!(current.with_original_sites("Santa", true), current);
        for layout in [Layout { cities: true, ..current }, Layout { land: true, ..current }] {
            assert_eq!(layout.with_original_sites("US_East", true), layout);
        }
        assert_eq!(serde_json::from_value::<Layout>(serde_json::to_value(original).unwrap()).unwrap(), original);
    }

    #[test]
    fn saves_before_manhattan_keep_the_original_site() {
        let old: Layout = serde_json::from_str(r#"{"seed":1830,"land":false,"cities":false,"size":2}"#).unwrap();
        assert!(!old.manhattan && !Layout::old().manhattan);
        assert!(serde_json::from_str::<Layout>(&serde_json::to_string(&Layout::default()).unwrap()).unwrap().manhattan);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn northeast_new_york_is_between_the_rivers() {
        let install = install_dir();
        let ny = |w: &World| w.cities.iter().find(|c| c.tag == "TAG_US_NORTHEAST_NAME_NEW_YORK").unwrap().pos;
        for size in 0..SIZES {
            let layout = Layout { size, ..Layout::default() };
            let w = World::load_layout(&install, "US_East", layout.with_original_sites("US_East", false)).unwrap();
            let original = World::load_layout(&install, "US_East", layout.with_original_sites("US_East", true)).unwrap();
            let [x, y] = original.to_grid(ny(&original));
            assert!((x - 419.2 * original.spread()).abs() < 0.001);
            assert!((y - 216.0 * original.spread()).abs() < 0.001);
            let k = w.spread();
            let pos = ny(&w);
            assert_eq!(w.to_grid(pos), [448.0 * k, 156.0 * k]);
            assert!(!w.in_water(pos));
            let wet = |col: f32, row: f32| w.flooded((col * k) as usize, (row * k) as usize);
            assert!(wet(434.0, 156.0) && wet(468.0, 156.0) && wet(448.0, 176.0));
        }
        let old = World::load_layout(&install, "US_East", Layout { size: 2, manhattan: false, ..Layout::default() }).unwrap();
        assert_eq!(old.to_grid(ny(&old)), [838.4, 432.0]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn large_maps_keep_the_land_and_add_cities() {
        let install = install_dir();
        if !install.join("Assets").is_dir() {
            return;
        }
        let load = |size| World::load_layout(&install, "US_East", Layout { size, ..Layout::default() }).unwrap();
        let small = load(0);
        let wet = |w: &World| (0..w.grid * w.grid).filter(|&i| w.water[i] > w.source[i]).count() as f32 / (w.grid * w.grid) as f32;
        for size in [1, 2] {
            let w = load(size);
            assert_eq!(w.grid, grid_of(size));
            assert_eq!(w.heights.len(), w.grid * w.grid);
            assert!((wet(&w) - wet(&small)).abs() < 0.03, "water {} {}", wet(&w), wet(&small));
            assert!(w.cities.len() > small.cities.len());
            assert!(w.industries.len() > small.industries.len());
            // the scenario's own cities keep their place on the picture of the map
            let k = w.map_half() / small.map_half();
            for (a, b) in small.cities.iter().zip(&w.cities) {
                assert_eq!(a.name, b.name);
                assert!((a.pos[0] * k - b.pos[0]).abs() < 1.0 && (a.pos[1] * k - b.pos[1]).abs() < 1.0);
            }
            let again = load(size);
            assert!(again.source == w.source && again.cities.len() == w.cities.len());
        }
    }
}
