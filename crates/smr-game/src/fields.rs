//! The grain around farms (`Grass.fx`): patches of pictures that
//! always face the camera and sway in the wind. They are laid out when a game starts or is
//! loaded; what new track takes stays bare until then.

use crate::network::{Network, nearest_point};
use crate::passes::Shadows;
use crate::world::World;
use anyhow::{Result, anyhow};
use macroquad::miniquad as mq;
use macroquad::prelude::*;
use std::path::Path;

/// Clumps in a patch and the length of its sides.
const CLUMPS: usize = 400;
const SIDE: f32 = 280.0;
/// From one patch to the next, three in a row.
const STEP: f32 = 340.0;
/// Half the width of a clump, and its height.
const HALF: f32 = 22.5;
const HIGH: f32 = 60.0;
/// How close to the middle of the track none stands.
const BARE: f32 = 60.0;

/// `rand()` of Microsoft's C library.
struct Dice(u32);

impl Dice {
    /// From 0 to 1.
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.0 >> 16 & 0x7FFF) as f32 * (1.0 / 32_767.0)
    }
}

/// One picture of grain: its foot, and which quarter of the texture it shows.
#[derive(Clone, Copy)]
struct Clump {
    at: [f32; 3],
    from: f32,
    gone: bool,
}

struct Patch {
    corner: [f32; 2],
    clumps: Vec<Clump>,
}

impl Patch {
    fn new(world: &World, corner: [f32; 2]) -> Self {
        let far = corner.map(|c| c + SIDE);
        let mut dice = Dice((far[1] * far[0]) as i32 as u32);
        let clumps = (0..CLUMPS).map(|_| {
            let p = [0, 1].map(|k| dice.roll() * (far[k] - corner[k]) + corner[k]);
            let z = world.surface_at(p).0;
            Clump { at: [p[0], p[1], z], from: dice.roll() * 3.0 * 0.25, gone: z < 10.0 }
        });
        Self { corner, clumps: clumps.collect() }
    }

    /// Clear what the track passes, if any does, and stand the rest on the ground as it is now.
    /// (The original looks for track near a new patch as if the patch lay at sea level, and so
    /// leaves grain on some rails after loading a game.)
    fn tend(&mut self, world: &World, net: &Network) -> bool {
        let [x, y] = self.corner;
        let near: Vec<_> = net
            .pieces
            .iter()
            .map(|p| &p.curve)
            .filter(|c| {
                let b = c.ends().1;
                b[0] <= x + SIDE + BARE && b[2] >= x - BARE && b[1] <= y + SIDE + BARE && b[3] >= y - BARE
            })
            .collect();
        let mut changed = false;
        for c in &mut self.clumps {
            let [x, y, was] = c.at;
            c.at[2] = world.surface_at([x, y]).0;
            let gone = c.gone || near.iter().any(|t| nearest_point(t, [x, y]).1 <= BARE);
            changed |= gone != c.gone || c.at[2] != was;
            c.gone = gone;
        }
        changed
    }

    /// Middle and radius of a ball around all of it.
    fn ball(&self) -> (Vec3, f32) {
        let z = |f: fn(f32, f32) -> f32| self.clumps.iter().map(|c| c.at[2]).reduce(f).unwrap_or(0.0);
        let (low, high) = (z(f32::min), z(f32::max) + HIGH);
        let half = vec3(SIDE * 0.5 + HALF, SIDE * 0.5 + HALF, (high - low) * 0.5);
        (vec3(self.corner[0] + SIDE * 0.5, self.corner[1] + SIDE * 0.5, (low + high) * 0.5), half.length())
    }
}

/// The patches of every farm: four and four more a level, around where its building stands.
fn patches(world: &World) -> Vec<Patch> {
    let farms = world.industries.iter().filter(|i| i.city.is_none() && world.industry_types[i.ty].fields);
    farms
        .flat_map(|farm| {
            let n = 4 * farm.level as usize + 4;
            let half = (n as f32).sqrt() * 300.0 * 0.5;
            let from = farm.at().map(|c| c - half);
            (0..n).map(move |k| [from[0] + (k % 3) as f32 * STEP, from[1] + (k / 3) as f32 * STEP])
        })
        .map(|corner| Patch::new(world, corner))
        .collect()
}

