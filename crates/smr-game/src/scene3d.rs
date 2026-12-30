//! 3D terrain built from the scenario atlas and the game's own terrain textures,
//! blended per triangle the way the original does (see `terrain_mat`).

use crate::dds;
use crate::direct::{self, Line, Takes, picture};
use crate::files::Folder;
use crate::frustum::{Frustum, Still};
use crate::terrain_mat::{self, MATERIALS, TEXTURE_SCALE};
use crate::world::World;
use anyhow::{Context, Result};
use macroquad::miniquad as mq;
use macroquad::miniquad::{self, BlendFactor, BlendState, BlendValue, Comparison, Equation, MipmapFilterMode, PipelineParams, TextureWrap};
use macroquad::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

/// Samples per water chunk side (60 quads), so a chunk stays under the u16 index limit.
/// Per-mesh limits below the draw-call capacity set in `main::conf`.
const MAX_VERTICES: usize = 60_000;
const MAX_INDICES: usize = 190_000;

pub(crate) fn upload(width: usize, height: usize, rgba: &[u8], repeat: bool, mipmaps: bool) -> Texture2D {
    let t = Texture2D::from_rgba8(width as u16, height as u16, rgba);
    t.set_filter(FilterMode::Linear);
    let id = t.raw_miniquad_id();
    // SAFETY: plain texture state changes on the single render thread.
    let gl = unsafe { get_internal_gl() };
    if repeat {
        gl.quad_context.texture_set_wrap(id, TextureWrap::Repeat, TextureWrap::Repeat);
    }
    if mipmaps {
        gl.quad_context.texture_generate_mipmaps(id);
        gl.quad_context.texture_set_min_filter(id, miniquad::FilterMode::Linear, MipmapFilterMode::Linear);
        if repeat {
            remember(&t, width.max(height).ilog2() as i32);
        }
    }
    t
}

/// The same of a picture that may bring its smaller versions along; the original takes those of
/// the file.
pub(crate) fn upload_levels(levels: &[dds::Rgba], repeat: bool) -> Texture2D {
    use miniquad::gl::*;
    let first = &levels[0];
    let t = upload(first.width, first.height, &first.pixels, repeat, levels.len() == 1 || crate::native_metal());
    if levels.len() == 1 || crate::native_metal() {
        return t;
    }
    // miniquad takes no smaller versions right
    with_bound(&t, || {
        for (k, l) in levels.iter().enumerate().skip(1) {
            // SAFETY: each picture is as long as its size says
            unsafe {
                glTexImage2D(
                    GL_TEXTURE_2D,
                    k as _,
                    GL_RGBA as _,
                    l.width as _,
                    l.height as _,
                    0,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    l.pixels.as_ptr() as _,
                )
            };
        }
    });
    has_levels(&t, levels.len(), repeat);
    t
}

/// `t` has that many versions of its picture.
fn has_levels(t: &Texture2D, n: usize, repeat: bool) {
    use miniquad::gl::*;
    let last = n as i32 - 1;
    // SAFETY: render thread; `t` is bound.
    with_bound(t, || unsafe { glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAX_LEVEL, last) });
    unsafe { get_internal_gl() }.quad_context.texture_set_min_filter(
        t.raw_miniquad_id(),
        miniquad::FilterMode::Linear,
        MipmapFilterMode::Linear,
    );
    if repeat {
        remember(t, last);
    }
}

/// The picture of a DDS file, packed as it is there where the card can read that: unpacked it takes
/// long to make and four to eight times the memory.
pub(crate) fn upload_dds(bytes: &[u8], repeat: bool) -> Result<Texture2D> {
    use miniquad::gl::*;
    let Some((kind, levels)) = dds::packed(bytes).filter(|p| p.1.len() > 1 && reads_packed()) else {
        return Ok(upload_levels(&dds::levels(bytes)?, repeat));
    };
    let kind = match &kind {
        b"DXT1" => 0x83F1,
        b"DXT3" => 0x83F2,
        _ => 0x83F3,
    };
    let t = upload(1, 1, &[0; 4], repeat, false);
    let (w, h, _) = levels[0];
    unsafe { get_internal_gl() }.quad_context.texture_resize(t.raw_miniquad_id(), w as u32, h as u32, None);
    with_bound(&t, || {
        for (k, (w, h, own)) in levels.iter().enumerate() {
            // SAFETY: each picture is as long as its size says
            unsafe { glCompressedTexImage2D(GL_TEXTURE_2D, k as _, kind, *w as _, *h as _, 0, own.len() as _, own.as_ptr() as _) };
        }
    });
    has_levels(&t, levels.len(), repeat);
    Ok(t)
}

thread_local! {
    static READS: RefCell<std::cell::OnceCell<bool>> = const { RefCell::new(std::cell::OnceCell::new()) };
    static MAX: RefCell<std::cell::OnceCell<i32>> = const { RefCell::new(std::cell::OnceCell::new()) };
}

#[cfg(target_vendor = "apple")]
pub fn reset_context() {
    PICTURES.take();
    ANISOTROPY.set(1);
    READS.take();
    MAX.take();
    crate::direct::reset_context();
}

/// Does the card read pictures packed as in DDS files?
fn reads_packed() -> bool {
    if crate::native_metal() {
        return false;
    }
    use miniquad::gl::*;
    // SAFETY: render thread; the names are the driver's own, which stay
    READS.with_borrow(|r| {
        *r.get_or_init(|| unsafe {
            let mut n = 0;
            glGetIntegerv(GL_NUM_EXTENSIONS, &mut n);
            (0..n as u32)
                .map(|k| glGetStringi(GL_EXTENSIONS, k))
                .any(|name| !name.is_null() && std::ffi::CStr::from_ptr(name.cast()) == c"GL_EXT_texture_compression_s3tc")
        })
    })
}

/// Do `what` with the texture bound, then bind again what was before.
fn with_bound(t: &Texture2D, what: impl FnOnce()) {
    use miniquad::gl::*;
    const GL_TEXTURE_BINDING_2D: u32 = 0x8069;
    // SAFETY: plain texture calls on the single render thread
    unsafe {
        #[allow(irrefutable_let_patterns)]
        if let miniquad::RawId::OpenGl(raw) = get_internal_gl().quad_context.texture_raw_id(t.raw_miniquad_id()) {
            let mut before = 0;
            glGetIntegerv(GL_TEXTURE_BINDING_2D, &mut before);
            glBindTexture(GL_TEXTURE_2D, raw);
            what();
            glBindTexture(GL_TEXTURE_2D, before as _);
        }
    }
}

thread_local! {
    /// The pictures on the ground and on models with the number of their smallest version, held
    /// loosely, and how many of the largest versions are left out.
    static PICTURES: RefCell<(Vec<(Texture2D, i32)>, i32)> = const { RefCell::new((Vec::new(), 0)) };
}

fn begin_at(t: &Texture2D, level: i32) {
    use miniquad::gl::*;
    // SAFETY: render thread; `t` is bound
    with_bound(t, || unsafe { glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_BASE_LEVEL, level) });
}

/// Only advertise filtering the driver can apply to mipmapped textures.
pub fn anisotropy_levels() -> &'static [u8] {
    use miniquad::gl::*;
    const LEVELS: &[u8] = &[1, 2, 4, 8, 16];
    if crate::native_metal() {
        return LEVELS;
    }
    // SAFETY: called on the render thread with the OpenGL context current.
    let max = MAX.with_borrow(|m| {
        *m.get_or_init(|| unsafe {
            let (mut n, mut limit) = (0, 1);
            glGetIntegerv(GL_NUM_EXTENSIONS, &mut n);
            for k in 0..n {
                let name = glGetStringi(GL_EXTENSIONS, k as u32);
                if !name.is_null()
                    && matches!(
                        std::ffi::CStr::from_ptr(name.cast()).to_bytes(),
                        b"GL_EXT_texture_filter_anisotropic" | b"GL_ARB_texture_filter_anisotropic"
                    )
                {
                    glGetIntegerv(0x84FF, &mut limit); // GL_MAX_TEXTURE_MAX_ANISOTROPY_EXT
                    break;
                }
            }
            limit.max(1)
        })
    });
    &LEVELS[..LEVELS.partition_point(|&x| i32::from(x) <= max)]
}

thread_local!(static ANISOTROPY: std::cell::Cell<u8> = const { std::cell::Cell::new(1) });

fn filter(t: &Texture2D, level: u8) {
    use miniquad::gl::*;
    if crate::native_metal() {
        let id = t.raw_miniquad_id();
        // SAFETY: mipmapped scene texture on the rendering thread.
        unsafe { get_internal_gl() }.quad_context.texture_set_anisotropy(id, level);
        return;
    }
    // SAFETY: extension checked before enabling or resetting this parameter.
    with_bound(t, || unsafe { glTexParameterf(GL_TEXTURE_2D, 0x84FE, level as f32) });
}

