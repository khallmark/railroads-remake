//! GPU side of game models: textured, lit as the original's shaders do (`light`), drawn with a
//! model matrix.

use crate::actors::Body;
use crate::anim::Sequence;
use crate::assets::Assets;
use crate::dds;
use crate::direct::{self, Buffer, Line, Mesh, Takes, picture};
use crate::meshes::{Drawn, GLSL_PACKED, GpuModel, Laid, Light, Maps, Packed, Pose, Program, Shade, Vtx, colour, pair};
use crate::model::{Model, SubMesh};
use anyhow::Result;
use macroquad::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;

/// The cube map that engines, cars and stock on wheels reflect.
const ENGINE_ENV: &str = "RRT_Engine_Env_map.dds";

/// What a train wears that takes other pictures: the number of its skin and that of its logo.
pub type Dress = (u8, u8);

/// The pictures of a part by name: its own, its normals and its masks of shine and reflection.
type Names = [Option<String>; 4];

/// Does it carry the logo of its train?
fn has_logo(p: &SubMesh) -> bool {
    p.texture.as_ref().is_some_and(|t| t.to_lowercase().starts_with("train_decal_"))
}

/// The pictures of a part of a train dressed so: a skin changes all it has of its
/// own, a logo comes with its shine.
fn dressed(assets: &Assets, p: &SubMesh, dress: Option<Dress>) -> Names {
    let own = [&p.texture, &p.normal_map, &p.spec_map, &p.env_mask].map(Clone::clone);
    let Some((skin, logo)) = dress else { return own };
    // (an engine of a mod may come with a logo of its own, which is the first there)
    if has_logo(p) && (logo > 1 || own[0].as_ref().is_some_and(|t| t.eq_ignore_ascii_case("train_decal_1.dds"))) {
        let [_, normals, _, mask] = own;
        let (logo, shine) = (logo.max(1), |of: &str| format!("train_decal_{of}_spec.dds"));
        let shine = Some(shine(&logo.to_string())).filter(|s| assets.contains(s)).unwrap_or_else(|| shine("default"));
        return [Some(format!("train_decal_{logo}.dds")), normals, Some(shine), mask];
    }
    own.map(|name| {
        let name = name?;
        let other = name.to_lowercase().strip_suffix(".dds").map(|stem| format!("{stem}_v{skin}.dds"));
        Some(other.filter(|o| skin > 0 && assets.contains(o)).unwrap_or(name))
    })
}

/// A model with its animations, posed every frame.
pub struct Animated {
    pub body: Rc<Body>,
    pub gpu: Rc<GpuModel>,
}

impl Animated {
    /// The pose of these sequences laid over each other, each at its own time (seconds).
    pub fn pose(&self, at: impl Iterator<Item = (usize, f32)>) -> Pose {
        self.body.model.posed(&self.playing(at), None)
    }

    /// Where a node is in that pose, in the model.
    pub fn node_at(&self, at: impl Iterator<Item = (usize, f32)>, node: usize) -> Vec3 {
        let model = &self.body.model;
        let mut locals = model.rest_locals();
        self.playing(at).iter().for_each(|(s, t)| s.sample(model, *t, &mut locals));
        model.place(&locals, node).trans.into()
    }

    fn playing(&self, at: impl Iterator<Item = (usize, f32)>) -> Vec<(&Sequence, f32)> {
        at.filter_map(|(k, t)| Some((self.body.acts.get(k)?.as_ref()?, t))).collect()
    }
}

pub struct ModelCache {
    /// The shader as it is, and one whose colours add to what is there.
    programs: [Program; 2],
    world: Shade,
    /// Lit as the Customize Train view.
    studio: Shade,
    /// Track: with the shadows cast on it, and without any.
    rails: Shade,
    built: Shade,
    /// For parts without a texture.
    white: Texture2D,
    textures: HashMap<String, Texture2D>,
    maps: HashMap<([String; 3], bool), Maps>,
    /// Reflections and light as octahedral textures.
    env: Texture2D,
    engine_env: Texture2D,
    cube: Texture2D,
    models: HashMap<String, Option<Rc<GpuModel>>>,
    /// Those that are posed.
    posed: HashMap<String, Rc<GpuModel>>,
    /// Models as read from the game, kept for the next time they are made into something: trees,
    /// buildings, and track (while it is planned, at every move of the mouse).
    parsed: HashMap<String, std::rc::Rc<Model>>,
    /// Models with their animations, by .kfm: the same ones whatever the look of the train.
    bodies: HashMap<String, Option<Rc<Body>>>,
    /// The instanced shader's pipeline, compiled once.
    instancing: Option<[Line; 3]>,
    room: Option<Room>,
}

/// A picture of the game, and its smaller versions if its file has them.
pub(crate) fn decode_texture(assets: &Assets, name: &str) -> Option<Vec<dds::Rgba>> {
    let bytes = assets.read(name).ok()?;
    if name.to_lowercase().ends_with(".dds") { dds::levels(&bytes).ok() } else { Some(vec![crate::tga::decode(&bytes)?]) }
}

fn texture_of(assets: &Assets, name: &str) -> Option<Texture2D> {
    if name.to_lowercase().ends_with(".dds") {
        crate::scene3d::upload_dds(&assets.read(name).ok()?, true).ok()
    } else {
        Some(crate::scene3d::upload_levels(&decode_texture(assets, name)?, true))
    }
}