const VS: &str = r#"#version 150
#define attribute in
#define varying out
precision highp float;
attribute vec4 corner;
attribute vec4 clump;
uniform mat4 mvp;
uniform mat4 shadow_matrix;
uniform vec3 right;
uniform vec3 up;
uniform float time;
varying vec2 uv;
varying vec2 shade;
void main() {
    // the wind
    vec4 s = sin((clump.x + clump.y) * vec4(0.23566477, 0.14140001, 0.70700002, 0.35350001) + time * vec4(4.0, 2.6, 3.4, 4.6));
    vec3 sway = vec3(dot(vec4(1.0, 0.5, 0.0, 0.5), s), s.z, 0.0) * (1.0 - corner.w);
    vec3 at = clump.xyz + corner.x * right + corner.y * up + sway;
    gl_Position = mvp * vec4(at, 1.0);
    uv = vec2(clump.w + corner.z, corner.w);
    shade = (shadow_matrix * vec4(at, 1.0)).xy * 0.5 + 0.5;
}
"#;

const FS: &str = r#"
varying vec2 uv;
varying vec2 shade;
uniform sampler2D Grain;
uniform sampler2D Shadow;
uniform float least;
void main() {
    vec4 t = texture2D(Grain, uv);
    if (t.a * 255.0 < least) discard;
    // iGrassColor, and the sun on level ground with the light all around; what
    // is soft goes on twice in the original (the third pass of the effect only sets a state and
    // so repeats the second)
    vec3 c = t.rgb * vec3(1.0, 225.0 / 255.0, 168.0 / 255.0) * texture2D(Shadow, shade).rgb * (246.0 / 255.0);
    frag = vec4(c, 1.0 - (1.0 - t.a) * (1.0 - t.a));
}
"#;

#[repr(C)]
struct Uniforms {
    mvp: Mat4,
    shadow_matrix: Mat4,
    right: [f32; 3],
    up: [f32; 3],
    time: f32,
    least: f32,
}

// The Metal shader reads these rows as a packed array of floats.
#[cfg(target_vendor = "apple")]
const _: () = {
    assert!(std::mem::offset_of!(Uniforms, right) == 32 * size_of::<f32>());
    assert!(std::mem::offset_of!(Uniforms, least) == 39 * size_of::<f32>());
};

/// The shader, and its pipelines for the solid stalks and for their soft edges.
fn pipelines(ctx: &mut dyn mq::RenderingBackend) -> Result<(mq::ShaderId, [mq::Pipeline; 2])> {
    let fs = [crate::light::FS_HEAD, FS].concat();
    let uniforms = [
        ("mvp", mq::UniformType::Mat4),
        ("shadow_matrix", mq::UniformType::Mat4),
        ("right", mq::UniformType::Float3),
        ("up", mq::UniformType::Float3),
        ("time", mq::UniformType::Float1),
        ("least", mq::UniformType::Float1),
    ];
    let meta = mq::ShaderMeta {
        images: ["Grain", "Shadow"].map(String::from).to_vec(),
        uniforms: mq::UniformBlockLayout { uniforms: uniforms.map(|(name, kind)| mq::UniformDesc::new(name, kind)).to_vec() },
    };
    let shader = ctx
        .new_shader(
            if cfg!(target_vendor = "apple") {
                mq::ShaderSource::Msl { program: concat!(include_str!("../shaders/common.metal"), include_str!("../shaders/fields.metal")) }
            } else {
                mq::ShaderSource::Glsl { vertex: VS, fragment: &fs }
            },
            meta,
        )
        .map_err(|e| anyhow!("grain: {e:?}"))?;
    let mut pipeline = |params| {
        ctx.new_pipeline(
            &[mq::BufferLayout::default(), mq::BufferLayout { step_func: mq::VertexStep::PerInstance, ..Default::default() }],
            &[
                mq::VertexAttribute::with_buffer("corner", mq::VertexFormat::Float4, 0),
                mq::VertexAttribute::with_buffer("clump", mq::VertexFormat::Float4, 1),
            ],
            shader,
            params,
        )
    };
    let over = |source| mq::BlendState::new(mq::Equation::Add, source, mq::BlendFactor::OneMinusValue(mq::BlendValue::SourceAlpha));
    let pipelines = [
        pipeline(mq::PipelineParams { depth_test: mq::Comparison::LessOrEqual, depth_write: true, ..Default::default() }),
        pipeline(mq::PipelineParams {
            depth_test: mq::Comparison::Less,
            depth_write: false,
            color_blend: Some(over(mq::BlendFactor::Value(mq::BlendValue::SourceAlpha))),
            alpha_blend: Some(over(mq::BlendFactor::One)),
            ..Default::default()
        }),
    ];
    Ok((shader, pipelines))
}