pub fn set_anisotropy(wanted: u8) {
    let level = anisotropy_levels().iter().copied().rfind(|&n| n <= wanted).unwrap_or(1);
    if ANISOTROPY.replace(level) != level {
        PICTURES.with_borrow_mut(|(all, _)| {
            all.retain(|(t, _)| t.width() > 1.0);
            for (t, _) in all {
                filter(t, level);
            }
        });
    }
}

fn remember(t: &Texture2D, last: i32) {
    if ANISOTROPY.get() > 1 {
        filter(t, ANISOTROPY.get());
    }
    PICTURES.with_borrow_mut(|(all, skip)| {
        if *skip > 0 {
            begin_at(t, last.min(*skip));
        }
        all.push((t.weak_clone(), last));
    });
}

/// Texture Quality: 2 every picture whole, 1 and 0 from half and a quarter of its
/// size on. All of them change at once.
pub fn set_texture_quality(quality: u8) {
    PICTURES.with_borrow_mut(|(all, skip)| {
        let new = 2 - i32::from(quality.min(2));
        if *skip == new {
            return;
        }
        *skip = new;
        // one that is gone reads as macroquad's single white dot
        all.retain(|(t, _)| t.width() > 1.0);
        all.iter().for_each(|(t, last)| begin_at(t, new.min(*last)));
    });
}

pub fn load_dds(path: &Path, repeat: bool) -> Result<Texture2D> {
    upload_dds(&std::fs::read(path).with_context(|| path.display().to_string())?, repeat)
}

const TERRAIN_VS: &str = r#"#version 150
#define attribute in
#define varying out
precision highp float;
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
attribute vec4 normal;
varying vec3 wpos;
varying vec2 map_uv;
varying vec4 wa;
varying vec2 wb;
varying vec3 n;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * vec4(position, 1.0);
    wpos = position;
    // grid sample centre: col = x/64 + 300, row = 300 - y/64
    vec2 at = vec2(position.x / 64.0 + 300.5, 300.5 - position.y / 64.0);
    map_uv = clamp(at, 0.5, 601.0 - 0.5) / 601.0;
    wa = color0 / 255.0;
    wb = texcoord;
    n = normalize(normal.xyz);
}
"#;

/// `TerrainShaderPSBase`, by `QUALITY`. 1: the textures are blended by d_i = alpha_i^4 * w_i,
/// normalised, lit by the light cube (x 1.5, plus shine) and tinted. 2: each is lit along its own
/// normal map first. 0, `TerrainShaderPS11_2`: blended by w_i alone and lit by the sun and the
/// sky.
const TERRAIN_FS: &str = r#"
varying vec3 wpos;
varying vec2 map_uv;
varying vec4 wa;
varying vec2 wb;
varying vec3 n;
uniform sampler2D S0;
uniform sampler2D S1;
uniform sampler2D S2;
uniform sampler2D S3;
uniform sampler2D S4;
uniform sampler2D S5;
#if QUALITY > 1
// normal maps in pairs (xy of one, xy of the next)
uniform sampler2D N01;
uniform sampler2D N23;
uniform sampler2D N45;
#define PAIR(maps) texture2D(maps, uv)
#else
#define PAIR(maps) vec4(0.5)
#endif
// tint map with the light cube to its right
uniform sampler2D Tint;
uniform vec3 cam;
uniform vec4 modes_a;
uniform vec2 modes_b;
uniform float slots;
uniform float scale;
uniform vec3 shallow;
uniform vec3 deep;
uniform vec3 sun;
// the mesh's own texture: cast shadows
uniform sampler2D Texture;
vec2 proj(float m) {
    if (m < 0.5) return vec2(wpos.x, -wpos.y) * scale;
    if (m < 1.5) return vec2(wpos.x, wpos.z) * scale;
    return vec2(wpos.y, wpos.z) * scale;
}
vec3 up;
vec3 tu;
vec3 tv;
vec3 h;
vec3 light(vec2 bump) {
    bump = bump * 2.0 - 1.0;
    vec3 m = bump.x * tu + bump.y * tv + sqrt(max(1.0 - dot(bump, bump), 0.0)) * up;
    // Compensate for the fixed sunlight baked into the scenario cube.
    vec3 original = vec3(0.484275, -0.279596, 0.829038);
    float shift = max(dot(m, sun), 0.0) - max(dot(m, original), 0.0);
    vec2 o = octa(m);
    vec3 l = texture2D(Tint, vec2((601.0 + 256.0 * o.x) / 857.0, 256.0 * o.y / 601.0)).rgb;
    float s = clamp(dot(normalize(m), h), 0.0, 1.0);
    s *= s;
    s *= s;
    return l * l * 1.5 * (1.0 + 0.65 * shift) + 1.6 * s * s;
}
// one texture's colour (read as sRGB, i.e. squared) and its bump, both times its weight, and
// the weight
vec2 bumps;
vec4 layer(sampler2D tex, vec2 uv, vec2 bump, float w) {
    vec4 t = texture2D(tex, uv);
#if QUALITY > 0
    float a = t.a * t.a;
    float d = a * a * w;
#else
    float d = w;
#endif
    bumps += bump * d;
    return vec4(t.rgb * t.rgb * d, d);
}
void main() {
    up = normalize(n);
    tu = normalize(cross(up, vec3(0.0, 1.0, 0.0)));
    tv = normalize(cross(up, vec3(1.0, 0.0, 0.0)));
    h = normalize(normalize(cam - wpos) + sun);
    bumps = vec2(0.0);
    // a pair of normal maps is read once where both its textures lie the same way
    vec2 uv = proj(modes_a.x);
    vec4 pair = PAIR(N01);
    vec4 acc = layer(S0, uv, pair.xy, wa.x);
    if (slots > 1.5) {
        uv = proj(modes_a.y);
        if (modes_a.y != modes_a.x) pair = PAIR(N01);
        acc += layer(S1, uv, pair.zw, wa.y);
    }
    if (slots > 2.5) { uv = proj(modes_a.z); pair = PAIR(N23); acc += layer(S2, uv, pair.xy, wa.z); }
    if (slots > 3.5) {
        uv = proj(modes_a.w);
        if (modes_a.w != modes_a.z) pair = PAIR(N23);
        acc += layer(S3, uv, pair.zw, wa.w);
    }
    if (slots > 4.5) { uv = proj(modes_b.x); pair = PAIR(N45); acc += layer(S4, uv, pair.xy, wb.x); }
    if (slots > 5.5) {
        uv = proj(modes_b.y);
        if (modes_b.y != modes_b.x) pair = PAIR(N45);
        acc += layer(S5, uv, pair.zw, wb.y);
    }
    // blended and lit linearly, then sqrt() back; the light is looked up once, along the
    // blended bump (the original lights every texture by itself, which costs six look-ups)
    float total = max(acc.a, 0.0001);
    vec3 c = acc.rgb / total;
#if QUALITY > 0
    // the bed under water has no bumps (`TerrainWaterShaderPS20`)
    vec2 bump = vec2(0.5);
#if QUALITY > 1
    if (acc.a > 0.0001 && wpos.z > 585.6) bump = bumps / total;
#endif
    c *= light(bump);
#else
    float high = up.z * 0.5 + 0.5;
    vec3 l = max(dot(up, sun), 0.0) + 0.5 * (vec3(0.25, 0.25, 1.0) * high + vec3(0.7, 0.4, 0.25) * (1.0 - high));
    // that shader works with the textures as they are, not linearly
    c *= min(l * l, vec3(1.0));
#endif
    if (wpos.z > 585.6) {
        vec4 s = texture2D(Texture, shadow_uv(wpos));
        c.b += s.a;
        c *= s.rgb;
    }
    vec3 tint = texture2D(Tint, vec2(clamp(map_uv.x, 0.001, 0.999) * 601.0 / 857.0, map_uv.y)).rgb;
    c *= tint * tint;
    // the bed seen through the water (TerrainDepthColor): WATER_HEIGHT 48.8 * 12, MAX_WATER_DEPTH 500
    float depth = clamp((585.6 - wpos.z) / sqrt(max(normalize(cam - wpos).z, 0.01)) / 500.0, 0.0, 1.0);
    float part = pow(depth, 0.2);
    c = mix(c, mix(shallow * shallow, deep * deep, part), min(part, 5.0 * depth));
    // the original ends the terrain shader with sqrt() (gamma)
    frag = vec4(landscape(sqrt(c), wpos.xy), 1.0);
}
"#;

const WATER_VS: &str = r#"#version 150
#define attribute in
#define varying out
precision highp float;
attribute vec3 position;
attribute vec4 normal;
varying vec3 wpos;
varying float below;
varying vec4 seen;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * vec4(position, 1.0);
    seen = gl_Position;
    wpos = position;
    below = normal.w;
}
"#;

