//! Trees, rocks and shrubs placed from the map atlas as the game does:
//! plane 6 green = tree uID, plane 7 = rock/shrub uID, models and random ranges from
//! RRT_Clutter.xml, per-sample seeded LCG for displacement, rotation, scale and tint.

use crate::world::World;
use anyhow::{Context, Result};
use std::path::Path;

/// One clutter model entry of RRT_Clutter.xml (angles in radians).
#[derive(Clone, Debug)]
pub struct ClutterModel {
    pub nif: String,
    pub uid: u8,
    pub roll_min: [f32; 3],
    pub roll_max: [f32; 3],
    pub displace: [f32; 2],
    pub scale: [f32; 2],
    pub hscale: [f32; 2],
    /// TintColor1..4 as 0..1 RGB.
    pub tints: [[f32; 3]; 4],
    /// Texture1..4: blend weights of the set's textures s0..s3.
    pub weights: [f32; 4],
}

#[derive(Clone, Debug, Default)]
pub struct ClutterSets {
    pub trees: Vec<ClutterModel>,
    pub rocks: Vec<ClutterModel>,
    pub shrubs: Vec<ClutterModel>,
    /// `<Textures><szTexture1..4>` of each set (trees, rocks, shrubs): samplers s0..s3.
    pub textures: [[Option<String>; 4]; 3],
}

/// A placed piece: world transform rows (p' = M p, affine 3x4), tint, and the number of the city
/// whose building it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub rows: [[f32; 4]; 3],
    pub tint: [f32; 4],
}

fn parse_rgb(s: &str) -> [f32; 3] {
    let v: Vec<f32> = s.split(',').filter_map(|p| p.trim().parse::<f32>().ok()).collect();
    std::array::from_fn(|i| v.get(i).copied().unwrap_or(255.0) / 255.0)
}

impl ClutterSets {
    pub fn load(install: &Path) -> Result<Self> {
        let root = &crate::lists::tree(install, "RRT_Clutter.xml")?;
        let set = |key: &str| -> Result<Vec<ClutterModel>> {
            let name = root.value(key).with_context(|| format!("RRT_Clutter.xml: no {key}"))?;
            let Some(models) = root.child(name).and_then(|s| s.child("Models")) else {
                return Ok(Vec::new());
            };
            let mut out = Vec::new();
            for m in models.named("Model") {
                let f = |k: &str| m.number::<f32>(k).ok().flatten().unwrap_or(0.0);
                let (Some(nif), Some(uid)) = (m.value("szModel"), m.number::<u8>("uID").ok().flatten()) else {
                    continue;
                };
                out.push(ClutterModel {
                    nif: nif.to_string(),
                    uid,
                    roll_min: [f("fXMinRoll"), f("fYMinRoll"), f("fZMinRoll")].map(f32::to_radians),
                    roll_max: [f("fXMaxRoll"), f("fYMaxRoll"), f("fZMaxRoll")].map(f32::to_radians),
                    displace: [f("fXMaxDisplace"), f("fYMaxDisplace")],
                    scale: [f("fMinScale"), f("fMaxScale")],
                    hscale: [f("fMinHScale"), f("fMaxHScale")],
                    tints: std::array::from_fn(|i| parse_rgb(m.value(&format!("TintColor{}", i + 1)).unwrap_or(""))),
                    weights: std::array::from_fn(|i| f(&format!("Texture{}", i + 1))),
                });
            }
            Ok(out)
        };
        let textures = |key: &str| -> [Option<String>; 4] {
            let t = root.value(key).and_then(|name| root.child(name)).and_then(|s| s.child("Textures"));
            std::array::from_fn(|i| t.and_then(|t| t.value(&format!("szTexture{}", i + 1))).filter(|s| !s.is_empty()).map(str::to_string))
        };
        Ok(Self {
            trees: set("szTrees")?,
            rocks: set("szRocks")?,
            shrubs: set("szShrubs")?,
            textures: [textures("szTrees"), textures("szRocks"), textures("szShrubs")],
        })
    }
}