/// A patch as the graphics card has it.
struct Laid {
    patch: Patch,
    clumps: mq::BufferId,
    count: i32,
    ball: (Vec3, f32),
}

impl Laid {
    /// Tell the graphics card which clumps stand, and where.
    fn upload(&mut self, ctx: &mut dyn mq::RenderingBackend) {
        let all: Vec<[f32; 4]> = self.patch.clumps.iter().filter(|c| !c.gone).map(|c| [c.at[0], c.at[1], c.at[2], c.from]).collect();
        if !all.is_empty() {
            ctx.buffer_update(self.clumps, mq::BufferSource::slice(&all));
        }
        (self.count, self.ball) = (all.len() as i32, self.patch.ball());
    }
}

pub struct Fields {
    laid: Vec<Laid>,
    shader: mq::ShaderId,
    pipelines: [mq::Pipeline; 2],
    /// Corners of a clump and the triangles between them.
    clump: [mq::BufferId; 2],
    grain: Texture2D,
    white: Texture2D,
}

impl Fields {
    pub fn new(install: &Path, world: &World, net: &Network) -> Result<Self> {
        let grain = crate::scene3d::load_dds(&crate::files::file(install, "Assets/Terrain/Shaders/Grain/Grain_shader_01.dds"), true)?;
        let ctx = unsafe { get_internal_gl() }.quad_context;
        // aside, up, and where in the picture: a quarter of its width, the upper half of it
        let corners = [[HALF, HIGH, 0.25, 0.0], [HALF, 0.0, 0.25, 0.5], [-HALF, 0.0, 0.0, 0.5], [-HALF, HIGH, 0.0, 0.0]];
        let (shader, pipelines) = pipelines(ctx)?;
        let clump = [
            ctx.new_buffer(mq::BufferType::VertexBuffer, mq::BufferUsage::Immutable, mq::BufferSource::slice(&corners)),
            ctx.new_buffer(mq::BufferType::IndexBuffer, mq::BufferUsage::Immutable, mq::BufferSource::slice(&[0u16, 1, 2, 0, 2, 3])),
        ];
        let laid = patches(world).into_iter().map(|mut patch| {
            patch.tend(world, net);
            let clumps =
                ctx.new_buffer(mq::BufferType::VertexBuffer, mq::BufferUsage::Dynamic, mq::BufferSource::empty::<[f32; 4]>(CLUMPS));
            let mut laid = Laid { patch, clumps, count: 0, ball: (Vec3::ZERO, 0.0) };
            laid.upload(ctx);
            laid
        });
        Ok(Self { laid: laid.collect(), shader, pipelines, clump, grain, white: Texture2D::from_rgba8(1, 1, &[255; 4]) })
    }

    /// Track or the ground changed: what is in the way goes.
    pub fn tend(&mut self, world: &World, net: &Network) {
        if self.laid.is_empty() {
            return;
        }
        let ctx = unsafe { get_internal_gl() }.quad_context;
        for l in &mut self.laid {
            if l.patch.tend(world, net) {
                l.upload(ctx);
            }
        }
    }

