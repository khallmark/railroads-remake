//! NIF models from the game, read with `smr-nif`: geometry in the stored (bind) pose plus
//! the node hierarchy and skin bindings needed to pose them with KF animations.

use crate::assets::{Assets, stem};
use crate::light::AROUND;
use anyhow::{Context, Result, ensure};
use smr_nif::{Get, Nif, Value};

/// Where a train vehicle couples and turns, in model units along its length (+Y ahead): nodes
/// `dummy_hookup_front/back` and `dummy_pivot_front/back` of its `_dummies.nif`.
#[derive(Clone, Copy, Debug)]
pub struct Couplings {
    pub front: f32,
    pub back: f32,
    pub pivots: [f32; 2],
}

impl Couplings {
    /// `file`: the `szDummyModel` of the vehicle, whatever its ending; without one its own model has
    /// them. A vehicle with no hookups is coupled at its ends.
    pub fn load(assets: &Assets, file: &str, kfm: &str) -> Option<Self> {
        let name = if file.is_empty() { assets.kfm_nif(kfm)? } else { format!("{}.nif", stem(file)) };
        let nif = Nif::parse(&assets.read(&name).ok()?).ok()?;
        let y = |node: &str| {
            nif.blocks
                .iter()
                .filter(|b| b.fields.get("Translation").is_some())
                .find(|b| b.text("Name").eq_ignore_ascii_case(node))
                .and_then(|b| b.fields.floats("Translation").get(1).copied())
        };
        let (front, back) = match (y("dummy_hookup_front"), y("dummy_hookup_back")) {
            (Some(front), Some(back)) => (front, back),
            (front, back) => {
                let all = Model::load(assets, &assets.kfm_nif(kfm)?).ok()?;
                (front.unwrap_or(all.max[1]), back.unwrap_or(all.min[1]))
            }
        };
        let pivots = [y("dummy_pivot_front").unwrap_or(1.0), y("dummy_pivot_back").unwrap_or(-1.0)];
        Some(Self { front, back, pivots })
    }

    pub fn length(&self) -> f32 {
        (self.front - self.back).abs()
    }
}

/// How a part is drawn: what light it takes and what of it is seen through.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surface {
    /// None: lit from the cube map, with the part's own maps (`RRT_NormalMap_…`).
    pub plain: Option<Plain>,
    /// How much alpha a point of its texture needs more than to be drawn at all; those that are
    /// drawn are as solid as their alpha. None: all of it is solid.
    pub cut: Option<f32>,
    /// It is sorted: drawn after what is solid, the farthest first.
    pub late: bool,
    /// It hides nothing that is drawn after it (foam, rays of light).
    pub sheer: bool,
    /// Its colours are added to what is behind it.
    pub adds: Option<Adds>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Adds {
    /// As strong as its alpha.
    ByAlpha,
    Whole,
}

/// Light without maps: what a part has in any case, and what the sun gives a vertex that faces it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plain {
    /// What its material gives off, whatever the colour of its vertices.
    pub glow: [f32; 3],
    pub own: [f32; 3],
    pub sun: [f32; 3],
    /// Lit by the graphics card itself, no shader: the size of the model does not matter.
    pub fixed: bool,
}

impl Plain {
    /// `RRT_SimpleShader`.
    const SIMPLE: Self = Self { glow: [0.0; 3], own: [AROUND; 3], sun: [1.0; 3], fixed: false };
    /// `RRT_NoLightingShader`: as bright as its texture.
    const BRIGHT: Self = Self { glow: [0.0; 3], own: [1.0; 3], sun: [0.0; 3], fixed: false };
}

/// Geometry of one shape, already in model space.
#[derive(Clone, Debug)]
pub struct SubMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 4]>,
    /// Vertex colours as stored, even when the shape ignores them for shading (clutter
    /// uses them to mask the tint).
    pub raw_colors: Vec<[f32; 4]>,
    pub triangles: Vec<[u32; 3]>,
    /// Base texture file name (no directory).
    pub texture: Option<String>,
    /// Normal map (shader texture map 1): its alpha masks where the train colour shows.
    pub normal_map: Option<String>,
    /// Shine and reflection masks (shader maps 2 and 3).
    pub spec_map: Option<String>,
    pub env_mask: Option<String>,
    /// What it reflects: engines and cars name another cube map than buildings.
    pub env_map: Option<String>,
    pub surface: Surface,
    /// How the picture lies on it.
    pub(crate) slides: crate::sliding::Slides,
    /// The nodes that have its material and those that have its pictures, itself among them:
    /// shapes share both, and what an animation does to those of one it does to all.
    pub(crate) material: Vec<usize>,
    pub(crate) picture: Vec<usize>,
    /// Node names from the root down to the shape.
    pub path: Vec<String>,
    /// Untransformed vertex data and how it follows the nodes.
    pub(crate) rest: Vec<[f32; 3]>,
    pub(crate) rest_normals: Vec<[f32; 3]>,
    pub(crate) binding: Binding,
    /// Our cars: how far along the car each bone stands from where the model has it.
    pub(crate) spread: Vec<f32>,
    /// The node of the shape itself, whatever bones move it.
    pub(crate) node: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum Binding {
    /// Moves with one node.
    Rigid(usize),
    /// Bones (node, skin transform), per-vertex (bone, weight) lists, and its own place.
    Skin(Vec<(usize, Xf)>, Vec<Vec<(u16, f32)>>, Option<Own>),
}