/// `TerrainWaterShaderPSHigh`: waves from two frames of a normal map animation, a sky cube with
/// the sun's glints in alpha, the bed below and shadows. The bed and what stands by the water are
/// looked up in pictures (`mirror.rs`), the clouds are worked out here.
const WATER_FS: &str = r#"
varying vec3 wpos;
varying float below;
uniform sampler2D Shadow;
uniform sampler2D N0;
uniform sampler2D N1;
uniform sampler2D Sky;
uniform vec3 cam;
uniform float frame;
uniform sampler2D Plain;
uniform float plain;
uniform sampler2D Clouds;
uniform vec2 drift;
uniform sampler2D Mirror;
uniform mat4 mirror;
uniform sampler2D Bed;
varying vec4 seen;
void main() {
    vec2 uv = vec2(wpos.x, -wpos.y) / 1920.0;
    if (plain > 0.5) {
        // `TerrainWaterShaderPSLow`, its two layers lying together, over the ground
        vec4 t = texture2D(Plain, uv);
        frag = vec4(landscape(t.rgb + t.a * t.a, wpos.xy) * 0.7, 0.7);
        return;
    }
    vec3 n = mix(texture2D(N0, uv), texture2D(N1, uv), frame).rgb * 2.0 - 1.0;
    float depth = clamp(below / 550.0, 0.0, 1.0);
    n.z *= 4.0 - 3.0 * depth;
    n = normalize(n);
    vec3 v = normalize(cam - wpos);
    vec3 r = reflect(-v, n);
    r.z = abs(r.z);
    vec4 sky = texture2D(Sky, octa(r));
    // Fresnel; by the shore only the bed is seen
    float f = 1.0 - clamp(dot(v, n), 0.0, 1.0);
    float k = min(mix(0.1, 0.7, f * f), 1.5 * sqrt(depth));
    // so far across the screen the waves shift what is seen in the water
    vec2 shift = 0.35 * n.xy * sqrt(depth);
    vec3 s = lin(texture2D(Shadow, shadow_uv(wpos) + 0.4 * shift).rgb);
    s = mix(s, vec3(1.0), 0.4);
    // where the way up from flat water meets the sheet of clouds (the screen is about 11 000 wide
    // up there)
    vec2 over = wpos.xy - v.xy / max(v.z, 0.05) * (3500.0 - wpos.z) + 11100.0 * shift;
    vec4 cloud = texture2D(Clouds, drift + vec2(over.x, -over.y) / 9600.0);
    float thick = cloud.a * cloud.a;
    vec3 air = mix(lin(sky.rgb), lin(cloud.rgb) * thick, 0.9 * thick);
    vec4 p = mirror * vec4(wpos, 1.0);
    vec4 by = texture2D(Mirror, p.xy / p.w * 0.5 + 0.5 + shift);
    air = mix(air, lin(by.rgb), 0.9 * by.a);
    vec3 bed = lin(texture2D(Bed, seen.xy / seen.w * 0.5 + 0.5 + shift).rgb);
    vec3 c = mix(bed, air, k) + min(sky.a, 15.0 * depth) * vec3(0.992, 0.814, 0.46);
    frag = vec4(landscape(sqrt(clamp(c * s, 0.0, 1.0)), wpos.xy), 1.0);
}
"#;

/// `CoastalWaveShader.fx`: foam strips that roll up the shore and fade. The vertex carries the
/// way to the shore (normal) and phase, length, speed and strength (colour).
const WAVE_VS: &str = r#"#version 150
#define attribute in
#define varying out
precision highp float;
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
attribute vec4 normal;
varying vec2 uv;
varying vec2 shift;
varying float strength;
uniform mat4 Projection;
uniform float time;
void main() {
    vec4 k = color0 / 255.0;
    float phase = k.r * 100.0;
    float size = k.a * k.b;
    float t = 0.15 * time / max(k.g, 0.004) + phase;
    float move = 250.0 * k.g * (sin(t) - 0.6);
    vec3 dir = normal.xyz;
    vec3 right = cross(dir, vec3(0.0, 0.0, 1.0));
    vec3 p = position + 700.0 * size * (texcoord.x - 0.5) * right
        + (move - 460.0 * size * texcoord.y) * dir + vec3(0.0, 0.0, max(move, 0.0) * 0.2);
    gl_Position = Projection * vec4(p, 1.0);
    strength = (cos(t - 0.8) + 0.1) * k.a * 0.65;
    uv = texcoord;
    shift = vec2(0.03 * (time + phase), 0.0);
}
"#;

const WAVE_FS: &str = r#"
varying vec2 uv;
varying vec2 shift;
varying float strength;
uniform sampler2D Foam;
void main() {
    float foam = 0.7 * (texture2D(Foam, uv + shift).r + texture2D(Foam, uv - shift).g);
    frag = vec4(1.0, 1.0, 1.0, clamp(strength * foam * texture2D(Foam, uv).b, 0.0, 1.0));
}
"#;

/// Nothing but depth, so that the ground hides what is under it.
const HIDE_FS: &str = "void main() { frag = vec4(0.0); }";

/// One material set: up to 6 textures, their projections and the meshes using them.
struct Batch {
    /// Its textures and their normal maps, kept as long as it stands.
    _textures: Vec<Texture2D>,
    slots: f32,
    modes: [f32; 6],
    meshes: Vec<Still>,
    /// The six textures (the first one in the unused slots), then the normal maps of the best
    /// shader, two to a texture.
    images: Vec<crate::direct::Picture>,
}

impl Batch {
    /// Its meshes in view.
    fn seen<'a>(&'a self, f: &'a Frustum) -> impl Iterator<Item = (&'a Self, &'a Still)> {
        self.meshes.iter().filter(|m| m.seen(f)).map(move |m| (self, m))
    }
}

/// A pipeline for macroquad's vertices, attribute for attribute.
fn pipeline(vertex: &str, fragment: &str, params: PipelineParams, images: &[&str], uniforms: &[(&str, UniformType)]) -> Result<Line> {
    use mq::{VertexAttribute as A, VertexFormat as F};
    let numbers: Vec<_> = uniforms.iter().map(|&(name, kind)| UniformDesc::new(name, kind)).collect();
    let attributes =
        [A::new("position", F::Float3), A::new("texcoord", F::Float2), A::new("color0", F::Byte4), A::new("normal", F::Float4)];
    Line::new(vertex, fragment, &Takes { pictures: images, numbers: &numbers, vertex: &attributes, copies: &[] }, params)
        .context("terrain shader")
}

/// The ground's pipeline.
struct Ground {
    line: Line,
    uniforms: GroundUniforms,
    tint: crate::direct::Picture,
    /// Stands in for the shadows where there are none.
    unshaded: Texture2D,
}

/// In the order of the layout in `Ground::new`.
#[repr(C)]
#[derive(Clone, Copy)]
struct GroundUniforms {
    projection: Mat4,
    shadow_matrix: Mat4,
    cam: [f32; 3],
    sun: [f32; 3],
    scale: f32,
    shallow: [f32; 3],
    deep: [f32; 3],
    modes_a: [f32; 4],
    modes_b: [f32; 2],
    slots: f32,
    haze: [f32; 2],
}

// The Metal shader reads these rows as a packed array of floats.
#[cfg(target_vendor = "apple")]
const _: () = {
    assert!(std::mem::offset_of!(GroundUniforms, cam) == 32 * size_of::<f32>());
    assert!(std::mem::offset_of!(GroundUniforms, scale) == 38 * size_of::<f32>());
    assert!(std::mem::offset_of!(GroundUniforms, slots) == 51 * size_of::<f32>());
    assert!(std::mem::offset_of!(GroundUniforms, haze) == 52 * size_of::<f32>());
};

impl Ground {
    fn new(vertex: &str, fragment: &str, bumps: bool, tint: &Texture2D, [shallow, deep]: [Vec3; 2], haze: [f32; 2]) -> Result<Self> {
        use UniformType as T;
        let mut images = vec!["S0", "S1", "S2", "S3", "S4", "S5"];
        images.extend(["N01", "N23", "N45"].iter().filter(|_| bumps));
        images.extend(["Tint", "Texture"]);
        let uniforms = [
            ("Projection", T::Mat4),
            ("shadow_matrix", T::Mat4),
            ("cam", T::Float3),
            ("sun", T::Float3),
            ("scale", T::Float1),
            ("shallow", T::Float3),
            ("deep", T::Float3),
            ("modes_a", T::Float4),
            ("modes_b", T::Float2),
            ("slots", T::Float1),
            ("haze", T::Float2),
        ];
        let line = pipeline(vertex, fragment, solid(), &images, &uniforms)?;
        let uniforms = GroundUniforms {
            projection: Mat4::IDENTITY,
            shadow_matrix: crate::passes::NOWHERE,
            cam: [0.0; 3],
            sun: crate::light::SUN,
            scale: TEXTURE_SCALE,
            shallow: shallow.to_array(),
            deep: deep.to_array(),
            modes_a: [0.0; 4],
            modes_b: [0.0; 2],
            slots: 0.0,
            haze,
        };
        Ok(Self { line, uniforms, tint: picture(tint), unshaded: Texture2D::from_rgba8(1, 1, &[255, 255, 255, 0]) })
    }
}