/// What is drawn in the roundhouse.
#[derive(Clone, Copy)]
pub enum InRoom {
    Walls,
    Engine,
    /// The light seen in the air and on the floor.
    Rays,
    /// The sky in the windows and the glowing lamps.
    Bright,
}

/// The light, reflections and shadows of the roundhouse.
struct Room {
    /// Lit by the room's own cube maps: the walls and the floor, on which the engines' shadows
    /// fall, and the engines, on which none does.
    solid: Shade,
    engines: Shade,
    bright: Shade,
    /// Light itself: added to what lies behind, unlit.
    rays: Shade,
    shadows: std::rc::Rc<crate::passes::HallShadows>,
}

impl ModelCache {
    /// `cube_light`: the scenario's light cube map.
    pub fn new(install: &std::path::Path, cube_light: &str) -> Result<Self> {
        let octa = |name: &str| -> Result<Texture2D> {
            let px = crate::light::octahedral(&crate::files::file(install, &format!("Assets/SharedMaps/{name}")))?;
            Ok(crate::scene3d::upload(crate::light::SIDE, crate::light::SIDE, &px, false, true))
        };
        let (env, engine_env, cube) = (octa("RRT_Env_map_128.dds")?, octa(ENGINE_ENV)?, octa(cube_light)?);
        let program = Program::new(false)?;
        let white = Texture2D::from_rgba8(1, 1, &[255; 4]);
        let shade = |light, shadowed| Shade::new(program.clone(), light, shadowed, cube.clone(), white.clone(), None);
        Ok(Self {
            programs: [program.clone(), Program::new(true)?],
            world: shade(Light::Scene, 0.0),
            studio: shade(Light::Studio, 0.0),
            rails: shade(Light::Track, 1.0),
            built: shade(Light::Track, 0.0),
            white,
            textures: HashMap::new(),
            maps: HashMap::new(),
            env,
            engine_env,
            cube,
            models: HashMap::new(),
            posed: HashMap::new(),
            bodies: HashMap::new(),
            parsed: HashMap::new(),
            instancing: None,
            room: None,
        })
    }

    fn texture(&mut self, assets: &Assets, name: &str) -> Option<Texture2D> {
        if let Some(t) = self.textures.get(name) {
            return Some(t.clone());
        }
        let t = texture_of(assets, name)?;
        self.textures.insert(name.to_string(), t.clone());
        Some(t)
    }

    /// Where the camera is, for shine and reflections; call before drawing a frame. None: only
    /// shadows are drawn from now on.
    pub fn set_eye(&mut self, eye: Option<Vec3>) {
        [&self.world, &self.rails, &self.built].into_iter().for_each(|s| s.eye(eye));
    }

    /// Cast shadows to show from now on.
    pub fn no_shadows(&mut self) {
        self.rails.shadows(crate::passes::NOWHERE, None);
    }

    pub fn set_shadows(&mut self, s: &crate::passes::Shadows) {
        self.rails.shadows(s.matrix(), Some(s.texture().clone()));
    }

    /// The picture and the shader maps of a part, of a train if it is dressed.
    fn pictures(&mut self, assets: &Assets, p: &SubMesh, dress: Option<Dress>) -> (Texture2D, Maps) {
        let [own, maps @ ..] = dressed(assets, p, dress);
        let own = own.and_then(|t| self.texture(assets, &t)).unwrap_or_else(|| self.white.clone());
        (own, self.maps(assets, maps, p))
    }