/// The game's LCG: `s = s*0x41C64E6D + 0x3039`, value `(s>>16)&0x7FFF`.
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        ((self.0 >> 16) & 0x7FFF) as f32
    }
    /// `trunc(r*n/32768)`.
    fn pick(&mut self, n: usize) -> usize {
        (self.next() * n as f32 / 32768.0) as usize
    }
}

/// Placed models, grouped by model, with the index into `sets` lists:
/// (kind 0 tree / 1 rock / 2 shrub, model index) -> instances.
pub type Placement = Vec<((u8, usize), Vec<Instance>)>;

/// Place clutter over the whole map. `density` is Settings.ini ClutterDensity
/// (0..=3); `keep_out` lists (centre, half-diagonal) of the industries in the country, which
/// nothing stands beside.
pub fn place(world: &World, sets: &ClutterSets, density: u32, keep_out: &[([f32; 2], f32)]) -> Placement {
    let mut job = Scatter::default();
    job.advance(world, sets, density, keep_out, world.grid);
    job.finish()
}

/// Scan in row order so the same seeds and instance order are used whether
/// the scan finishes on the loading screen or spans multiple display frames.
#[derive(Default)]
pub struct Scatter {
    row: usize,
    groups: std::collections::HashMap<(u8, usize), Vec<Instance>>,
}

impl Scatter {
    pub fn advance(&mut self, world: &World, sets: &ClutterSets, density: u32, keep_out: &[([f32; 2], f32)], rows: usize) -> bool {
        let step = match density {
            0 => return true,
            1 => 4,
            2 => 3,
            _ => 2,
        };
        if world.clutter_tree.len() != world.grid * world.grid {
            return true;
        }
        static TABLE: std::sync::LazyLock<[u32; 256]> = std::sync::LazyLock::new(|| {
            let mut numbers = Lcg(123_456);
            std::array::from_fn(|_| 2 * numbers.next() as u32)
        });
        let table = &*TABLE;
        let groups = &mut self.groups;
        let end = self.row.saturating_add(rows).min(world.grid);
        for row in self.row..end {
            for col in 0..world.grid {
                let i = world.index(col, row);
                let tree = world.clutter_tree[i];
                let tree = (tree > 1 && col % step == 0 && row % step == 0 && !sets.trees.is_empty()).then_some(tree);
                let rock = world.clutter_rock.get(i).copied().unwrap_or(0);
                // most samples have nothing, so the industries are looked at last
                if tree.is_none() && rock <= 1 {
                    continue;
                }
                let centre = world.grid_to_world([col as f32, row as f32]);
                if keep_out.iter().any(|(c, r)| {
                    let d2 = (centre[0] - c[0]).powi(2) + (centre[1] - c[1]).powi(2);
                    d2 - r * r < 10_000.0
                }) {
                    continue;
                }
                let seed = table[row & 255].wrapping_mul(0x285B).wrapping_add(table[col & 255].wrapping_mul(0x24F7));
                // Thin distant models deterministically as the terrain fades away.
                if Lcg(seed).next() >= 32768.0 * world.scenery_visibility(centre).powi(3) {
                    continue;
                }
                if let Some(tree) = tree {
                    let k = sets.trees.iter().position(|m| m.uid == tree).unwrap_or_else(|| Lcg(seed).pick(sets.trees.len()));
                    groups.entry((0, k)).or_default().push(instance(world, &sets.trees[k], col, row, seed));
                }
                if rock > 1 {
                    // rocks and shrubs share the uID space, no number stands for both
                    if let Some(k) = sets.rocks.iter().position(|m| m.uid == rock) {
                        groups.entry((1, k)).or_default().push(instance(world, &sets.rocks[k], col, row, seed));
                    } else if let Some(k) = sets.shrubs.iter().position(|m| m.uid == rock) {
                        groups.entry((2, k)).or_default().push(instance(world, &sets.shrubs[k], col, row, seed));
                    }
                }
            }
        }
        self.row = end;
        end == world.grid
    }

    pub fn finish(self) -> Placement {
        let mut out: Placement = self.groups.into_iter().collect();
        out.sort_by_key(|(k, _)| *k);
        out
    }
}