/// A skinned shape keeps its own place too: what its bones make of it is moved from the root of
/// the skeleton to where the shape is.
#[derive(Clone, Debug)]
pub(crate) struct Own {
    shape: usize,
    root: usize,
    skin: Xf,
}

impl SubMesh {
    pub(crate) fn bones(&self, world: &[Xf]) -> Vec<Xf> {
        let mut all = self.binding.bones(world);
        for (b, d) in all.iter_mut().zip(&self.spread) {
            b.trans[1] += d;
        }
        all
    }
}

impl Binding {
    /// Where its bones put it, with the nodes standing so.
    fn bones(&self, world: &[Xf]) -> Vec<Xf> {
        match self {
            Binding::Rigid(n) => vec![world[*n]],
            Binding::Skin(bones, _, own) => {
                let off = own.as_ref().map_or(Xf::ID, |o| world[o.shape].then(&o.skin).then(&world[o.root].back()));
                bones.iter().map(|(n, skin)| off.then(&world[*n].then(skin))).collect()
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    /// The first with its name: the one an animation means by it.
    pub(crate) first: bool,
    /// Its place in the file.
    pub(crate) block: usize,
    /// Parent node; parents come before their children.
    pub parent: Option<usize>,
    pub(crate) local: Xf,
    /// It keeps to the ground of the map; true: and lies along it.
    pub(crate) ground: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub name: String,
    pub parts: Vec<SubMesh>,
    pub nodes: Vec<Node>,
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// Positions and normals of a part.
pub type Shape = (Vec<[f32; 3]>, Vec<[f32; 3]>);

/// Rigid transform: p' = rot * (scale * p) + trans; `rot` columns are basis vectors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Xf {
    pub(crate) rot: [[f32; 3]; 3],
    pub(crate) trans: [f32; 3],
    pub(crate) scale: f32,
}

impl Xf {
    pub(crate) const ID: Xf = Xf { rot: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], trans: [0.0; 3], scale: 1.0 };
    pub(crate) fn apply_dir(&self, v: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| (0..3).map(|j| self.rot[i][j] * v[j]).sum())
    }
    pub(crate) fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let r = self.apply_dir(p.map(|c| c * self.scale));
        std::array::from_fn(|i| r[i] + self.trans[i])
    }
    pub(crate) fn matrix(&self) -> macroquad::prelude::Mat4 {
        let col = |c: usize| {
            macroquad::prelude::Vec3::from(self.apply_dir(std::array::from_fn(|k| if k == c { self.scale } else { 0.0 }))).extend(0.0)
        };
        macroquad::prelude::Mat4::from_cols(col(0), col(1), col(2), macroquad::prelude::Vec3::from(self.trans).extend(1.0))
    }
    /// What undoes it.
    pub(crate) fn back(&self) -> Xf {
        let rot = std::array::from_fn(|i| std::array::from_fn(|j| self.rot[j][i]));
        let mut back = Xf { rot, trans: [0.0; 3], scale: 1.0 / self.scale };
        back.trans = back.apply(self.trans).map(|c| -c);
        back
    }
    /// `share` of the way from it to `to`.
    fn toward(&self, to: &Xf, share: f32) -> Xf {
        use macroquad::prelude::{Mat3, Quat, Vec3};
        let turn = |x: &Xf| Quat::from_mat3(&Mat3::from_cols_array_2d(&x.rot));
        Xf {
            rot: Mat3::from_quat(turn(self).lerp(turn(to), share)).to_cols_array_2d(),
            trans: Vec3::from(self.trans).lerp(to.trans.into(), share).into(),
            scale: self.scale + (to.scale - self.scale) * share,
        }
    }
    /// parent ∘ child
    pub(crate) fn then(&self, child: &Xf) -> Xf {
        let rot = std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| self.rot[i][k] * child.rot[k][j]).sum()));
        Xf { rot, trans: self.apply(child.trans), scale: self.scale * child.scale }
    }
}