    /// Shader maps of these names for a part; what it lacks is flat and dull.
    fn maps(&mut self, assets: &Assets, names: [Option<String>; 3], p: &SubMesh) -> Maps {
        let names = names.map(Option::unwrap_or_default);
        let rolling = p.env_map.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(ENGINE_ENV));
        let key = (names, rolling);
        if let Some(m) = self.maps.get(&key) {
            return m.clone();
        }
        let plain = [[128, 128, 255, 255], [0, 0, 0, 255], [0, 0, 0, 255]];
        let own = |k: usize| {
            (!key.0[k].is_empty())
                .then(|| self.textures.get(&key.0[k]).cloned().or_else(|| texture_of(assets, &key.0[k])))
                .flatten()
                .unwrap_or_else(|| Texture2D::from_rgba8(1, 1, &plain[k]))
        };
        let env = if rolling { &self.engine_env } else { &self.env };
        let maps = Maps::new([own(0), own(1), own(2), env.clone()]);
        self.maps.insert(key, maps.clone());
        maps
    }

    /// Load (once) and return a model by NIF name; failures are remembered as None.
    pub fn get(&mut self, assets: &Assets, nif: &str) -> Option<Rc<GpuModel>> {
        if !self.models.contains_key(nif) {
            // `name|1`: a station without what its further tracks add (the original's hidden layers)
            let (file, plain) = nif.split_once('|').map_or((nif, false), |(f, _)| (f, true));
            let built = match Model::load_state(assets, file) {
                Ok(mut m) => {
                    if plain {
                        m.parts.retain(|p| !comes_later(&p.path));
                    }
                    (!m.parts.is_empty()).then(|| self.upload(assets, &m))
                }
                Err(e) => {
                    eprintln!("model {nif}: {e:#}");
                    None
                }
            };
            self.models.insert(nif.to_string(), built);
        }
        self.models[nif].clone()
    }

    /// Paint schemes of a train model, the plain one included: the original counts
    /// `_v1`, `_v2`, … until no texture of that number exists.
    pub fn skins(assets: &Assets, m: &Model) -> u8 {
        let stems: Vec<String> = m
            .parts
            .iter()
            .filter_map(|p| p.texture.as_ref().and_then(|t| t.to_lowercase().strip_suffix("_diff.dds").map(String::from)))
            .collect();
        (1..=u8::MAX)
            .take_while(|n| {
                stems.iter().any(|s| ["diff", "nrml", "spec", "emsk"].iter().any(|k| assets.contains(&format!("{s}_{k}_v{n}.dds"))))
            })
            .count() as u8
            + 1
    }

    /// Drop a body that is no more and the pictures of its model, as far as no other shows them.
    pub fn forget(&mut self, body: &Rc<Body>) {
        self.bodies.retain(|_, b| !b.as_ref().is_some_and(|b| Rc::ptr_eq(b, body)));
        // (its own pictures and those of its skins)
        let stem = |t: &str| t.to_lowercase().trim_end_matches(".dds").to_string();
        let own: Vec<String> = body.model.parts.iter().filter_map(|p| p.texture.as_deref().map(stem)).collect();
        self.textures.retain(|k, _| {
            !own.iter().any(|t| stem(k).strip_prefix(t.as_str()).is_some_and(|more| more.is_empty() || more.starts_with("_v")))
        });
        self.maps.retain(|_, m| Rc::strong_count(m) > 1);
    }

    /// An engine in its skin and logo (Customize Train), with its animations, for per-frame posing.
    pub fn engine(&mut self, assets: &Assets, kfm: &str, dress: Dress) -> Option<Animated> {
        // (a mod may pull what it also drives, and that plays other events)
        let body = self.body(&format!("{kfm}|engine"), || {
            let mut body = Body::load(assets, kfm, &crate::gait::EVENTS)?;
            // half of the engines have no idle wheels by that number: theirs stay as they stopped
            if body.acts[0].is_none() {
                body.acts[0] = body.acts[3].clone();
            }
            Some(body)
        })?;
        let gpu = Rc::new(self.upload_posed(assets, &body.model, Some(dress)));
        Some(Animated { body, gpu })
    }

    /// The body of a tender, a wagon or an engine, `read` at the first look.
    pub fn body(&mut self, kfm: &str, read: impl FnOnce() -> Option<Body>) -> Option<Rc<Body>> {
        self.bodies.entry(kfm.to_string()).or_insert_with(|| read().map(Rc::new)).clone()
    }

    /// Steel cars share the game's KFM but have their own bodies and pictures at each length.
    pub fn wagon(&mut self, assets: &Assets, kfm: &str, size: Option<crate::steel::Size>, by: [f32; 2]) -> Option<Rc<Body>> {
        let read = || Body::load(assets, kfm, &crate::wagons::EVENTS);
        let Some(size) = size else { return self.body(kfm, read) };
        self.bodies
            .entry(size.key(kfm))
            .or_insert_with(|| {
                let mut body = read()?;
                crate::steel::replace(&mut body, size, by, |name, pixels| {
                    use crate::wagon_model::{HEIGHT, WIDTH};
                    self.textures.insert(name, crate::scene3d::upload(WIDTH, HEIGHT, &pixels, true, true));
                });
                Some(Rc::new(body))
            })
            .clone()
    }

    /// `nif`, read as `model`, to be posed. A tender or wagon has its train's logo; the skin is the
    /// engine's alone (flags & 6).
    pub fn posed(&mut self, assets: &Assets, nif: &str, model: &Model, logo: Option<u8>) -> Rc<GpuModel> {
        let logo = logo.filter(|_| model.parts.iter().any(has_logo));
        let key = logo.map_or(nif.to_string(), |l| format!("{nif}|{l}"));
        if !self.posed.contains_key(&key) {
            let m = Rc::new(self.upload_posed(assets, model, logo.map(|l| (0, l))));
            self.posed.insert(key.clone(), m);
        }
        self.posed[&key].clone()
    }

    fn upload(&mut self, assets: &Assets, m: &Model) -> Rc<GpuModel> {
        let mut g = GpuModel::new(m.min.into(), m.max.into());
        for (k, p) in m.parts.iter().enumerate() {
            let (texture, maps) = self.pictures(assets, p, None);
            g.add_part(p, k, texture, maps);
        }
        Rc::new(g)
    }

    fn upload_posed(&mut self, assets: &Assets, m: &Model, dress: Option<Dress>) -> GpuModel {
        let mut g = GpuModel::new(m.min.into(), m.max.into());
        for (k, p) in m.parts.iter().enumerate() {
            let (texture, maps) = self.pictures(assets, p, dress);
            g.add_posed(m, k, texture, maps);
        }
        g
    }

    fn parsed(&mut self, assets: &Assets, nif: &str) -> Option<Rc<Model>> {
        if let Some(m) = self.parsed.get(nif) {
            return Some(m.clone());
        }
        let m = Rc::new(Model::load(assets, nif).map_err(|e| eprintln!("{nif}: {e:#}")).ok()?);
        self.parsed.insert(nif.to_string(), m.clone());
        Some(m)
    }

    /// Copies of a template laid along a path of `length`, as the game builds track: a copy every X-extent while `progress <= length`; a vertex at template x
    /// maps to `t = clamp((progress + x - min_x) / length, 0, 1)` and is placed by
    /// `place(t, y, z) -> (position, yaw)`, lateral (y, z) rotated by yaw.
    /// `copy`: whether the copy starting so far along is laid. They are added to `out`.
    #[allow(clippy::too_many_arguments)]
    pub fn bend(
        &mut self,
        assets: &Assets,
        nif: &str,
        length: f32,
        copy: &dyn Fn(f32) -> bool,
        place: &dyn Fn(f32, f32, f32) -> (Vec3, f32),
        out: &mut Laid,
    ) {
        let Some(m) = self.parsed(assets, nif) else { return };
        let extent = m.max[0] - m.min[0];
        if extent <= 0.0 || length <= 0.0 {
            return;
        }
        for p in &m.parts {
            let (mut vertices, mut indices) = (Vec::new(), Vec::<u32>::new());
            let mut progress = 0.0;
            while progress <= length {
                if !copy(progress) {
                    progress += extent;
                    continue;
                }
                let base = vertices.len() as u32;
                for (i, v) in p.positions.iter().enumerate() {
                    let t = ((progress + v[0] - m.min[0]) / length).clamp(0.0, 1.0);
                    let (pos, yaw) = place(t, v[1], v[2]);
                    let n = p.normals[i];
                    let (s, c) = yaw.sin_cos();
                    // template +X runs along the path, +Y to its left
                    let normal = [n[0] * c - n[1] * s, n[0] * s + n[1] * c, n[2]];
                    vertices.push(Vtx { pos: pos.to_array(), uv: p.uvs[i], normal, color: [255; 4] });
                }
                indices.extend(p.triangles.iter().flatten().map(|&i| base + i));
                progress += extent;
            }
            let (texture, maps) = self.pictures(assets, p, None);
            out.add(vertices, indices, texture, maps, p.surface);
        }
    }

    /// `model` standing at `at` with its corners laid on the ground of `world`, or on the water
    /// over it, and its normals leaning as that does.
    pub fn draped(&mut self, assets: &Assets, model: &Model, at: Mat4, world: &crate::world::World) -> Option<GpuModel> {
        /// What lies on the ground lies so far above it.
        const OVER: f32 = 12.0;
        let mut out = Laid::default();
        let high = at.z_axis.length();
        for p in &model.parts {
            let corner = |i: usize| {
                let v = Vec3::from(p.positions[i]);
                let q = at.transform_point3(v);
                let lean = Quat::from_rotation_arc(Vec3::Z, Vec3::from(world.facing_at([q.x, q.y])).normalize_or(Vec3::Z));
                let normal = lean * at.transform_vector3(p.normals[i].into()).normalize_or_zero();
                let z = world.surface_at([q.x, q.y]).0 + OVER + v.z * high;
                Vtx { pos: [q.x, q.y, z], uv: p.uvs[i], normal: normal.into(), color: p.colors[i].map(|c| (c * 255.0) as u8) }
            };
            let vertices = (0..p.positions.len()).map(corner).collect();
            let indices = p.triangles.iter().flatten().copied().collect();
            let (texture, maps) = self.pictures(assets, p, None);
            out.add(vertices, indices, texture, maps, p.surface);
        }
        out.model()
    }

    /// Draw all of these, as the camera set now sees them, `solid` of 1 strong.
    pub fn draw<'a>(&self, all: impl IntoIterator<Item = Drawn<'a>>) {
        self.world.draw(all, false);
    }

    /// Draw what of these is seen through.
    pub fn draw_faint<'a>(&self, all: impl IntoIterator<Item = Drawn<'a>>) {
        self.world.draw(all, true);
    }

    /// Draw flashes and rings on the water, over all that is there.
    pub fn draw_over<'a>(&self, all: impl IntoIterator<Item = Drawn<'a>>) {
        self.world.draw_over(all);
    }

    /// Draw rails in the open.
    pub fn draw_rails<'a>(&self, all: impl IntoIterator<Item = Drawn<'a>>) {
        self.rails.draw(all, false);
    }

    /// Draw bridges, tunnels and the rails in them.
    pub fn draw_built<'a>(&self, all: impl IntoIterator<Item = Drawn<'a>>) {
        self.built.draw(all, false);
    }

    /// Draw lit by the Customize Train view's lights.
    pub fn draw_studio(&self, one: Drawn) {
        self.studio.draw([one], false);
    }

    /// Get ready to draw inside the roundhouse, seen from `eye`. Returns the shadows in it and
    /// the view they are to be drawn from: that of a lamp `high` over the middle that shines
    /// `spread` aside for 1 of depth.
    pub fn room(&mut self, assets: &Assets, eye: Vec3, high: f32, spread: f32) -> Option<(std::rc::Rc<crate::passes::HallShadows>, Mat4)> {
        if self.room.is_none() {
            let cube = |name: &str| {
                let px = assets.read(name).and_then(|b| crate::light::unfold(&b)).map_err(|e| eprintln!("{name}: {e:#}")).ok()?;
                Some(crate::scene3d::upload(crate::light::SIDE, crate::light::SIDE, &px, false, true))
            };
            let (light, env) =
                (cube("cubeLight_roundhouse_turntable_cubelight_new.dds")?, cube("cubeLight_roundhouse_turntable_reflection_new.dds")?);
            let shadows = crate::passes::HallShadows::new(&crate::world::install_dir())
                .map_err(|e| eprintln!("shadows in the roundhouse: {e:#}"))
                .ok()?;
            let shade = |adds: usize, by, shadowed| {
                Shade::new(self.programs[adds].clone(), by, shadowed, light.clone(), shadows.texture().clone(), Some(env.clone()))
            };
            let (solid, engines, bright, rays) =
                (shade(0, Light::Scene, 2.0), shade(0, Light::Scene, 0.0), shade(0, Light::Bare, 0.0), shade(1, Light::Dim, 0.0));
            self.room = Some(Room { solid, engines, bright, rays, shadows: shadows.into() });
        }
        let lamp = Mat4::perspective_rh_gl(2.0 * spread.atan(), 1.0, 10.0, 1000.0) * Mat4::look_at_rh(Vec3::Z * high, Vec3::ZERO, Vec3::Y);
        let room = self.room.as_ref()?;
        room.solid.shadows(lamp, None);
        room.solid.eye(Some(eye));
        room.engines.eye(Some(eye));
        Some((room.shadows.clone(), lamp))
    }

    /// Draw a part of the roundhouse, or an engine in it.
    pub fn draw_in_room(&self, one: Drawn, what: InRoom) {
        if let Some(room) = &self.room {
            let shade = match what {
                InRoom::Walls => &room.solid,
                InRoom::Engine => &room.engines,
                InRoom::Rays => &room.rays,
                InRoom::Bright => &room.bright,
            };
            shade.draw([one], false);
        }
    }
}