/// In the order of the layout in `Water::new`.
#[repr(C)]
#[derive(Clone, Copy)]
struct WaterUniforms {
    projection: Mat4,
    shadow_matrix: Mat4,
    mirror: Mat4,
    cam: [f32; 3],
    frame: f32,
    drift: [f32; 2],
    plain: f32,
    haze: [f32; 2],
}

// The Metal shader reads these rows as a packed array of floats.
#[cfg(target_vendor = "apple")]
const _: () = {
    assert!(std::mem::offset_of!(WaterUniforms, cam) == 48 * size_of::<f32>());
    assert!(std::mem::offset_of!(WaterUniforms, plain) == 54 * size_of::<f32>());
    assert!(std::mem::offset_of!(WaterUniforms, haze) == 55 * size_of::<f32>());
};

struct WaterTile {
    mesh: Still,
    #[cfg(target_vendor = "apple")]
    patches: Vec<[Vec4; 2]>,
}

#[cfg(target_os = "macos")]
struct WaterRays {
    track: Option<u64>,
    ready: bool,
    // Remember failure too, so a low-memory or unsupported Mac doesn't retry every frame.
    scene: Option<mq::TriangleScene>,
    line: Option<Line>,
}

/// The water's surface.
struct Water {
    line: Line,
    #[cfg(target_os = "macos")]
    rays: Option<WaterRays>,
    uniforms: WaterUniforms,
    /// Of each tile of the terrain; none where it is dry.
    tiles: Vec<Option<WaterTile>>,
    #[cfg(target_vendor = "apple")]
    slope: f32,
    /// Its normal map animation.
    frames: Vec<Texture2D>,
    sky: Texture2D,
    plain: Texture2D,
    clouds: Option<Texture2D>,
    mirror: Option<Texture2D>,
    bed: Option<Texture2D>,
}

impl Water {
    fn new(world: &World, dir: &Folder, fragment: &str) -> Result<Self> {
        use UniformType as T;
        let uniforms = [
            ("Projection", T::Mat4),
            ("shadow_matrix", T::Mat4),
            ("mirror", T::Mat4),
            ("cam", T::Float3),
            ("frame", T::Float1),
            ("drift", T::Float2),
            ("plain", T::Float1),
            ("haze", T::Float2),
        ];
        // the simple water lets the ground through
        let blend = BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::OneMinusValue(BlendValue::SourceAlpha));
        let side = crate::light::SIDE;
        #[cfg(target_vendor = "apple")]
        let mut slope = 0.0f32;
        let frames = (1..=32)
            .map(|k| {
                let path = dir.join(format!("water_{k:03}.dds"));
                #[cfg(target_vendor = "apple")]
                if crate::native_metal() {
                    let image = dds::decode(&std::fs::read(&path).with_context(|| path.display().to_string())?)?;
                    slope = slope.max(wave_slope(&image));
                    return Ok(upload(image.width, image.height, &image.pixels, true, true));
                }
                load_dds(&path, true)
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            #[cfg(target_os = "macos")]
            rays: None,
            line: pipeline(
                WATER_VS,
                fragment,
                PipelineParams { color_blend: Some(blend), ..solid() },
                &["N0", "N1", "Sky", "Plain", "Shadow", "Clouds", "Mirror", "Bed"],
                &uniforms,
            )?,
            uniforms: WaterUniforms {
                projection: Mat4::IDENTITY,
                shadow_matrix: crate::passes::NOWHERE,
                mirror: crate::passes::NOWHERE,
                cam: [0.0; 3],
                frame: 0.0,
                drift: [0.0; 2],
                plain: 0.0,
                haze: world.haze_bounds(),
            },
            tiles: (0..tiles_per_side(world.grid).pow(2)).map(|t| water_mesh(world, t)).collect(),
            #[cfg(target_vendor = "apple")]
            slope,
            frames,
            sky: upload(side, side, &crate::light::octahedral(&dir.join("water_env_5.dds"))?, false, false),
            plain: load_dds(&dir.join("SimpleWater.dds"), true)?,
            clouds: None,
            mirror: None,
            bed: None,
        })
    }
}

/// Foam on the shore.
struct Waves {
    line: Line,
    meshes: Vec<Still>,
    foam: Texture2D,
}

/// In the order of the layout in `Waves::new`.
#[repr(C)]
#[derive(Clone, Copy)]
struct WaveUniforms {
    projection: Mat4,
    time: f32,
}

impl Waves {
    fn new(world: &World, dir: &Folder, fragment: &str, small: bool) -> Result<Self> {
        let blend = BlendState::new(
            Equation::Add,
            BlendFactor::Value(BlendValue::SourceAlpha),
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        );
        let uniforms = [("Projection", UniformType::Mat4), ("time", UniformType::Float1)];
        Ok(Self {
            line: pipeline(
                WAVE_VS,
                fragment,
                PipelineParams { color_blend: Some(blend), depth_write: false, ..solid() },
                &["Foam"],
                &uniforms,
            )?,
            meshes: wave_meshes(world, small).iter().map(|m| Still::new(m, 1000.0)).collect(),
            foam: load_dds(&dir.join("WaveCombined.dds"), true)?,
        })
    }
}

/// Quads per terrain tile side; a terrain change rebuilds only the tiles it touches.
const TILE: usize = 60;

/// What is no longer shown and when that was: the card may be drawing it still, and freeing its
/// buffers then waits for it (45 ms for 12 tiles).
struct Retired<T>(std::collections::VecDeque<(f64, T)>);

impl<T> Retired<T> {
    fn put(&mut self, now: f64, what: T) {
        self.0.push_back((now, what));
    }

    /// Once a frame: free some of what the card has surely finished with. A quarter of it, not only
    /// a few: a track planned across the map replaces a hundred tiles ten times a second.
    fn free(&mut self, now: f64) {
        let done = self.0.partition_point(|r| now - r.0 >= 0.25);
        self.0.drain(..done.min(done.div_ceil(4).max(4)));
    }
}

#[cfg(target_os = "macos")]
struct ContactScene {
    key: (u64, Option<u32>),
    scene: Option<mq::TriangleScene>,
    ready: bool,
}

pub struct Terrain3d {
    #[cfg(target_os = "macos")]
    contacts: Option<ContactScene>,
    /// `TerrainShaderLevel` (Options: Shader Quality): 0 plain ground and water, 1 no bumps on
    /// the ground and only the large waves, 2 everything.
    quality: u8,
    /// Material batches per tile (row-major, `tiles_per_side(world.grid)` per side).
    tiles: Vec<Vec<Batch>>,
    /// The same of larger squares, to be seen from far out; empty until they are wanted.
    far: Vec<Vec<Batch>>,
    /// Tiles no longer shown.
    replaced: Retired<(Vec<Batch>, Option<WaterTile>)>,
    mats: Vec<u8>,
    weights: terrain_mat::Weights,
    by_name: HashMap<String, Texture2D>,
    tex_dir: Folder,
    ground: Ground,
    water: Water,
    waves: Option<Waves>,
    /// Draws the ground's depth alone.
    hide: Line,
    /// Cast shadows, set each frame.
    shadow: Option<Texture2D>,
    _tint: Texture2D,
}

fn solid() -> PipelineParams {
    // without the write miniquad turns the depth test off as well; see `draw_waves`
    PipelineParams { depth_test: Comparison::LessOrEqual, depth_write: true, ..Default::default() }
}

/// The background beyond the terrain, also the final colour of the haze.
pub const HAZE: Color = Color::from_rgba(176, 195, 198, 255);