pub(crate) fn local_xf(b: &impl Get) -> Xf {
    let t = b.floats("Translation");
    let m = b.floats("Rotation");
    let mut x = Xf::ID;
    if t.len() == 3 {
        x.trans = [t[0], t[1], t[2]];
    }
    if m.len() == 9 {
        // Stored row-major and applied to column vectors (Gamebryo NiMatrix3 * NiPoint3);
        // verified on the skinned Grasshopper, which only comes out upright this way.
        x.rot = std::array::from_fn(|i| std::array::from_fn(|j| m[i * 3 + j]));
    }
    let s = b.float("Scale");
    x.scale = if s == 0.0 { 1.0 } else { s };
    x
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

impl Model {
    pub fn load(assets: &Assets, nif_name: &str) -> Result<Self> {
        let bytes = assets.read(nif_name)?;
        let nif = Nif::parse(&bytes).with_context(|| format!("parsing {nif_name}"))?;
        let mut parts = Vec::new();
        let mut world = vec![None; nif.blocks.len()];
        let mut nodes = Vec::new();
        let mut node_of = vec![usize::MAX; nif.blocks.len()];
        for &root in &nif.roots {
            if root >= 0 {
                world_xfs(&nif, root as usize, Xf::ID, &mut world, None, &mut nodes, &mut node_of, 0)?;
            }
        }
        for &root in &nif.roots {
            if root >= 0 {
                walk(&nif, &world, &node_of, root as usize, &mut Vec::new(), &mut parts, 0, &[])?;
            }
        }
        ensure!(!parts.is_empty(), "{nif_name} has no geometry");
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in parts.iter().flat_map(|p: &SubMesh| p.positions.iter()) {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        Ok(Self { name: nif_name.to_string(), parts, nodes, min, max })
    }

    /// A model by name; `file.nif#state` is a wagon in the pose of its
    /// `file_car_layer_<state>.kf`: the KF puts the load from the loading platform onto the car
    /// and switches it off on an empty one. Without such a KF the stored pose is used.
    pub fn load_state(assets: &Assets, name: &str) -> Result<Self> {
        let Some((file, state)) = name.split_once('#') else { return Self::load(assets, name) };
        let mut m = Self::load(assets, file)?;
        if file.to_lowercase().starts_with("gantry") {
            m.set_lights(assets, file, state);
            return Ok(m);
        }
        // the roundhouses: `#wheel` the turning part, `#rays` the light drawn over what it falls
        // on, `#bright` what shines by itself, `#hall` the rest
        if ["turntable.nif", "roundhouse.nif"].contains(&file.to_lowercase().as_str()) {
            const RAYS: [&str; 7] =
                ["FloorLights", "LightRays", "GroundSunLight_tt", "Lightfloor_tt", "SunRay_tt", "Lightray_tt", "PolyMesh"];
            m.parts.retain(|p| {
                let has = |names: &[&str]| p.path.iter().any(|n| names.contains(&n.as_str()));
                let kind = if has(&RAYS) {
                    "rays"
                } else if has(&["Sky", "Outside", "LightGlow"]) {
                    "bright"
                } else if has(&["Dummy_turntablerotation"]) {
                    "wheel"
                } else {
                    "hall"
                };
                kind == state
            });
            for p in m.parts.iter_mut().filter(|_| state == "rays") {
                p.surface.cut = None;
            }
            return Ok(m);
        }
        let kf = format!("{}_car_layer_{state}.kf", file.to_lowercase().trim_end_matches(".nif"));
        if !assets.contains(&kf) {
            return Ok(m);
        }
        let s = crate::anim::Sequence::load(assets, &kf)?;
        let mut locals = m.rest_locals();
        s.sample(&m, 0.0, &mut locals);
        let posed = m.pose(&locals);
        for (p, (pos, normals)) in m.parts.iter_mut().zip(posed) {
            (p.positions, p.normals) = (pos, normals);
        }
        // the KFs switch some loads off in every state (logs, cows, wool): on a loaded wagon
        // they stand on it, while the loading platform's own pile lies far to the side
        let loaded = !state.starts_with("empty");
        let mut parts = std::mem::take(&mut m.parts);
        parts.retain(|p| !m.hangs(p, &s.hidden) || loaded && p.positions.iter().all(|v| v[0].abs() < 100.0));
        m.parts = parts;
        let points = || m.parts.iter().flat_map(|p| p.positions.iter());
        m.min = std::array::from_fn(|k| points().map(|p| p[k]).fold(f32::MAX, f32::min));
        m.max = std::array::from_fn(|k| points().map(|p| p[k]).fold(f32::MIN, f32::max));
        Ok(m)
    }

    /// Lights of a signal, one letter per set (`r` or `g`): the KF of each set moves the lit lens
    /// of its colour in front of the other.
    fn set_lights(&mut self, assets: &Assets, file: &str, state: &str) {
        let stem = file.to_lowercase().trim_end_matches(".nif").to_string();
        let mut locals = self.rest_locals();
        for (k, c) in state.chars().enumerate() {
            let set = (k + 1) * 10;
            let color = if c == 'r' { "red" } else { "green" };
            if let Ok(s) = crate::anim::Sequence::load(assets, &format!("{stem}_dummy_lights_set{set}_set_{set}_{color}.kf")) {
                s.sample(self, 0.0, &mut locals);
            }
        }
        let posed = self.pose(&locals);
        for (p, (pos, normals)) in self.parts.iter_mut().zip(posed) {
            p.positions = pos;
            // a file without normals has them worked out at loading
            if normals.len() == p.normals.len() {
                p.normals = normals;
            }
        }
    }

    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|p| p.triangles.len()).sum()
    }
}