use macroquad::miniquad as mq;

const INST_VS: &str = r#"
attribute vec4 place;
attribute vec4 look;
// see `Copy`
attribute vec4 i_at;
attribute vec4 i_turned;
uniform mat4 mvp;
uniform float mode;
uniform float chosen;
varying vec2 uv;
varying vec4 col;
varying vec3 hilight;
varying vec3 nrm;
varying vec3 at;
vec3 turned(vec4 q, vec3 v) { return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v); }
void main() {
    vec4 q = normalize(vec4(floor(i_turned.xy / 4096.0), mod(i_turned.xy, 4096.0)).xzyw / 2047.0 - 1.0);
    vec3 size = i_at.w * vec3(1.0, 1.0, i_turned.w);
    vec3 w = i_at.xyz + turned(q, size * place.xyz);
    gl_Position = mvp * vec4(w, 1.0);
    uv = look.xy;
    // the inverse of its scale goes for the normals
    nrm = normalize(turned(q, facing(place.w) / size));
    at = w;
    col = vec4(colour(look.z), look.w);
    hilight = vec3(0.0);
    if (mode < 0.5) {
        // clutter COLOR1: vertex colour masks the tint, vc*tint + (1 - vc); its alpha is how it shines
        col.rgb = col.rgb * colour(i_turned.z) + (1.0 - col.rgb);
    } else if (abs(i_turned.z - chosen) < 0.5) {
        // the city that is selected
        hilight = vec3(0.3, 0.2, 0.2);
    }
}
"#;