impl Terrain3d {
    pub fn new(world: &World, install: &Path, quality: u8) -> Result<Self> {
        let tex_dir = Folder::new(install, "Assets/Terrain/Textures");
        let mats = terrain_mat::sample_materials(world, &|c, r| world.slope(c, r));
        let weights = terrain_mat::weights(&mats);
        let mut by_name: HashMap<String, Texture2D> = HashMap::new();
        let bumps = quality > 1;
        let all: Vec<usize> = (0..tiles_per_side(world.grid).pow(2)).collect();
        let mut tiles = Vec::with_capacity(all.len());
        for data in tile_meshes(world, &weights, &all, 1) {
            tiles.push(build_tile(data, &mut by_name, &tex_dir, bumps)?);
        }

        // a material takes 12 textures at most, so the light cube shares one with the tint
        let side = crate::light::SIDE;
        let cube = crate::light::octahedral(&crate::files::file(install, &format!("Assets/SharedMaps/{}", world.cube_light)))?;
        let mut tint = Vec::with_capacity(world.grid * (world.grid + side) * 4);
        for (r, row) in world.tint.chunks(world.grid).enumerate() {
            tint.extend(row.iter().flat_map(|t| [t[0], t[1], t[2], 255]));
            tint.extend(cube.chunks(side * 4).nth(r).map_or_else(|| vec![0; side * 4], <[u8]>::to_vec));
        }
        let tint = upload(world.grid + side, world.grid, &tint, false, false);
        let level = format!(
            "#define QUALITY {quality}\n
            uniform vec2 haze;
            vec3 landscape(vec3 rgb, vec2 p) {{
                vec2 f = smoothstep(vec2(haze.x), vec2(haze.y), abs(p));
                return mix(rgb, vec3({:.8}, {:.8}, {:.8}), 1.0 - (1.0-f.x)*(1.0-f.y));
            }}
        ",
            HAZE.r, HAZE.g, HAZE.b
        );
        let shader = |main: &str| {
            [crate::light::FS_HEAD, &level, crate::light::GLSL_OCTA, crate::light::GLSL_LINEAR, crate::passes::GLSL_SHADOW, main].concat()
        };
        let water_dir = Folder::new(install, "Assets/Terrain/Water");
        let colors = world.water_colors.map(|c| Vec3::from(c.map(|v| v as f32 / 255.0)));
        Ok(Self {
            #[cfg(target_os = "macos")]
            contacts: None,
            quality,
            tiles,
            far: Vec::new(),
            replaced: Retired(Default::default()),
            mats,
            weights,
            by_name,
            tex_dir,
            ground: Ground::new(
                &sized(TERRAIN_VS, world.grid, side),
                &shader(&sized(TERRAIN_FS, world.grid, side)),
                bumps,
                &tint,
                colors,
                world.haze_bounds(),
            )?,
            water: Water::new(world, &water_dir, &shader(WATER_FS))?,
            waves: if quality > 0 { Some(Waves::new(world, &water_dir, &shader(WAVE_FS), quality > 1)?) } else { None },
            hide: pipeline(TERRAIN_VS, &shader(HIDE_FS), solid(), &[], &[("Projection", UniformType::Mat4)])?,
            shadow: None,
            _tint: tint,
        })
    }

    pub fn quality(&self) -> u8 {
        self.quality
    }

    /// The camera may go far out: have the ground for it.
    pub fn from_far(&mut self, world: &World) -> Result<()> {
        self.extend_far(world, usize::MAX)
    }

    /// After a zoom setting change, keep drawing full detail until every
    /// low-detail tile exists. A partially built map must never be shown.
    pub fn extend_far(&mut self, world: &World, limit: usize) -> Result<()> {
        if self.far.len() < self.tiles.len() {
            let all: Vec<usize> = (self.far.len()..self.tiles.len()).take(limit).collect();
            for data in tile_meshes(world, &self.weights, &all, crate::far::STEP) {
                self.far.push(build_tile(data, &mut self.by_name, &self.tex_dir, self.quality > 1)?);
            }
        }
        Ok(())
    }

    /// The tiles to draw now.
    fn shown(&self) -> &[Vec<Batch>] {
        if crate::far::out() && self.far.len() == self.tiles.len() { &self.far } else { &self.tiles }
    }