/// What the artist wrote on a node about the ground: the original looks after those
/// marked `Static` only when the model is moved, which comes to the same.
fn ground_of(nif: &Nif, b: &smr_nif::Block) -> Option<bool> {
    let notes = b
        .list("Extra Data List")
        .iter()
        .filter_map(|l| if let Value::Link(l) = l { nif.blocks.get(usize::try_from(*l).ok()?) } else { None });
    let notes: Vec<String> = notes.filter(|e| e.ty == "NiStringExtraData").map(|e| e.text("String Data")).collect();
    let has = |words: [&str; 2]| notes.iter().any(|n| n.split_whitespace().any(|w| words.contains(&w)));
    if has(["ContourTiltNode", "ContourStaticTiltNode"]) { Some(true) } else { has(["ContourNode", "ContourStaticNode"]).then_some(false) }
}

#[allow(clippy::too_many_arguments)]
fn world_xfs(
    nif: &Nif,
    i: usize,
    parent: Xf,
    world: &mut [Option<Xf>],
    parent_node: Option<usize>,
    nodes: &mut Vec<Node>,
    node_of: &mut [usize],
    depth: usize,
) -> Result<()> {
    ensure!(depth < 64, "scene graph too deep");
    let b = nif.blocks.get(i).context("bad link")?;
    if !smr_nif::Schema::get().is_a(&b.ty, "NiAVObject") || world[i].is_some() {
        return Ok(());
    }
    let local = local_xf(b);
    let xf = parent.then(&local);
    world[i] = Some(xf);
    node_of[i] = nodes.len();
    let name = b.text("Name");
    nodes.push(Node { first: nodes.iter().all(|n| n.name != name), name, block: i, parent: parent_node, local, ground: ground_of(nif, b) });
    let me = Some(node_of[i]);
    for c in b.list("Children") {
        if let Value::Link(l) = c
            && *l >= 0
        {
            world_xfs(nif, *l as usize, xf, world, me, nodes, node_of, depth + 1)?;
        }
    }
    Ok(())
}

fn walk(
    nif: &Nif,
    world: &[Option<Xf>],
    node_of: &[usize],
    i: usize,
    path: &mut Vec<String>,
    out: &mut Vec<SubMesh>,
    depth: usize,
    held: &[usize],
) -> Result<()> {
    ensure!(depth < 64, "scene graph too deep");
    let b = nif.blocks.get(i).context("bad link")?;
    let schema = smr_nif::Schema::get();
    if !schema.is_a(&b.ty, "NiAVObject") {
        return Ok(());
    }
    // hidden objects (flag bit 0) are not drawn
    if b.int("Flags") & 1 != 0 {
        return Ok(());
    }
    let xf = world[i].unwrap_or(Xf::ID);
    // a property holds for all under a node that have none of its kind (the froth of reefs)
    let mut held = held.to_vec();
    for p in b.list("Properties") {
        if let Value::Link(l) = p
            && let Some(l) = usize::try_from(*l).ok().filter(|&l| l < nif.blocks.len())
        {
            held.retain(|&h| nif.blocks[h].ty != nif.blocks[l].ty);
            held.push(l);
        }
    }
    path.push(b.text("Name"));
    if schema.is_a(&b.ty, "NiNode") {
        for c in b.list("Children") {
            if let Value::Link(l) = c
                && *l >= 0
            {
                walk(nif, world, node_of, *l as usize, path, out, depth + 1, &held)?;
            }
        }
    } else if (b.ty == "NiTriShape" || b.ty == "NiTriStrips")
        && let Some(data) = b.link("Data").and_then(|d| nif.blocks.get(d))
    {
        out.push(shape(nif, world, node_of, node_of[i], b, data, &held, &xf, path.clone()));
    }
    path.pop();
    Ok(())
}

fn skin_of(b: &impl Get) -> Xf {
    b.get("Skin Transform").map(local_xf).unwrap_or(Xf::ID)
}

/// Per-vertex blend of bone transforms for a skinned shape, in its bind pose.
fn skin_blend(nif: &Nif, world: &[Option<Xf>], b: &smr_nif::Block, xf: &Xf, n: usize) -> Option<Vec<Vec<(f32, Xf)>>> {
    let inst = nif.blocks.get(b.link("Skin Instance")?)?;
    let data = nif.blocks.get(inst.link("Data")?)?;
    let root = inst.link("Skeleton Root").and_then(|r| world.get(r).copied().flatten());
    let off = root.map_or(Xf::ID, |r| xf.then(&skin_of(data)).then(&r.back()));
    let mut per_vertex = vec![Vec::new(); n];
    for (bone, bd) in inst.list("Bones").iter().zip(data.list("Bone List")) {
        let Value::Link(l) = bone else { continue };
        let bone_world = (*l >= 0).then(|| world.get(*l as usize).copied().flatten()).flatten()?;
        let m = off.then(&bone_world.then(&skin_of(bd)));
        for &[v, wt] in bd.rows("Vertex Weights") {
            let v = v as usize;
            if v < n && wt > 0.0 {
                per_vertex[v].push((wt, m));
            }
        }
    }
    Some(per_vertex)
}