    /// Draw it for a camera that looks `ahead`, with the wind at `time` and the shade there is.
    pub fn draw(&self, view_proj: Mat4, ahead: Vec3, time: f32, shadows: Option<&Shadows>) {
        // seen from straight above it lies flat, its top to the south, as the original's camera
        // is a hair off the vertical
        let up = (Vec3::Z - ahead.z * ahead).try_normalize().unwrap_or(-Vec3::Y);
        let right = up.cross(ahead).normalize_or_zero();
        let frustum = crate::frustum::Frustum::new(view_proj);
        let seen: Vec<_> = self.laid.iter().filter(|l| l.count > 0 && frustum.sees_sphere(l.ball.0, l.ball.1)).collect();
        if seen.is_empty() {
            return;
        }
        // pixels a unit takes, times how far away it is
        let across = view_proj.row(0).truncate().length() * screen_width() * screen_dpi_scale() * 0.5;
        let shade = shadows.map_or(&self.white, |s| s.texture());
        let mut uniforms = Uniforms {
            mvp: view_proj,
            shadow_matrix: shadows.map_or(Mat4::IDENTITY, |s| s.matrix()),
            right: right.to_array(),
            up: up.to_array(),
            time,
            least: 0.0,
        };
        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
        let pass = gl.quad_gl.get_active_render_pass();
        let ctx = gl.quad_context;
        ctx.begin_pass(pass, mq::PassAction::Nothing);
        for l in seen {
            let bindings = mq::Bindings {
                vertex_buffers: vec![self.clump[0], l.clumps],
                index_buffer: self.clump[1],
                images: [&self.grain, shade].map(|t| t.raw_miniquad_id()).to_vec(),
            };
            // the solid stalks (alpha above 250), then over them what is soft. Drawn smaller than
            // the least of the picture's three sizes has it, a clump has no solid ones.
            let away = (view_proj * l.ball.0.extend(1.0)).w - l.ball.1;
            let solid = 2.0 * HALF * across > 32.0 * away;
            for (pipeline, least) in [(self.pipelines[0], 250.5), (self.pipelines[1], 0.5)].into_iter().skip(!solid as usize) {
                ctx.apply_pipeline(&pipeline);
                ctx.apply_bindings(&bindings);
                uniforms.least = least;
                ctx.apply_uniforms(mq::UniformsSource::table(&uniforms));
                ctx.draw(0, 6, l.count);
            }
        }
        ctx.end_render_pass();
    }
}

impl Drop for Fields {
    fn drop(&mut self) {
        let ctx = unsafe { get_internal_gl() }.quad_context;
        for b in self.laid.iter().map(|l| l.clumps).chain(self.clump) {
            ctx.delete_buffer(b);
        }
        for p in self.pipelines {
            ctx.delete_pipeline(p);
        }
        ctx.delete_shader(self.shader);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice_are_those_of_the_c_library() {
        let mut d = Dice(1);
        let first: Vec<i32> = (0..5).map(|_| (d.roll() * 32_767.0).round() as i32).collect();
        assert_eq!(first, [41, 18_467, 6_334, 26_500, 19_169]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn grain_grows_around_farms_and_makes_way_for_track() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let farms: Vec<_> = world.industries.iter().filter(|i| world.industry_types[i.ty].fields).collect();
        assert!(!farms.is_empty() && farms.iter().all(|f| world.industry_types[f.ty].name == "Grain Farm"));
        let mut all = patches(&world);
        assert_eq!(all.len(), farms.iter().map(|f| 4 * f.level as usize + 4).sum::<usize>());
        let patch = &mut all[0];
        let standing = |p: &Patch| p.clumps.iter().filter(|c| !c.gone).count();
        assert_eq!(standing(patch), CLUMPS);
        // track along the middle of the patch
        let [x, y] = patch.corner;
        let mut net = Network::default();
        let ends = [-100.0, 380.0].map(|d| [x + d, y + SIDE * 0.5, 0.0]);
        let (a, b) = (net.add_node(ends[0], std::f32::consts::PI), net.add_node(ends[1], 0.0));
        net.add_piece(a, b, crate::network::Curve::new(ends[0], 0.0, ends[1], 0.0).unwrap());
        assert!(patch.tend(&world, &net));
        let left = standing(patch);
        assert!((180..280).contains(&left), "{left}");
        assert!(
            patch.clumps.iter().all(|c| c.gone == ((c.at[1] - y - SIDE * 0.5).abs() < 58.0) || (c.at[1] - y - SIDE * 0.5).abs() < 61.0)
        );
        // it does not come back when the track goes
        assert!(!patch.tend(&world, &Network::default()));
        assert_eq!(standing(patch), left);
    }
}