    /// Rebuild the terrain under samples `c0..c1`, `r0..r1` after `world` heights or
    /// materials changed there (track earthworks).
    pub fn refresh(&mut self, world: &World, (c0, c1, r0, r1): (usize, usize, usize, usize)) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            self.contacts = None;
        }
        #[cfg(target_os = "macos")]
        if let Some(rays) = &mut self.water.rays {
            rays.scene = None;
            rays.track = None;
            rays.ready = false;
        }
        // slopes change two samples around, weights two more (kernel)
        let (c0, r0, c1, r1) = (c0.saturating_sub(2), r0.saturating_sub(2), (c1 + 2).min(world.grid), (r1 + 2).min(world.grid));
        terrain_mat::update_region(world, &|c, r| world.slope(c, r), &mut self.mats, &mut self.weights, (c0, c1, r0, r1));
        let n = tiles_per_side(world.grid);
        let (c0, r0, c1, r1) = (c0.saturating_sub(3), r0.saturating_sub(3), (c1 + 3).min(world.grid), (r1 + 3).min(world.grid));
        let (rows, cols) = (r0 / TILE..=((r1 - 1) / TILE).min(n - 1), c0 / TILE..=((c1 - 1) / TILE).min(n - 1));
        let changed: Vec<usize> = rows.flat_map(|tr| cols.clone().map(move |tc| tr * n + tc)).collect();
        if !self.far.is_empty() {
            // The changed indices are in row order. Unbuilt far tiles will
            // pick up the new heights when their turn comes.
            let ready = &changed[..changed.partition_point(|&t| t < self.far.len())];
            for (&t, data) in ready.iter().zip(tile_meshes(world, &self.weights, ready, crate::far::STEP)) {
                let new = build_tile(data, &mut self.by_name, &self.tex_dir, self.quality > 1)?;
                self.replaced.put(get_time(), (std::mem::replace(&mut self.far[t], new), None));
            }
        }
        for (&t, data) in changed.iter().zip(tile_meshes(world, &self.weights, &changed, 1)) {
            let new = build_tile(data, &mut self.by_name, &self.tex_dir, self.quality > 1)?;
            let water = water_mesh(world, t);
            self.replaced.put(get_time(), (std::mem::replace(&mut self.tiles[t], new), std::mem::replace(&mut self.water.tiles[t], water)));
        }
        Ok(())
    }

    /// Once a frame: free some of the replaced tiles.
    pub fn free_replaced(&mut self) {
        self.replaced.free(get_time());
    }

    /// Nothing drawn next is in the shade.
    pub fn no_shadows(&mut self) {
        (self.ground.uniforms.shadow_matrix, self.water.uniforms.shadow_matrix) = (crate::passes::NOWHERE, crate::passes::NOWHERE);
    }

    /// Cast shadows to show from now on.
    pub fn set_shadows(&mut self, s: &crate::passes::Shadows) {
        (self.ground.uniforms.shadow_matrix, self.water.uniforms.shadow_matrix) = (s.matrix(), s.matrix());
        self.shadow = Some(s.texture().clone());
    }

    fn shade(&self) -> crate::direct::Picture {
        picture(self.shadow.as_ref().unwrap_or(&self.ground.unshaded))
    }

    /// The ground's depth alone (its colour is nothing).
    pub fn draw_depth(&self, view_proj: Mat4) {
        let frustum = Frustum::new(view_proj);
        direct::draw(|pen| {
            pen.line(&self.hide);
            pen.numbers(&view_proj);
            for m in self.shown().iter().flatten().flat_map(|b| &b.meshes).filter(|m| m.seen(&frustum)) {
                m.draw(pen);
            }
        });
    }

    /// The ground, with the current 3D camera, which stands at `eye`.
    pub fn draw_ground(&self, view_proj: Mat4, eye: Vec3) {
        self.ground(view_proj, eye, |_| true);
    }

    /// The ground where there is water: its bed.
    pub fn draw_bed(&self, view_proj: Mat4, eye: Vec3) {
        self.ground(view_proj, eye, |tile| self.water.tiles[tile].is_some());
    }

    /// The colour of deep water.
    pub fn deep(&self) -> Color {
        let [r, g, b] = self.ground.uniforms.deep;
        Color::new(r, g, b, 1.0)
    }

    fn ground(&self, view_proj: Mat4, eye: Vec3, which: impl Fn(usize) -> bool) {
        let frustum = Frustum::new(crate::frustum::culling_view(view_proj));
        let mut u = self.ground.uniforms;
        u.sun = crate::light::direction();
        u.projection = view_proj;
        u.cam = eye.to_array();
        let shade = self.shade();
        let tiles = self.shown().iter().enumerate().filter(|(k, _)| which(*k));
        let mut seen: Vec<_> = tiles.flat_map(|(_, t)| t).flat_map(|b| b.seen(&frustum)).collect();
        // those with the same textures one after another
        seen.sort_by(|a, b| a.0.images.cmp(&b.0.images));
        direct::draw(|pen| {
            pen.line(&self.ground.line);
            let mut previous: Option<&Batch> = None;
            for (b, mesh) in seen {
                if previous.is_some_and(|last| last.images == b.images && last.slots == b.slots && last.modes == b.modes) {
                    mesh.draw(pen);
                    continue;
                }
                previous = Some(b);
                let m = b.modes;
                u.modes_a = [m[0], m[1], m[2], m[3]];
                u.modes_b = [m[4], m[5]];
                u.slots = b.slots;
                pen.numbers(&u);
                // Six diffuse maps, up to three packed normals, then tint and shadow.
                let mut images = [shade; 11];
                let n = b.images.len();
                images[..n].copy_from_slice(&b.images);
                images[n..n + 2].copy_from_slice(&[self.ground.tint, shade]);
                pen.pictures(&images[..n + 2], n + 2);
                mesh.draw(pen);
            }
        });
    }

    /// Water, ground and the foam between them. What is under water is not seen through it but in
    /// the picture of its bed, unless it is the plainest.
    pub fn draw(&self, view_proj: Mat4, eye: Vec3) {
        let plain = self.quality == 0;
        if !plain {
            self.water(view_proj, eye, false);
        }
        self.draw_ground(view_proj, eye);
        if plain {
            self.water(view_proj, eye, true);
        }
        self.draw_waves(view_proj);
    }

    /// The short-range rays need dry land and buildings too. Rebuild only
    /// on geometry changes. The existing shadow map handles moving casters.
    #[cfg(target_os = "macos")]
    pub fn contact_scene<'a>(
        &mut self,
        enabled: bool,
        track: u64,
        town: Option<u32>,
        bridges: impl Iterator<Item = &'a crate::meshes::GpuModel>,
        buildings: impl FnOnce() -> Option<direct::Mesh>,
    ) -> Option<&mq::TriangleScene> {
        if !enabled || !crate::native_metal() {
            self.contacts = None;
            return None;
        }
        let key = (track, town);
        if self.contacts.as_ref().is_none_or(|r| r.key != key) {
            let houses = buildings();
            let land = self.tiles.iter().flatten().flat_map(|b| &b.meshes).map(Still::geometry);
            let buffers: Vec<_> = land
                .chain(bridges.flat_map(|b| b.bridge_meshes()))
                .chain(houses.as_ref())
                .filter_map(|m| match m {
                    direct::Mesh::Metal(mesh) => Some(mesh.triangles()),
                    _ => None,
                })
                .collect();
            // SAFETY: render thread. The build command retains the immutable
            // input buffers after the temporary city mesh is released.
            let scene = unsafe { get_internal_gl() }.quad_context.triangle_scene(&buffers);
            if scene.is_none() {
                eprintln!("Metal contact tracing unavailable, retaining shadow maps");
            }
            self.contacts = Some(ContactScene { key, scene, ready: false });
        }
        let r = self.contacts.as_mut()?;
        if !r.ready {
            if !r.scene.as_mut()?.poll()? {
                eprintln!("Metal contact scene build failed, retaining shadow maps");
                r.scene = None;
                return None;
            }
            r.ready = true;
            eprintln!("Metal contact scene ready");
        }
        r.scene.as_ref()
    }

    /// Static world geometry survives camera movement. Moving trains, trees and
    /// buildings remain in the animated planar color pass.
    #[cfg(target_os = "macos")]
    pub fn trace_water<'a>(&mut self, enabled: bool, track: u64, bridges: impl Iterator<Item = &'a crate::meshes::GpuModel>) {
        if !enabled || !crate::native_metal() {
            self.water.rays = None;
            return;
        }
        if let Some(rays) = self.water.rays.as_mut().filter(|r| r.track == Some(track)) {
            if !rays.ready
                && let Some(success) = rays.scene.as_mut().and_then(mq::TriangleScene::poll)
            {
                if success {
                    rays.ready = true;
                    eprintln!("Metal ray-traced water ready");
                } else {
                    rays.scene = None;
                    eprintln!("Metal ray tracing build failed, using planar water");
                }
            }
            return;
        }
        let mut line = self.water.rays.take().and_then(|r| r.line);
        // The same indexed buffers used for drawing already have world-space
        // float3 positions first. Restrict intersections to water-bearing tiles
        // at full detail. Distant dry land stays in the planar pass.
        let banks = self
            .tiles
            .iter()
            .zip(&self.water.tiles)
            .filter(|(_, water)| water.is_some())
            .flat_map(|(tile, _)| tile)
            .flat_map(|b| &b.meshes)
            .map(Still::geometry);
        let buffers: Vec<_> = banks
            .chain(bridges.flat_map(|b| b.bridge_meshes()))
            .filter_map(|m| match m {
                direct::Mesh::Metal(mesh) => Some(mesh.triangles()),
                _ => None,
            })
            .collect();
        // SAFETY: before the mirror pass on the render thread.
        let mut scene = unsafe { get_internal_gl() }.quad_context.triangle_scene(&buffers);
        if scene.is_some() && line.is_none() {
            let blend = BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::OneMinusValue(BlendValue::SourceAlpha));
            let images = ["RayWater", "N1", "Sky", "Plain", "Shadow", "Clouds", "Mirror", "Bed"];
            match pipeline(WATER_VS, "", PipelineParams { color_blend: Some(blend), ..solid() }, &images, &[]) {
                Ok(shader) => line = Some(shader),
                Err(e) => {
                    eprintln!("Metal water shader unavailable: {e:#}");
                    scene = None;
                }
            }
        }
        if scene.is_some() {
            eprintln!("Metal ray-traced water: {} indexed meshes", buffers.len());
        } else {
            eprintln!("Metal ray tracing unavailable, using planar water");
        }
        self.water.rays = Some(WaterRays { track: Some(track), ready: false, scene, line });
    }

    /// Whether there is water in this view.
    pub fn water_in(&self, view_proj: Mat4) -> bool {
        let frustum = Frustum::new(view_proj);
        self.water.tiles.iter().flatten().any(|m| m.mesh.seen(&frustum))
    }

    /// Only shade the part of the mirror which visible water can sample.
    pub fn reflect(&self, camera: Mat4, mirror: Mat4, side: f32, draw: impl FnOnce()) {
        #[cfg(target_vendor = "apple")]
        if crate::native_metal() {
            // A ray hit can project outside the planar wave distortion bounds.
            #[cfg(target_os = "macos")]
            if self.water.rays.as_ref().is_some_and(|r| r.ready) {
                return draw();
            }
            let visible = Frustum::new(camera);
            let patches = self.water.tiles.iter().flatten().filter(|t| t.mesh.seen(&visible)).flat_map(|t| &t.patches);
            return direct::clipped(reflection_bounds(&visible, mirror, side, self.water.slope, patches), side, draw);
        }
        let _ = (camera, mirror, side);
        draw();
    }

    /// What stands by the water, for it to mirror; None: nothing.
    pub fn set_mirror(&mut self, by: Option<&crate::mirror::Sight>) {
        self.water.mirror = by.map(|m| m.picture.clone());
        self.water.uniforms.mirror = by.map_or(crate::passes::NOWHERE, |m| m.view);
    }

    /// What is seen in it.
    pub fn set_bed(&mut self, bed: &crate::mirror::Sight) {
        self.water.bed = Some(bed.picture.clone());
    }

    /// The clouds it mirrors now.
    pub fn set_clouds(&mut self, clouds: &Texture2D, drift: Vec2) {
        self.water.clouds = Some(clouds.clone());
        self.water.uniforms.drift = drift.to_array();
    }

    /// The simple water of the map seen from above.
    pub fn draw_plain_water(&self, view_proj: Mat4) {
        self.water(view_proj, Vec3::ZERO, true);
    }

    fn water(&self, view_proj: Mat4, eye: Vec3, plain: bool) {
        let (w, frustum) = (&self.water, Frustum::new(view_proj));
        // two and a half frames a second
        let at = get_time() * 2.5;
        let frame = |k: usize| &w.frames[(at as usize + k) % w.frames.len()];
        let uniforms =
            WaterUniforms { projection: view_proj, cam: eye.to_array(), frame: at.fract() as f32, plain: f32::from(plain), ..w.uniforms };
        let or_none = |t: &Option<Texture2D>| picture(t.as_ref().unwrap_or(&self.ground.unshaded));
        let [n0, n1, sky, simple] = [frame(0), frame(1), &w.sky, &w.plain].map(picture);
        let images = [n0, n1, sky, simple, self.shade(), or_none(&w.clouds), or_none(&w.mirror), or_none(&w.bed)];
        direct::draw(|pen| {
            #[cfg(target_os = "macos")]
            let rays = w.rays.as_ref().filter(|r| r.ready && !plain && w.mirror.is_some());
            #[cfg(target_os = "macos")]
            if let Some(WaterRays { line: Some(line), scene: Some(scene), .. }) = rays {
                pen.line(line);
                if let direct::Pen::Metal(p) = pen {
                    p.bind_scene(scene);
                }
            } else {
                pen.line(&w.line);
            }
            #[cfg(not(target_os = "macos"))]
            pen.line(&w.line);
            pen.numbers(&uniforms);
            pen.pictures(&images, images.len());
            w.tiles.iter().flatten().map(|t| &t.mesh).filter(|m| m.seen(&frustum)).for_each(|m| m.draw(pen));
        });
    }

    /// Foam on the shore, after the ground.
    fn draw_waves(&self, view_proj: Mat4) {
        let Some(w) = &self.waves else { return };
        let frustum = Frustum::new(view_proj);
        let uniforms = WaveUniforms { projection: view_proj, time: get_time() as f32 };
        direct::draw(|pen| {
            pen.line(&w.line);
            pen.numbers(&uniforms);
            pen.pictures(&[picture(&w.foam)], 1);
            w.meshes.iter().filter(|m| m.seen(&frustum)).for_each(|m| m.draw(pen));
        });
    }
}