#[allow(clippy::too_many_arguments)]
fn shape(
    nif: &Nif,
    world: &[Option<Xf>],
    node_of: &[usize],
    node: usize,
    b: &smr_nif::Block,
    data: &smr_nif::Block,
    held: &[usize],
    xf: &Xf,
    path: Vec<String>,
) -> SubMesh {
    let raw: Vec<[f32; 3]> = data.rows("Vertices").to_vec();
    let raw_n: Vec<[f32; 3]> = data.rows("Normals").to_vec();
    let skin = skin_blend(nif, world, b, xf, raw.len());
    let binding = skin_binding(nif, node_of, b, node, raw.len()).unwrap_or(Binding::Rigid(node));
    let blend = |k: usize, v: [f32; 3], dir: bool| -> [f32; 3] {
        match skin.as_ref().map(|s| &s[k]) {
            Some(ws) if !ws.is_empty() => {
                let mut acc = [0.0f32; 3];
                for (w, m) in ws {
                    let p = if dir { m.apply_dir(v) } else { m.apply(v) };
                    for c in 0..3 {
                        acc[c] += w * p[c];
                    }
                }
                acc
            }
            _ if dir => xf.apply_dir(v),
            _ => xf.apply(v),
        }
    };
    let positions: Vec<[f32; 3]> = raw.iter().enumerate().map(|(k, &p)| blend(k, p, false)).collect();
    let mut normals: Vec<[f32; 3]> = raw_n.iter().enumerate().map(|(k, &p)| blend(k, p, true)).collect();
    if normals.len() != positions.len() {
        normals = vec![[0.0, 0.0, 1.0]; positions.len()];
    }
    let colors: Vec<[f32; 4]> = match data.rows("Vertex Colors") {
        l if l.len() == positions.len() => l.to_vec(),
        _ => vec![[1.0; 4]; positions.len()],
    };

    // properties: base texture, light and alpha
    let mut texture = None;
    let mut uv_set = 0usize;
    let (mut normal_map, mut spec_map, mut env_mask, mut env_map) = (None, None, None, None);
    let shader = if b.int("Has Shader") != 0 { b.text("Shader Name") } else { String::new() };
    let mut surface = Surface::default();
    let mut slides = crate::sliding::Slides::default();
    let (mut around, mut glow, mut by_sun, mut by_vertex) = ([1.0; 3], [0.0; 3], true, 0);
    let mut ignore_colors = !shader.is_empty();
    let mut two_sided = false;
    let mut paint = [1.0; 3];
    for prop in held.iter().map(|&h| &nif.blocks[h]) {
        match prop.ty.as_str() {
            // bit 1: it writes depth
            "NiZBufferProperty" => surface.sheer = prop.int("Flags") & 2 == 0,
            "NiAlphaProperty" => {
                let flags = prop.int("Flags");
                // bit 9: tested, "greater than" in all of the game's; bit 13: not sorted
                surface.cut = Some(if flags & 1 << 9 != 0 { prop.int("Threshold") as f32 / 255.0 } else { 0.0 });
                surface.late = flags & 1 << 13 == 0;
                // to what is there with all of its strength: from what, 0 = one, 6 = its alpha
                surface.adds =
                    (flags & 1 != 0 && flags >> 5 & 15 == 0).then_some(if flags >> 1 & 15 == 0 { Adds::Whole } else { Adds::ByAlpha });
            }
            "NiStencilProperty" => two_sided = prop.int("Draw Mode") == 3,
            "NiMaterialProperty" => {
                for (name, to) in [("Diffuse Color", &mut paint), ("Ambient Color", &mut around), ("Emissive Color", &mut glow)] {
                    if let Some(Value::Floats(f)) = prop.get(name) {
                        *to = std::array::from_fn(|k| f.get(k).copied().unwrap_or(1.0));
                    }
                }
            }
            // Vertex Mode 0 = SRC_IGNORE: colours are not used for shading (trees keep wind
            // weights in them); 1: they stand for the glow of the material, 2: for its colours
            "NiVertexColorProperty" => {
                by_vertex = prop.int("Vertex Mode");
                ignore_colors |= by_vertex == 0;
                // lighting mode 0: it only glows
                by_sun = prop.int("Lighting Mode") != 0;
            }
            "NiTexturingProperty" => {
                slides = crate::sliding::Slides::read(nif, prop);
                for (index, slot) in [(0, &mut env_map), (1, &mut normal_map), (2, &mut spec_map), (3, &mut env_mask)] {
                    if let Some(src) = prop
                        .list("Shader Textures")
                        .iter()
                        .find(|s| s.int("Is Used") != 0 && s.int("Map Index") == index)
                        .and_then(|s| s.get("Texture Data"))
                        .and_then(|d| d.link("Source"))
                        .and_then(|s| nif.blocks.get(s))
                    {
                        let name = src.text("File Name");
                        if !name.is_empty() {
                            *slot = Some(file_name(&name));
                        }
                    }
                }
                let desc = if prop.int("Has Base Texture") != 0 { prop.get("Base Texture") } else { None };
                let desc = desc
                    .or_else(|| prop.list("Shader Textures").iter().find(|s| s.int("Is Used") != 0).and_then(|s| s.get("Texture Data")));
                if let Some(d) = desc {
                    uv_set = d.int("UV Set").max(0) as usize;
                    if let Some(src) = d.link("Source").and_then(|s| nif.blocks.get(s)) {
                        let name = src.text("File Name");
                        if !name.is_empty() {
                            texture = Some(file_name(&name));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    surface.plain = match shader.as_str() {
        s if s.starts_with("RRT_NormalMap") => None,
        s if s.starts_with("RRT_Simple") => Some(Plain::SIMPLE),
        s if s.starts_with("RRT_NoLighting") => Some(Plain::BRIGHT),
        _ => {
            if by_vertex == 2 && data.int("Has Vertex Colors") != 0 {
                (around, paint) = ([1.0; 3], [1.0; 3]);
            }
            let lit = if by_sun { 1.0 } else { 0.0 };
            Some(Plain { glow, own: around.map(|c| AROUND * c * lit), sun: paint.map(|c| c * lit), fixed: true })
        }
    };
    let sharing = |kind: &str| -> Vec<usize> {
        let mine = held.iter().find(|&&h| nif.blocks[h].ty == kind);
        let has = |i: &usize| {
            nif.blocks[*i].list("Properties").iter().any(|l| matches!(l, Value::Link(l) if mine.is_some_and(|&m| m as i32 == *l)))
        };
        (0..nif.blocks.len()).filter(|&i| node_of[i] != usize::MAX).filter(has).map(|i| node_of[i]).collect()
    };
    let (material, picture) = (sharing("NiMaterialProperty"), sharing("NiTexturingProperty"));
    let raw_colors = colors.clone();
    let mut colors = if ignore_colors { vec![[1.0; 4]; colors.len()] } else { colors };
    if texture.is_none() && surface.plain.is_none_or(|p| !p.fixed) {
        // its shader reads black where there is no picture
        colors.iter_mut().for_each(|c| c[..3].fill(0.0));
    }
    let uv_sets = data.list("UV Sets");
    let uvs: Vec<[f32; 2]> = match uv_sets.get(uv_set).or(uv_sets.first()) {
        Some(Value::Table(l)) if l.rows::<2>().len() == positions.len() => l.rows().to_vec(),
        _ => vec![[0.0; 2]; positions.len()],
    };

    let mut triangles = Vec::new();
    if data.ty == "NiTriShapeData" {
        triangles.extend(data.rows("Triangles").iter().map(|t: &[f32; 3]| t.map(|v| v as u32)));
    } else {
        for strip in data.list("Points") {
            let Value::List(s) = strip else { continue };
            let idx: Vec<u32> = s
                .iter()
                .map(|v| match v {
                    Value::Int(i) => *i as u32,
                    _ => 0,
                })
                .collect();
            for k in 2..idx.len() {
                let (a, b, c) = (idx[k - 2], idx[k - 1], idx[k]);
                if a == b || b == c || a == c {
                    continue;
                }
                triangles.push(if k % 2 == 0 { [a, b, c] } else { [a, c, b] });
            }
        }
    }
    let n = positions.len() as u32;
    triangles.retain(|t| t.iter().all(|&i| i < n));
    // only the front of a triangle is drawn; parts marked DRAW_BOTH get the back as well
    if two_sided {
        triangles.extend(triangles.clone().iter().map(|&[a, b, c]| [a, c, b]));
    }
    SubMesh {
        positions,
        normals,
        uvs,
        colors,
        raw_colors,
        triangles,
        texture,
        normal_map,
        spec_map,
        env_mask,
        env_map,
        surface,
        slides,
        material,
        picture,
        path,
        rest: raw,
        rest_normals: raw_n,
        binding,
        spread: Vec::new(),
        node,
    }
}

/// Bones and weights of a skinned shape, by node index.
fn skin_binding(nif: &Nif, node_of: &[usize], b: &smr_nif::Block, shape: usize, n: usize) -> Option<Binding> {
    let inst = nif.blocks.get(b.link("Skin Instance")?)?;
    let data = nif.blocks.get(inst.link("Data")?)?;
    let mut bones = Vec::new();
    let mut weights = vec![Vec::new(); n];
    for (bone, bd) in inst.list("Bones").iter().zip(data.list("Bone List")) {
        let Value::Link(l) = bone else { return None };
        let node = *node_of.get(usize::try_from(*l).ok()?)?;
        if node == usize::MAX {
            return None;
        }
        let k = bones.len() as u16;
        bones.push((node, skin_of(bd)));
        for &[v, wt] in bd.rows("Vertex Weights") {
            let v = v as usize;
            if v < n && wt > 0.0 {
                weights[v].push((k, wt));
            }
        }
    }
    let root = inst.link("Skeleton Root").and_then(|r| node_of.get(r).copied()).filter(|&r| r != usize::MAX);
    Some(Binding::Skin(bones, weights, root.map(|root| Own { shape, root, skin: skin_of(data) })))
}

impl Model {
    /// Local transforms of all nodes as stored in the file.
    pub(crate) fn rest_locals(&self) -> Vec<Xf> {
        self.nodes.iter().map(|n| n.local).collect()
    }

    /// Stored local translation of a node.
    pub fn rest_trans(&self, i: usize) -> [f32; 3] {
        self.nodes[i].local.trans
    }

    pub fn node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }

    /// Where a node is in the model, for the given node local transforms.
    pub(crate) fn place(&self, locals: &[Xf], node: usize) -> Xf {
        let (mut x, mut up) = (locals[node], self.nodes[node].parent);
        while let Some(p) = up {
            x = locals[p].then(&x);
            up = self.nodes[p].parent;
        }
        x
    }

    /// Does part `p` hang on one of these?
    pub(crate) fn hangs(&self, p: &SubMesh, on: &[crate::anim::Of]) -> bool {
        let mut above = std::iter::successors(Some(p.node), |&n| self.nodes[n].parent);
        above.any(|n| on.iter().any(|o| o.is(&self.nodes[n])))
    }

    /// Positions and normals of every part for the given node local transforms.
    pub(crate) fn pose(&self, locals: &[Xf]) -> Vec<Shape> {
        let world = self.worlds(locals);
        (0..self.parts.len()).map(|p| self.shape(p, &world)).collect()
    }

    /// The box around it as the game measures a building: the vertices as stored,
    /// moved by the node of their shape and not by its bones, without what is under a node in
    /// `hidden`.
    pub(crate) fn plain_box(&self, hidden: &[crate::anim::Of]) -> ([f32; 3], [f32; 3]) {
        self.plain_points(hidden).into_iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), v| {
            (std::array::from_fn(|k| lo[k].min(v[k])), std::array::from_fn(|k| hi[k].max(v[k])))
        })
    }

    /// The vertices that box is around.
    pub(crate) fn plain_points(&self, hidden: &[crate::anim::Of]) -> Vec<[f32; 3]> {
        let world = self.worlds(&self.rest_locals());
        let parts = self.parts.iter().filter(|p| !self.hangs(p, hidden));
        parts.flat_map(|p| p.rest.iter().map(|&v| world[p.node].apply(v))).collect()
    }

    /// Put the nodes that keep to the ground of `map` on it, with the model standing at `root`; where all of them are on the map then.
    fn settle(&self, locals: &mut [Xf], root: macroquad::prelude::Mat4, map: &crate::world::World) -> Vec<macroquad::prelude::Mat4> {
        use macroquad::prelude::{Mat3, Vec3};
        let mut world = Vec::with_capacity(self.nodes.len());
        for (i, n) in self.nodes.iter().enumerate() {
            let up = n.parent.map_or(root, |p| world[p]);
            if let Some(tilt) = n.ground {
                let at = up.transform_point3(locals[i].trans.into());
                let z = map.surface_at([at.x, at.y]).0;
                locals[i].trans = up.inverse().transform_point3(Vec3::new(at.x, at.y, z)).into();
                if tilt {
                    let turn = Mat3::from_mat4(up) * (1.0 / up.x_axis.length());
                    let y = turn * Vec3::from(locals[i].rot.map(|r| r[1]));
                    let up = Vec3::from(map.facing_at([at.x, at.y]));
                    let x = y.cross(up);
                    let lies = Mat3::from_cols(x.normalize(), up.cross(x).normalize(), up.normalize());
                    locals[i].rot = (turn.transpose() * lies).transpose().to_cols_array_2d();
                }
            }
            world.push(up * locals[i].matrix());
        }
        world
    }

    /// Where its nodes are on the map, at rest.
    #[cfg(test)]
    pub(crate) fn settled(&self, root: macroquad::prelude::Mat4, map: &crate::world::World) -> Vec<macroquad::prelude::Mat4> {
        self.settle(&mut self.rest_locals(), root, map)
    }

    /// How it stands with these sequences laid over each other, each at its own time (seconds);
    /// `on`: where on which map it stands.
    pub(crate) fn posed(
        &self,
        playing: &[(&crate::anim::Sequence, f32)],
        on: Option<(macroquad::prelude::Mat4, &crate::world::World)>,
    ) -> crate::meshes::Pose {
        let mut locals = self.rest_locals();
        for (s, t) in playing {
            s.sample(self, *t, &mut locals);
        }
        if let Some((root, map)) = on.filter(|_| self.nodes.iter().any(|n| n.ground.is_some())) {
            self.settle(&mut locals, root, map);
        }
        self.held(&locals, playing)
    }

    /// `share` of the way from one sequence to another, each at a time of its own: a
    /// node that only one of them moves is where that one has it.
    pub(crate) fn passing(
        &self,
        from: (&crate::anim::Sequence, f32),
        to: (&crate::anim::Sequence, f32),
        share: f32,
    ) -> crate::meshes::Pose {
        let laid = |order: [(&crate::anim::Sequence, f32); 2]| {
            let mut locals = self.rest_locals();
            order.iter().for_each(|(s, t)| s.sample(self, *t, &mut locals));
            locals
        };
        let locals: Vec<Xf> = laid([to, from]).iter().zip(&laid([from, to])).map(|(a, b)| a.toward(b, share)).collect();
        self.held(&locals, &[from, to])
    }

    fn held(&self, locals: &[Xf], playing: &[(&crate::anim::Sequence, f32)]) -> crate::meshes::Pose {
        let world = self.worlds(locals);
        let part = |p: &SubMesh| {
            let bones = p
                .bones(&world)
                .iter()
                .flat_map(|m| [0, 1, 2].map(|i| [m.rot[i][0] * m.scale, m.rot[i][1] * m.scale, m.rot[i][2] * m.scale, m.trans[i]]))
                .collect();
            let mut slide = p.slides.rest;
            playing.iter().for_each(|(s, t)| s.slide(self, p, *t, &mut slide));
            crate::meshes::Held {
                bones,
                solid: playing.iter().filter_map(|(s, t)| s.solid(self, p, *t)).fold(1.0, f32::min),
                slide: slide.rows(),
                glow: playing.iter().find_map(|(s, t)| s.glow(self, p, *t)),
            }
        };
        crate::meshes::Pose(self.parts.iter().map(part).collect())
    }

    /// Straight up at rest, as the first bone of part `p` has it.
    pub(crate) fn up_of(&self, p: usize) -> [f32; 3] {
        let world = self.worlds(&self.rest_locals());
        self.parts[p].bones(&world).first().unwrap_or(&Xf::ID).rot[2]
    }

    /// Where every node is, for the given local transforms.
    pub(crate) fn worlds(&self, locals: &[Xf]) -> Vec<Xf> {
        let mut world: Vec<Xf> = Vec::with_capacity(self.nodes.len());
        for (i, n) in self.nodes.iter().enumerate() {
            let parent = n.parent.map_or(Xf::ID, |p| world[p]);
            world.push(parent.then(&locals[i]));
        }
        world
    }

    /// Positions and normals of part `p` with the nodes standing so.
    pub(crate) fn shape(&self, p: usize, world: &[Xf]) -> Shape {
        let p = &self.parts[p];
        let mats = p.bones(world);
        match &p.binding {
            Binding::Rigid(_) => {
                let m = mats[0];
                (p.rest.iter().map(|&v| m.apply(v)).collect(), p.rest_normals.iter().map(|&v| m.apply_dir(v)).collect())
            }
            Binding::Skin(_, weights, _) => {
                let blend = |k: usize, v: [f32; 3], dir: bool| {
                    let mut acc = [0.0f32; 3];
                    for &(b, w) in &weights[k] {
                        let m = &mats[b as usize];
                        let q = if dir { m.apply_dir(v) } else { m.apply(v) };
                        for c in 0..3 {
                            acc[c] += w * q[c];
                        }
                    }
                    acc
                };
                (
                    p.rest.iter().enumerate().map(|(k, &v)| blend(k, v, false)).collect(),
                    p.rest_normals.iter().enumerate().map(|(k, &v)| blend(k, v, true)).collect(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the original game"]
    fn foam_is_added_to_the_water() {
        let a = Assets::open(&crate::world::install_dir()).unwrap();
        let m = Model::load(&a, "reef_anim_CURVE1.nif").unwrap();
        let part = |node: &str| m.parts.iter().find(|p| p.path.iter().any(|n| n == node)).unwrap().surface;
        let foam = part("froth");
        assert_eq!((foam.adds, foam.sheer), (Some(Adds::ByAlpha), true));
        // its vertices' colours stand for the material's, but not for its glow
        let l = foam.plain.unwrap();
        assert!(l.glow[0] > 0.4 && l.own == [AROUND; 3] && l.sun == [1.0; 3], "{l:?}");
        assert_eq!(part("rocks01").adds, None);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_tub_of_the_textile_mill_stands_under_its_bubbles() {
        let a = Assets::open(&crate::world::install_dir()).unwrap();
        let m = Model::load(&a, "textilemill.nif").unwrap();
        let [x, y, z] = m.rest_trans(m.node("Dummy_fx_dye_bubbles02").unwrap());
        let mill = m.parts.iter().find(|p| p.path.last().is_some_and(|n| n == "T1")).unwrap();
        let far = |v: &[f32; 3]| (v[0] - x).hypot(v[1] - y);
        let rim: Vec<f32> = mill.positions.iter().filter(|v| far(v) < 26.0 && (v[2] - z).abs() < 4.0).map(far).collect();
        assert!(rim.len() > 12 && rim.iter().all(|r| (17.0..20.0).contains(r)), "{rim:?}");
    }
    use crate::assets::kfm_model;
    use crate::world::install_dir;

    #[test]
    #[ignore = "needs the original game"]
    fn grasshopper_and_depot_models_load() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let a = Assets::open(&install).unwrap();
        let nif = kfm_model(&a.read("0_4_0_Grasshopper.kfm").unwrap()).unwrap();
        for name in [nif.as_str(), "DepotUS.nif", "track.nif"] {
            let m = Model::load(&a, name).unwrap();
            let tex: std::collections::BTreeSet<_> = m.parts.iter().filter_map(|p| p.texture.clone()).collect();
            eprintln!("{name}: {} parts, {} tris, bounds {:?}..{:?}, textures {:?}", m.parts.len(), m.triangle_count(), m.min, m.max, tex);
            assert!(m.triangle_count() > 20);
            for t in &tex {
                assert!(a.contains(t), "missing texture {t}");
            }
        }
    }
}