const INST_FS: &str = r#"
varying vec2 uv;
varying vec4 col;
varying vec3 hilight;
uniform sampler2D tex0;
uniform sampler2D tex1;
uniform sampler2D tex2;
uniform sampler2D tex3;
varying vec3 nrm;
varying vec3 at;
uniform vec4 weights;
uniform vec3 sun;
uniform float mode;
uniform float solid;
void main() {
    vec4 t = weights.x * texture2D(tex0, uv);
    if (weights.y != 0.0) t += weights.y * texture2D(tex1, uv);
    if (weights.z != 0.0) t += weights.z * texture2D(tex2, uv);
    if (weights.w != 0.0) t += weights.w * texture2D(tex3, uv);
    // clutter is drawn from an alpha of 250 up; buildings are solid all over
    if (mode < 0.5 && t.a < 249.5 / 255.0) discard;
    if (solid < 0.0) {
        // it is there to throw a shadow
        frag = vec4(vec3(0.0), 1.0);
        return;
    }
    vec3 c = t.rgb * col.rgb;
    if (mode < 0.5) {
        // clutter.fx ClutterPS20
        vec3 h = normalize(normalize(cam - at) + sun);
        c *= 1.3 * max(dot(nrm, sun), 0.0) + 0.5 + col.a * 1.35 * pow(max(dot(normalize(nrm), h), 0.0), 4.0);
    } else {
        c = sqrt(shade(c, vec3(1.0), normalize(nrm), at, uv, vec3(2.0, 3.0, 10.0), vec3(1.0)) + hilight);
    }
    frag = vec4(c, solid);
}
"#;

/// One of the copies of a model as the card gets it, in as few inputs as its vertices.
#[derive(Clone, Copy)]
#[repr(C)]
struct Copied {
    /// Where it stands, and how large.
    at: [f32; 4],
    /// How it is turned (a quaternion, two of its numbers in one), the tint of a tree or the number
    /// of a building's city, and how much higher than wide it is.
    turned: [f32; 4],
}