/// The terrain shaders are written for the 601 samples a side of the game's own maps; put in `grid`.
/// `side` is the light cube's, beside the tint map in one texture.
fn sized(source: &str, grid: usize, side: usize) -> String {
    source
        .replace("601.0", &format!("{grid}.0"))
        .replace("857.0", &format!("{}.0", grid + side))
        .replace("300.5", &format!("{:.1}", (grid - 1) as f32 * 0.5 + 0.5))
}

fn tiles_per_side(grid: usize) -> usize {
    (grid - 1).div_ceil(TILE)
}

/// The normal maps `a` and `b` (flat without one) as
/// one texture: red and green of each.
fn normal_pair(by_name: &mut HashMap<String, Texture2D>, tex_dir: &Folder, a: &str, b: &str) -> Texture2D {
    const SIDE: usize = 512;
    by_name
        .entry(format!("{a}|{b}"))
        .or_insert_with(|| {
            let load = |name: &str| std::fs::read(tex_dir.join(name)).ok().and_then(|b| dds::decode(&b).ok());
            let maps = [load(a), load(b)];
            let side = if maps.iter().all(Option::is_none) { 1 } else { SIDE };
            let mut px = vec![128u8; side * side * 4];
            for (k, map) in maps.iter().enumerate() {
                let Some(img) = map else { continue };
                for (i, p) in px.chunks_exact_mut(4).enumerate() {
                    let at = ((i / side) * img.height / side * img.width + (i % side) * img.width / side) * 4;
                    p[2 * k..2 * k + 2].copy_from_slice(&img.pixels[at..at + 2]);
                }
            }
            upload(side, side, &px, true, true)
        })
        .clone()
}

/// The meshes of a tile by material set.
type TileMeshes = Vec<(Vec<u8>, Vec<Mesh>)>;

/// The meshes of tiles `which`, worked out on all cores; `step` samples along a side of their squares.
fn tile_meshes(world: &World, weights: &terrain_mat::Weights, which: &[usize], step: usize) -> Vec<TileMeshes> {
    let n = tiles_per_side(world.grid);
    crate::crew::map(which, |&t| {
        let at = ((t % n) * TILE, (t / n) * TILE);
        let sets = terrain_mat::batches_region(weights, (at.0, at.0 + TILE, at.1, at.1 + TILE), step);
        sets.into_iter()
            .map(|(set, tris)| {
                let meshes = batch_meshes(world, weights, &set, &tris, at);
                (set, meshes)
            })
            .collect()
    })
}

/// A tile's meshes put on the card, with their textures.
fn build_tile(data: TileMeshes, by_name: &mut HashMap<String, Texture2D>, tex_dir: &Folder, bumps: bool) -> Result<Vec<Batch>> {
    let mut batches = Vec::new();
    for (set, meshes) in data {
        let mut textures = Vec::new();
        let mut modes = [0.0f32; 6];
        for (slot, &m) in set.iter().enumerate() {
            let name = MATERIALS[m as usize].1;
            let tex = match by_name.get(name) {
                Some(t) => t.clone(),
                None => {
                    let t = load_dds(&tex_dir.join(name), true)?;
                    by_name.insert(name.to_string(), t.clone());
                    t
                }
            };
            textures.push(tex);
            modes[slot] = terrain_mat::uv_mode(m) as f32;
        }
        let name = |slot: usize| set.get(slot).map_or("", |&m| terrain_mat::NORMALS[m as usize]);
        let slots = textures.len();
        let mut images: Vec<_> = (0..6).map(|slot| picture(textures.get(slot).unwrap_or(&textures[0]))).collect();
        if bumps {
            textures.extend((0..3).map(|k| normal_pair(by_name, tex_dir, name(2 * k), name(2 * k + 1))));
            images.extend(textures[slots..].iter().map(picture));
        }
        let meshes = meshes.iter().map(|m| Still::new(m, 0.0)).collect();
        batches.push(Batch { _textures: textures, slots: slots as f32, modes, meshes, images });
    }
    Ok(batches)
}

/// Meshes of one material set in the tile whose first sample is `at`; slot weights go in color0
/// (slots 0-3) and uv (4-5).
fn batch_meshes(world: &World, w: &terrain_mat::Weights, set: &[u8], tris: &[[usize; 3]], at: (usize, usize)) -> Vec<Mesh> {
    const NONE: u16 = u16::MAX;
    let mut meshes = Vec::new();
    // the vertex of each sample of the tile
    let mut slot_of = vec![NONE; (TILE + 1) * (TILE + 1)];
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for t in tris {
        if vertices.len() + 3 > MAX_VERTICES || indices.len() + 3 > MAX_INDICES {
            meshes.push(Mesh { vertices: std::mem::take(&mut vertices), indices: std::mem::take(&mut indices), texture: None });
            slot_of.fill(NONE);
        }
        for &i in t {
            let (c, r) = (i % world.grid, i / world.grid);
            let slot = &mut slot_of[(r - at.1) * (TILE + 1) + c - at.0];
            if *slot == NONE {
                let mut ws = [0u8; 6];
                for (k, &m) in set.iter().enumerate() {
                    ws[k] = w.get(i, m);
                }
                let p = world.grid_to_world([c as f32, r as f32]);
                vertices.push(Vertex {
                    position: vec3(p[0], p[1], world.heights[i]),
                    uv: vec2(ws[4] as f32 / 255.0, ws[5] as f32 / 255.0),
                    color: [ws[0], ws[1], ws[2], ws[3]],
                    normal: Vec3::from(world.slope(c, r)).extend(0.0),
                });
                *slot = (vertices.len() - 1) as u16;
            }
            indices.push(*slot);
        }
    }
    if !indices.is_empty() {
        meshes.push(Mesh { vertices, indices, texture: None });
    }
    meshes
}

fn water_vertex(pos: Vec3, depth: f32) -> Vertex {
    Vertex { position: pos, uv: Vec2::ZERO, color: [255; 4], normal: Vec3::Z.extend(depth) }
}

/// The water of a tile of the terrain, all of it as high as that of its first sample: every triangle
/// that has a corner it reaches.
fn water_mesh(world: &World, tile: usize) -> Option<WaterTile> {
    #[cfg(target_vendor = "apple")]
    let mut patches = vec![[Vec4::INFINITY, Vec4::NEG_INFINITY]; (TILE / 4).pow(2)];
    let n = tiles_per_side(world.grid);
    let (c0, r0) = (tile % n * TILE, tile / n * TILE);
    let level = world.water_level(c0, r0);
    let side = TILE + 1;
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    let mut slot = vec![u16::MAX; side * side];
    for r in r0..r0 + TILE {
        for c in c0..c0 + TILE {
            let corners = [(c, r), (c + 1, r), (c, r + 1), (c + 1, r + 1)];
            let ground = corners.map(|(c, r)| world.heights[world.index(c, r)]);
            #[cfg(target_vendor = "apple")]
            let patch = (r - r0) / 4 * (TILE / 4) + (c - c0) / 4;
            for k in [[0, 1, 2], [1, 3, 2]].into_iter().filter(|t| t.iter().any(|&k| ground[k] <= level)).flatten() {
                let (c, r) = corners[k];
                let s = &mut slot[(r - r0) * side + (c - c0)];
                if *s == u16::MAX {
                    *s = vertices.len() as u16;
                    let p = world.grid_to_world([c as f32, r as f32]);
                    vertices.push(water_vertex(vec3(p[0], p[1], level), level - ground[k]));
                }
                #[cfg(target_vendor = "apple")]
                if crate::native_metal() {
                    let bounds = &mut patches[patch];
                    let v = &vertices[*s as usize];
                    let p = v.position.extend(v.normal.w);
                    bounds[0] = bounds[0].min(p);
                    bounds[1] = bounds[1].max(p);
                }
                indices.push(*s);
            }
        }
    }
    if indices.is_empty() {
        return None;
    }
    #[cfg(target_vendor = "apple")]
    patches.retain(|p| p[0].x <= p[1].x);
    Some(WaterTile {
        mesh: Still::new(&Mesh { vertices, indices, texture: None }, 0.0),
        #[cfg(target_vendor = "apple")]
        patches,
    })
}