/// One piece as the original puts it.
fn instance(world: &World, m: &ClutterModel, col: usize, row: usize, seed: u32) -> Instance {
    let mut r = Lcg(seed);
    let mut range = |lo: f32, hi: f32| lo + (hi - lo) * r.next() / 32768.0;
    let dx = range(0.0, m.displace[0]) - m.displace[0] / 2.0;
    let dy = range(0.0, m.displace[1]) - m.displace[1] / 2.0;
    let rx = range(m.roll_min[0], m.roll_max[0]);
    let ry = range(m.roll_min[1], m.roll_max[1]);
    let rz = range(m.roll_min[2], m.roll_max[2]);
    let s = range(m.scale[0], m.scale[1]);
    let h = range(m.hscale[0], m.hscale[1]);
    let t = range(0.0, 1.0);
    // two numbers go unused before the pair of tints
    r.next();
    r.next();
    let a = r.pick(4);
    let b = loop {
        let b = r.pick(4);
        if b != a {
            break b;
        }
    };
    let tint = std::array::from_fn(|c| if c < 3 { (1.0 - t) * m.tints[b][c] + t * m.tints[a][c] } else { 0.0 });
    let p = world.grid_to_world([col as f32 + dx, row as f32 - dy]);
    let z = world.surface_at(p).0;
    // it is scaled, turned about the vertical, and tilted by its "Y roll" about X and by its
    // "X roll" about Y (D3DXMatrixRotationYawPitchRoll)
    let rot = macroquad::prelude::Mat3::from_rotation_y(rx)
        * macroquad::prelude::Mat3::from_rotation_x(ry)
        * macroquad::prelude::Mat3::from_rotation_z(rz);
    let sc = [s, s, s * h];
    let rows = std::array::from_fn(|i| {
        let t = [p[0], p[1], z][i];
        let turned = rot.row(i);
        [turned.x * sc[0], turned.y * sc[1], turned.z * sc[2], t]
    });
    Instance { rows, tint }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::install_dir;

    #[test]
    #[ignore = "needs the original game"]
    fn us_east_has_forests() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut w = World::load_us_east(&install).unwrap();
        let sets = ClutterSets::load(&install).unwrap();
        assert_eq!(sets.trees.len(), 10);
        assert!(sets.trees.iter().any(|m| m.nif == "Pine_01.nif" && m.uid == 250));
        let placed = place(&w, &sets, 3, &[]);
        let mut job = Scatter::default();
        assert!(!job.advance(&w, &sets, 3, &[], 1));
        while !job.advance(&w, &sets, 3, &[], 37) {}
        assert_eq!(placed, job.finish(), "slicing must preserve every transform and tint");
        let trees: usize = placed.iter().filter(|(k, _)| k.0 == 0).map(|(_, v)| v.len()).sum();
        let other: usize = placed.iter().filter(|(k, _)| k.0 != 0).map(|(_, v)| v.len()).sum();
        eprintln!("trees {trees}, rocks+shrubs {other}");
        // Count the original high-density sample sites before the edge fade.
        // Then isolate the interior to check that every eligible site survives.
        let (mut candidates, mut interior) = (0, 0);
        let (mut expected, mut variance) = (0.0_f64, 0.0_f64);
        for row in (0..w.grid).step_by(2) {
            for col in (0..w.grid).step_by(2) {
                let i = w.index(col, row);
                if w.clutter_tree[i] <= 1 {
                    continue;
                }
                candidates += 1;
                let pos = w.grid_to_world([col as f32, row as f32]);
                let chance = f64::from(w.scenery_visibility(pos)).powi(3);
                expected += chance;
                variance += chance * (1.0 - chance);
                if chance == 1.0 {
                    interior += 1;
                } else {
                    w.clutter_tree[i] = 0;
                }
            }
        }
        assert!((10_000..16_000).contains(&candidates), "{candidates}");
        let core: usize = place(&w, &sets, 3, &[]).iter().filter(|(k, _)| k.0 == 0).map(|(_, v)| v.len()).sum();
        assert_eq!(core, interior);
        assert!(interior < trees && trees < candidates);
        // Allow sampling variation without pinning the exact random sequence.
        assert!((trees as f64 - expected).abs() < 5.0 * variance.sqrt(), "{trees} trees, expected about {expected}");
    }
}