impl Copied {
    fn new(i: &crate::clutter::Instance, clutter: bool) -> Self {
        let side = |k: usize| Vec3::from(i.rows.map(|r| r[k]));
        let [x, y, z] = [side(0), side(1), side(2)];
        let (wide, high) = (x.length(), z.length());
        let q = Quat::from_mat3(&Mat3::from_cols(x / wide, y / y.length(), z / high));
        let (at, tint) = (side(3), i.tint);
        Self {
            at: [at.x, at.y, at.z, wide],
            turned: [pair([q.x, q.y]), pair([q.z, q.w]), if clutter { colour([tint[0], tint[1], tint[2]]) } else { tint[3] }, high / wide],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InstUniforms {
    mvp: Mat4,
    sun: [f32; 3],
    weights: [f32; 4],
    mode: f32,
    cam: [f32; 3],
    solid: f32,
    chosen: f32,
}

// The Metal shader reads these rows as a packed array of floats.
#[cfg(target_vendor = "apple")]
const _: () = {
    assert!(std::mem::offset_of!(InstUniforms, weights) == 19 * size_of::<f32>());
    assert!(std::mem::offset_of!(InstUniforms, chosen) == 28 * size_of::<f32>());
};

struct InstDraw {
    mesh: Mesh,
    /// Of fewer corners, to be seen from far out.
    far: Option<Mesh>,
    pictures: [crate::direct::Picture; 9],
    group: usize,
    weights: [f32; 4],
}

/// The instances of one model; the GPU buffer holds those in view.
struct InstSet {
    /// Neighbours stand together.
    all: Vec<Copied>,
    buffer: Rc<Buffer>,
    /// The ball around each, and around every [`BLOCK`] of them.
    balls: Vec<Vec4>,
    blocks: Vec<Vec4>,
}

/// So many instances are looked at together.
const BLOCK: usize = 32;

impl InstSet {
    /// Of a model that fills this box.
    fn new([min, max]: [Vec3; 2], instances: &[crate::clutter::Instance], clutter: bool) -> Self {
        let (centre, radius) = ((min + max) * 0.5, (max - min).length() * 0.5);
        let ball = |i: &crate::clutter::Instance| {
            let at = Vec3::from(i.rows.map(|r| Vec4::from(r).dot(centre.extend(1.0))));
            let scale = i.rows.iter().map(|r| Vec4::from(*r).truncate().length_squared()).fold(0.0, f32::max).sqrt();
            at.extend(radius * scale)
        };
        let mut all: Vec<(Vec4, Copied)> = instances.iter().map(|i| (ball(i), Copied::new(i, clutter))).collect();
        // by squares of the map
        all.sort_by_key(|(b, _)| ((b.y / 1500.0).floor() as i32, (b.x / 1500.0).floor() as i32));
        let (balls, all): (Vec<Vec4>, Vec<Copied>) = all.into_iter().unzip();
        let around = |of: &[Vec4]| {
            let (lo, hi) = of.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), b| (lo.min(b.truncate()), hi.max(b.truncate())));
            let middle = (lo + hi) * 0.5;
            middle.extend(of.iter().map(|b| b.truncate().distance(middle) + b.w).fold(0.0, f32::max))
        };
        let blocks = balls.chunks(BLOCK).map(around).collect();
        Self { buffer: Rc::new(Buffer::new(&all, true)), all, balls, blocks }
    }

    /// Fill the buffer with the instances in view, of the cities `of` alone if it is given; their
    /// number.
    fn cull(&self, f: &crate::frustum::Frustum, of: Option<&[bool]>, seen: &mut Vec<Copied>) -> i32 {
        let sees = |b: &Vec4| f.sees_sphere(b.truncate(), b.w);
        seen.clear();
        for (k, _) in self.blocks.iter().enumerate().filter(|(_, b)| sees(b)) {
            let these = k * BLOCK..self.all.len().min((k + 1) * BLOCK);
            let mine = |c: &Copied| of.is_none_or(|of| of.get(c.turned[2] as usize) == Some(&true));
            seen.extend(self.all[these.clone()].iter().zip(&self.balls[these]).filter(|(c, b)| mine(c) && sees(b)).map(|(c, _)| *c));
        }
        if !seen.is_empty() {
            self.buffer.update(seen);
        }
        seen.len() as i32
    }
}

/// How a group of instances is shaded.
#[derive(Clone, Debug)]
pub enum InstShading {
    /// Clutter (clutter.fx): textures s0..s3 of the set blended with the model's
    /// Texture1..4 weights; NIF vertex colours mask the per-instance tint.
    Clutter { textures: [Option<String>; 4], weights: [f32; 4] },
    /// A city building with the NIF's own maps (City.fx).
    City,
}

#[derive(Clone, Debug)]
pub struct InstGroup {
    pub nif: String,
    pub instances: Vec<crate::clutter::Instance>,
    pub shading: InstShading,
}

/// Static models drawn many times with GPU instancing (trees, rocks, buildings):
/// geometry lives in immutable GPU buffers, the transforms of those in view in dynamic ones.
pub struct Instanced {
    line: [Line; 3],
    /// 0 = clutter tint, 1 = vertex colour modulation.
    mode: f32,
    draws: Vec<InstDraw>,
    sets: Vec<InstSet>,
    /// The city whose buildings are drawn as selected.
    pub chosen: Option<usize>,
    /// The view the buffers are filled for and the instances of each set in it.
    seen: std::cell::RefCell<Visibility>,
    /// Kept alive for the bindings.
    _textures: Vec<Texture2D>,
    _maps: Vec<Maps>,
}

#[derive(Default)]
struct Visibility {
    view: Option<Mat4>,
    counts: Vec<i32>,
    scratch: Vec<Copied>,
}

/// Pipelines of the instanced shader: as it is, depth only, and blended over what is there.
fn instancing() -> Option<[Line; 3]> {
    let fs = [crate::light::FS_HEAD, crate::light::GLSL_LINEAR, crate::light::GLSL_OCTA, crate::light::GLSL_SHADE, INST_FS].concat();
    let numbers = [
        mq::UniformDesc::new("mvp", mq::UniformType::Mat4),
        mq::UniformDesc::new("sun", mq::UniformType::Float3),
        mq::UniformDesc::new("weights", mq::UniformType::Float4),
        mq::UniformDesc::new("mode", mq::UniformType::Float1),
        mq::UniformDesc::new("cam", mq::UniformType::Float3),
        mq::UniformDesc::new("solid", mq::UniformType::Float1),
        mq::UniformDesc::new("chosen", mq::UniformType::Float1),
    ];
    let over = mq::BlendState::new(
        mq::Equation::Add,
        mq::BlendFactor::Value(mq::BlendValue::SourceAlpha),
        mq::BlendFactor::OneMinusValue(mq::BlendValue::SourceAlpha),
    );
    let [place, look] = Packed::INPUTS;
    let takes = Takes {
        pictures: &["tex0", "tex1", "tex2", "tex3", "NormalMap", "SpecMask", "EnvMask", "EnvMap", "Cube"],
        numbers: &numbers,
        vertex: &[
            place,
            look,
            mq::VertexAttribute::with_buffer("i_at", mq::VertexFormat::Float4, 1),
            mq::VertexAttribute::with_buffer("i_turned", mq::VertexFormat::Float4, 1),
        ],
        copies: &[1],
    };
    let solid = || mq::PipelineParams {
        depth_test: mq::Comparison::LessOrEqual,
        depth_write: true,
        cull_face: mq::CullFace::Back,
        ..Default::default()
    };
    let params = [
        solid(),
        mq::PipelineParams { color_write: (false, false, false, false), ..solid() },
        mq::PipelineParams { color_blend: Some(over), ..solid() },
    ];
    let vs = [crate::light::VS_HEAD, GLSL_PACKED, INST_VS].concat();
    Line::all(&vs, &fs, &takes, params).map_err(|e| eprintln!("instanced shader: {e:#}")).ok()
}

impl ModelCache {
    /// The vertices of a model as [`Self::instanced`] draws them.
    pub fn points(&mut self, assets: &Assets, nif: &str) -> Option<Vec<Vec3>> {
        Some(self.parsed(assets, nif)?.parts.iter().flat_map(|p| &p.positions).map(|&v| v.into()).collect())
    }