/// An upper bound on |normal.xy| / normal.z for any filtered water
/// sample. Include one byte of rounding per mip level. A non-positive
/// z falls back to the full unit-normal bound, including for modded maps.
#[cfg(any(target_vendor = "apple", test))]
fn wave_slope(image: &dds::Rgba) -> f32 {
    let pad = image.width.max(image.height).ilog2() as f32 + 1.;
    image.pixels.as_chunks::<4>().0.iter().fold(0.0f32, |max, p| {
        let xy = (p[0] as f32 - 127.5).abs().max((p[1] as f32 - 127.5).abs());
        let z = (p[2] as f32 - 127.5 - pad).max(0.);
        max.max((xy + pad) / z)
    })
}

/// Bounds in bottom-left texture pixels, including bilinear filtering.
/// water.metal shifts by 0.35 * normal.xy * sqrt(depth). Bound each
/// component using the deepest vertex in the patch and a unit normal.
#[cfg(any(target_vendor = "apple", test))]
fn reflection_bounds<'a>(
    visible: &Frustum,
    mirror: Mat4,
    side: f32,
    slope: f32,
    patches: impl Iterator<Item = &'a [Vec4; 2]>,
) -> Option<[i32; 4]> {
    let (mut lo, mut hi) = (Vec2::ONE, Vec2::ZERO);
    for &[a, b] in patches {
        if !visible.sees_aligned(a.truncate(), b.truncate()) {
            continue;
        }
        let depth = (b.w / 550.).clamp(0., 1.);
        // The shader scales z up in shallow water before normalizing.
        let margin = 0.35 * depth.sqrt() * (slope / (4. - 3. * depth)).min(1.);
        for x in [a.x, b.x] {
            for y in [a.y, b.y] {
                let p = mirror * vec4(x, y, a.z, 1.);
                if p.w <= 0. {
                    return None;
                }
                let uv = p.truncate().truncate() * (0.5 / p.w) + 0.5;
                lo = lo.min(uv - margin);
                hi = hi.max(uv + margin);
            }
        }
    }
    let min = ((lo * side).floor() - 1.).max(Vec2::ZERO).as_ivec2();
    let max = ((hi * side).ceil() + 1.).min(Vec2::splat(side)).as_ivec2();
    let size = max - min;
    (size.min_element() > 0).then_some([min.x, min.y, size.x, size.y])
}

#[test]
fn wave_bounds_allow_flat_and_inverted_modded_normals() {
    let mut image = dds::Rgba { width: 1, height: 1, pixels: vec![128, 128, 255, 255] };
    assert!(wave_slope(&image) < 0.02);
    image.pixels[2] = 0;
    assert!(wave_slope(&image).is_infinite());
}

#[test]
fn reflections_cover_waves_and_filtering_at_the_edges() {
    let view = Frustum::new(Mat4::IDENTITY);
    let patch = [vec4(0.5, -0.5, 0., 0.), vec4(1., 0., 0., 0.)];
    let far = [vec4(-3., 0., 0., 0.), vec4(-2., 1., 0., 0.)];
    let clip = |p: [Vec4; 2], m| reflection_bounds(&view, m, 100., f32::INFINITY, [p, far].iter());
    assert_eq!(clip(patch, Mat4::IDENTITY), Some([74, 24, 26, 27]));
    let [x, y, w, h] = clip([patch[0], patch[1] + Vec4::W * 550.], Mat4::IDENTITY).unwrap();
    assert!(x <= 39 && x + w == 100 && y == 0 && h >= 86);
    assert_eq!(clip(patch, Mat4::ZERO), None);
}

/// Terrain hit of a ray (origin, normalised direction) by marching and bisection; none past the land
/// that is drawn.
pub fn pick_ground(world: &World, origin: Vec3, dir: Vec3) -> Option<Vec3> {
    let above = |p: Vec3| p.z - world.height_at([p.x, p.y]);
    let mut t = 0.0;
    let step = 48.0;
    let mut prev = origin;
    if above(prev) < 0.0 {
        return None;
    }
    for _ in 0..4000 {
        t += step;
        let p = origin + dir * t;
        if above(p) < 0.0 {
            let (mut a, mut b) = (t - step, t);
            for _ in 0..24 {
                let m = (a + b) * 0.5;
                if above(origin + dir * m) < 0.0 {
                    b = m;
                } else {
                    a = m;
                }
            }
            let hit = origin + dir * b;
            let land = hit.x.abs().max(hit.y.abs()) <= world.grid_to_world([0.0, -50.0])[1];
            return land.then(|| vec3(hit.x, hit.y, world.height_at([hit.x, hit.y])));
        }
        if p.z < -1000.0 {
            break;
        }
        prev = p;
    }
    let _ = prev;
    None
}

/// Foam strips along the shore as the original lays them (with our own seed): one per shore
/// sample, facing up the slope; large where the water is open, small and faint on rivers (only
/// at the best Shader Quality).
fn wave_meshes(world: &World, small: bool) -> Vec<Mesh> {
    const CELL: f32 = 64.0;
    let mut rng = 1u32;
    let mut random = move || {
        rng = rng.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        (rng >> 16 & 0x7FFF) as f32 / 32768.0
    };
    let shore: Vec<bool> = (0..world.grid * world.grid)
        .map(|i| {
            let (c, r) = (i % world.grid, i / world.grid);
            (1..world.grid - 1).contains(&c)
                && (1..world.grid - 1).contains(&r)
                && world.flooded(c, r)
                && (0..9).any(|k| !world.flooded(c + k % 3 - 1, r + k / 3 - 1))
        })
        .collect();
    // where the ground crosses `level` within `reach` of `p` along `dir`, else the end
    let crossing = |p: Vec2, dir: Vec2, level: f32, reach: f32, steps: usize| {
        let (mut at, mut h) = (p, world.height_at(p.to_array()));
        for _ in 0..steps {
            let next = at + dir * (reach / steps as f32);
            let z = world.height_at(next.to_array());
            let t = (level - h) / (z - h);
            if (0.0..=1.0).contains(&t) {
                return at.lerp(next, t);
            }
            (at, h) = (next, z);
        }
        at
    };
    let (mut vertices, mut indices, mut out) = (Vec::new(), Vec::new(), Vec::new());
    for r in 1..world.grid - 1 {
        for c in 1..world.grid - 1 {
            if !shore[world.index(c, r)] {
                continue;
            }
            let near = (0..9).filter(|k| shore[world.index(c + k % 3 - 1, r + k / 3 - 1)]).count();
            let straight = [0.75, 0.9, 0.95, 1.0, 0.9, 0.75, 0.75, 0.75, 0.75, 0.75][near];
            let n = Vec3::from(world.slope(c, r));
            let dir = vec2(-n.x, -n.y).normalize_or_zero();
            if dir == Vec2::ZERO {
                continue;
            }
            let p = Vec2::from(world.grid_to_world([c as f32, r as f32]));
            let level = world.water_level(c, r);
            let land = crossing(p, dir, level, 2.0 * CELL, 5);
            let open = crossing(p, -dir, level, 30.0 * CELL, 10).distance(land) >= 25.0 * CELL;
            if !open && !small {
                continue;
            }
            let size = straight * CELL * n.z * if open { 2.0 * (random() + 0.5) } else { 0.3 * (1.0 + random()) };
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
            let color = [
                byte(random()),
                byte(size * 0.01),
                byte(0.5 + 0.5 * random()),
                byte(world.scenery_visibility(land.to_array()) * if open { 1.0 } else { 0.35 }),
            ];
            let first = vertices.len() as u16;
            for uv in [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]] {
                vertices.push(Vertex { position: land.extend(level + 2.0), uv: uv.into(), color, normal: dir.extend(0.0).extend(0.0) });
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
            if vertices.len() >= 800 {
                out.push(Mesh { vertices: std::mem::take(&mut vertices), indices: std::mem::take(&mut indices), texture: None });
            }
        }
    }
    out.push(Mesh { vertices, indices, texture: None });
    out
}

#[cfg(test)]
mod tests {
    use super::Retired;

    /// A track planned from corner to corner while the mouse moves on for a minute.
    #[test]
    fn replaced_tiles_do_not_pile_up() {
        for fps in [6, 10, 30, 60] {
            let mut old = Retired(Default::default());
            let mut most = 0;
            for frame in 0..60 * fps {
                let now = f64::from(frame) / f64::from(fps);
                old.free(now);
                if frame % (fps / 10).max(1) == 0 {
                    (0..100).for_each(|tile| old.put(now, tile));
                }
                most = most.max(old.0.len());
            }
            assert!(most <= 800, "{most} tiles wait at {fps} frames a second");
            // the mouse stands still, or the tool was put away
            (0..5 * fps).for_each(|frame| old.free(60.0 + f64::from(frame) / f64::from(fps)));
            assert!(old.0.is_empty(), "{} tiles left at {fps} frames a second", old.0.len());
        }
    }

    #[test]
    fn a_tile_waits_until_the_card_is_done_with_it() {
        let mut old = Retired(Default::default());
        old.put(1.0, ());
        old.free(1.2);
        assert_eq!(old.0.len(), 1);
        old.free(1.25);
        assert!(old.0.is_empty());
    }
}