    /// One contiguous world-space mesh from the models already cached by
    /// the normal city pass. No asset loads or per-frame instance uploads.
    #[cfg(target_os = "macos")]
    pub fn city_geometry(&self, game: &crate::game::Game) -> Option<Mesh> {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for (_, nif, p, yaw) in game.towns.as_ref()?.buildings(&game.world) {
            let Some(model) = self.parsed.get(nif) else { continue };
            let origin = vec3(p[0], p[1], crate::structures::surface(&game.world, p).0);
            let transform =
                Mat4::from_scale_rotation_translation(Vec3::splat(crate::cities::CITY_SCALE), Quat::from_rotation_z(yaw), origin);
            for part in &model.parts {
                let base = u32::try_from(vertices.len()).ok()?;
                vertices.extend(part.positions.iter().map(|&v| transform.transform_point3(v.into()).to_array()));
                indices.extend(part.triangles.iter().flatten().map(|&i| base + i));
            }
        }
        if indices.is_empty() {
            return None;
        }
        eprintln!("Metal contact scene: {} building triangles", indices.len() / 3);
        Some(Mesh::new(vec![Rc::new(Buffer::new(&vertices, false))], &indices))
    }

    /// Upload instance groups; models that fail to load are skipped.
    pub fn instanced(&mut self, assets: &Assets, groups: &[InstGroup]) -> Option<Instanced> {
        let white = Texture2D::from_rgba8(1, 1, &[255; 4]);
        let mut textures = vec![white.clone(), self.cube.clone()];
        let mut all_maps = Vec::new();
        let mut draws = Vec::new();
        let mut sets = Vec::new();
        let mut mode = 1.0;
        for g in groups {
            if g.instances.is_empty() {
                continue;
            }
            let Some(m) = self.parsed(assets, &g.nif) else { continue };
            let clutter = matches!(g.shading, InstShading::Clutter { .. });
            if clutter {
                mode = 0.0;
            }
            let mut prepared = Vec::new();
            for p in &m.parts {
                let (slots, weights, maps) = match &g.shading {
                    InstShading::Clutter { textures: names, weights } => {
                        let slots: [Texture2D; 4] = std::array::from_fn(|k| {
                            names[k].as_deref().and_then(|t| self.texture(assets, t)).unwrap_or_else(|| white.clone())
                        });
                        let [_, maps @ ..] = dressed(assets, p, None);
                        (slots, *weights, self.maps(assets, maps, p))
                    }
                    InstShading::City => {
                        let (own, maps) = self.pictures(assets, p, None);
                        ([own, white.clone(), white.clone(), white.clone()], [1.0, 0.0, 0.0, 0.0], maps)
                    }
                };
                textures.extend(slots.iter().cloned());
                all_maps.push(maps.clone());
                let colors = if clutter { &p.raw_colors } else { &p.colors };
                let verts: Vec<Packed> =
                    (0..p.positions.len()).map(|k| Packed::new(p.positions[k], p.uvs[k], p.normals[k], colors[k])).collect();
                let idx: Vec<u32> = p.triangles.iter().flatten().copied().collect();
                let far = if clutter { crate::far::fewer(&p.positions, &idx) } else { Vec::new() };
                prepared.push((verts, idx, far, slots, maps, weights));
            }
            let set = InstSet::new([m.min.into(), m.max.into()], &g.instances, clutter);
            let copies = set.buffer.clone();
            sets.push(set);
            for (verts, idx, far, slots, maps, weights) in prepared {
                if idx.is_empty() {
                    continue;
                }
                let pictures =
                    [&slots[0], &slots[1], &slots[2], &slots[3], &maps[0], &maps[1], &maps[2], &maps[3], &self.cube].map(picture);
                let corners = Rc::new(Buffer::new(&verts, false));
                draws.push(InstDraw {
                    far: (!far.is_empty()).then(|| Mesh::new(vec![corners.clone(), copies.clone()], &far)),
                    mesh: Mesh::new(vec![corners, copies.clone()], &idx),
                    pictures,
                    group: sets.len() - 1,
                    weights,
                });
            }
        }
        let line = match &self.instancing {
            Some(l) => l.clone(),
            None => self.instancing.insert(instancing()?).clone(),
        };
        Some(Instanced { line, mode, draws, sets, chosen: None, seen: Default::default(), _textures: textures, _maps: all_maps })
    }
}

impl Instanced {
    /// Draw everything with the camera's view-projection matrix into the current render target;
    /// if there is no `eye` to see it, only that it is there, for shadows.
    pub fn draw(&self, view_proj: Mat4, eye: Option<Vec3>) {
        self.draw_pass(view_proj, eye.unwrap_or_default(), 0, if eye.is_some() { 1.0 } else { -1.0 }, None);
    }

    /// The same of some cities, by their numbers.
    pub fn draw_of(&self, view_proj: Mat4, eye: Vec3, of: &[bool]) {
        self.draw_pass(view_proj, eye, 0, 1.0, Some(of));
    }

    /// The same, see-through: only its nearest surfaces, `solid` of 1 strong.
    pub fn draw_faded(&self, view_proj: Mat4, eye: Vec3, solid: f32) {
        self.draw_pass(view_proj, eye, 1, solid, None);
        self.draw_pass(view_proj, eye, 2, solid, None);
    }

    fn draw_pass(&self, view_proj: Mat4, eye: Vec3, pipeline: usize, solid: f32, of: Option<&[bool]>) {
        let mut seen = self.seen.borrow_mut();
        let cull = crate::frustum::culling_view(view_proj);
        if of.is_some() || seen.view != Some(cull) {
            let frustum = crate::frustum::Frustum::new(cull);
            // Filtered reflections must not replace the unfiltered visibility cache.
            seen.view = of.is_none().then_some(cull);
            let Visibility { counts, scratch, .. } = &mut *seen;
            counts.clear();
            counts.extend(self.sets.iter().map(|s| s.cull(&frustum, of, scratch)));
        }
        // the shader of cities is told minus the camera's place
        let cam = if self.mode > 0.5 { -eye } else { eye };
        direct::draw(|pen| {
            pen.line(&self.line[pipeline]);
            for d in self.draws.iter().filter(|d| seen.counts[d.group] > 0) {
                pen.pictures(&d.pictures, d.pictures.len());
                pen.numbers(&InstUniforms {
                    mvp: view_proj,
                    sun: if cfg!(target_os = "macos") && crate::native_metal() { crate::light::direction() } else { crate::light::SUN },
                    weights: d.weights,
                    mode: self.mode,
                    cam: cam.to_array(),
                    solid,
                    chosen: self.chosen.map_or(-1.0, |c| c as f32),
                });
                pen.draw(d.far.as_ref().filter(|_| crate::far::out()).unwrap_or(&d.mesh), seen.counts[d.group]);
            }
        });
    }

    pub fn instance_count(&self) -> usize {
        self.draws.iter().map(|d| self.sets[d.group].all.len()).sum()
    }
}

/// A part of a station that shows only once it has more tracks than one: the overpass and the
/// far platforms under its `Hidden_…` nodes.
fn comes_later(path: &[String]) -> bool {
    path.iter().any(|n| n.to_ascii_lowercase().starts_with("hidden_"))
}
