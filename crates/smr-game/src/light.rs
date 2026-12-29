//! The original's lighting (`City.fx`, `NormalMap.fx`, `TerrainShader2.fx`): light comes from a
//! cube map the scenario names (`szCubeLightTexture`), looked up by the normal. Cubes are kept
//! as octahedral 2D textures, since materials here take only those.

use anyhow::{Context, Result, ensure};
use std::path::Path;

/// Towards the sun, turned by 210 and -56 degrees: the game tells it
/// every shader each frame, whatever their files say.
pub const SUN: [f32; 3] = [0.484_275, -0.279_596, 0.829_038];
// The map render and its shadow, cloud and reflection passes share one
// direction. Restore the original for portraits and interior scenes.
thread_local!(static DIRECTION: std::cell::Cell<[f32;3]> = const { std::cell::Cell::new(SUN) });
pub fn direction() -> [f32; 3] {
    DIRECTION.get()
}
pub fn set_direction(sun: [f32; 3]) {
    DIRECTION.set(sun);
}

/// The light all around that parts without maps have besides the sun's.
pub const AROUND: f32 = 35.0 / 255.0;

/// Side of the octahedral textures.
pub const SIDE: usize = 256;

/// Start of a vertex shader written with the old names (`attribute`, `varying`), and of a fragment
/// shader (`varying`, `texture2D`), which writes `frag`.
pub const VS_HEAD: &str = "#version 150\n#define attribute in\n#define varying out\nprecision highp float;\n";
pub const FS_HEAD: &str = "#version 150\nprecision highp float;\n#define varying in\n#define texture2D texture\nout vec4 frag;\n";

/// `lin(c)`: a colour as the graphics card reads it from an sRGB texture (within 0.003 of the
/// standard's curve). The shaders end with sqrt(), so what they draw is a little darker than
/// the textures: the floor of the roundhouse comes out right to 1 in 255 this way, a
/// sixth too light with plain squares.
pub const GLSL_LINEAR: &str = r#"
vec3 lin(vec3 c) { return c * (c * (c * 0.305306011 + 0.682171111) + 0.012522878); }
"#;

/// `octa(n)`: where direction `n` (any length) lies in such a texture.
pub const GLSL_OCTA: &str = r#"
vec2 octa(vec3 n) {
    n /= abs(n.x) + abs(n.y) + abs(n.z) + 1e-6;
    vec2 p = n.xy;
    if (n.z < 0.0) p = (1.0 - abs(n.yx)) * vec2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    return p * (255.0 / 512.0) + 0.5;
}
"#;

/// `shade(base, paint, n, at, uv, gain, lit)`: RRT_NormalMap_Spec_Env_CubeLight_PS_20, CityPS20 or
/// Track_PS20. `paint` colours what the alpha of the normal map leaves to it (`f3PlayerColor`).
/// `gain` = light and reflection factors, and the power of the shine: that of track (32) does not
/// depend on the light. `lit` is what shadows leave of the light. The textures of colours are sRGB;
/// sqrt() of the result goes to the screen.
pub const GLSL_SHADE: &str = r#"
uniform sampler2D NormalMap;
uniform sampler2D SpecMask;
uniform sampler2D EnvMask;
uniform sampler2D EnvMap;
uniform sampler2D Cube;
uniform vec3 cam;
vec3 bumped(vec3 n, vec3 at, vec2 uv, vec3 m) {
    vec3 dp1 = dFdx(at); vec3 dp2 = dFdy(at);
    vec2 d1 = dFdx(uv); vec2 d2 = dFdy(uv);
    vec3 p2 = cross(dp2, n); vec3 p1 = cross(n, dp1);
    vec3 t = p2 * d1.x + p1 * d2.x;
    vec3 b = p2 * d1.y + p1 * d2.y;
    float s = max(dot(t, t), dot(b, b));
    if (s < 1e-20) return n;
    s = inversesqrt(s);
    return normalize(t * s * m.x + b * s * m.y + n * m.z);
}
vec3 shade(vec3 base, vec3 paint, vec3 n, vec3 at, vec2 uv, vec3 gain, vec3 lit) {
    vec4 m = texture2D(NormalMap, uv);
    n = bumped(n, at, uv, m.rgb * 2.0 - 1.0);
    vec3 v = normalize(cam - at);
    vec3 l = texture2D(Cube, octa(n + vec3(0.0, 0.0, 0.5))).rgb;
    vec3 d = lin(l) * gain.x;
    vec3 sm = texture2D(SpecMask, uv).rgb;
    vec3 em = texture2D(EnvMask, uv).rgb;
    float s = pow(max(dot(n, (v + n) * 0.5), 0.0), gain.z);
    vec3 spec = (gain.z > 20.0 ? vec3(s) : clamp(s * d, 0.0, 1.0)) * lin(sm);
    // the more the direction changes from pixel to pixel, the smaller picture is read, as a
    // graphics card does with a cube map (across the folds of ours it cannot tell by itself)
    vec3 r = reflect(-v, n);
    float turn = max(length(dFdx(r)), length(dFdy(r)));
    vec4 e = textureLod(EnvMap, octa(r), max(log2(turn * 128.0 + 1e-6), 0.0));
    vec3 env = gain.y * lin(e.rgb) * lin(em) * e.a;
    return d * lin(base) * mix(paint, vec3(1.0), m.a) * lit + spec + env;
}
"#;

/// A direction's face and texel centre coordinates (0..1) in a D3D cube map.
fn face_uv(d: [f32; 3]) -> (usize, f32, f32) {
    let [x, y, z] = d;
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    let (f, s, t, m) = if ax >= ay && ax >= az {
        if x > 0.0 { (0, -z, -y, ax) } else { (1, z, -y, ax) }
    } else if ay >= az {
        if y > 0.0 { (2, x, z, ay) } else { (3, x, -z, ay) }
    } else if z > 0.0 {
        (4, x, -y, az)
    } else {
        (5, -x, -y, az)
    };
    (f, (s / m + 1.0) * 0.5, (t / m + 1.0) * 0.5)
}

/// Direction of octahedral coordinates in -1..1.
fn octa_dir(p: [f32; 2]) -> [f32; 3] {
    let z = 1.0 - p[0].abs() - p[1].abs();
    if z >= 0.0 {
        [p[0], p[1], z]
    } else {
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        [(1.0 - p[1].abs()) * sign(p[0]), (1.0 - p[0].abs()) * sign(p[1]), z]
    }
}

/// The cube map of `path` as `SIDE` x `SIDE` octahedral RGBA.
pub fn octahedral(path: &Path) -> Result<Vec<u8>> {
    unfold(&std::fs::read(path).with_context(|| path.display().to_string())?).with_context(|| path.display().to_string())
}

/// The same of a cube map's DDS file already read.
pub fn unfold(bytes: &[u8]) -> Result<Vec<u8>> {
    let faces = crate::dds::decode_faces(bytes)?;
    ensure!(faces.len() == 6, "not a cube map");
    let mut out = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let c = |v: usize| v as f32 / (SIDE - 1) as f32 * 2.0 - 1.0;
            let (f, u, v) = face_uv(octa_dir([c(x), c(y)]));
            let img = &faces[f];
            let (fx, fy) = (u * img.width as f32 - 0.5, v * img.height as f32 - 0.5);
            let at = |x: f32, y: f32, k: usize| {
                let (x, y) = (x.clamp(0.0, (img.width - 1) as f32) as usize, y.clamp(0.0, (img.height - 1) as f32) as usize);
                img.pixels[(y * img.width + x) * 4 + k] as f32
            };
            let (x0, y0) = (fx.floor(), fy.floor());
            let (a, b) = (fx - x0, fy - y0);
            for k in 0..4 {
                let top = at(x0, y0, k) * (1.0 - a) + at(x0 + 1.0, y0, k) * a;
                let low = at(x0, y0 + 1.0, k) * (1.0 - a) + at(x0 + 1.0, y0 + 1.0, k) * a;
                out.push((top * (1.0 - b) + low * b).round() as u8);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the original game"]
    fn cube_light_is_bright_towards_the_sun() {
        let dir = crate::world::install_dir().join("Assets/SharedMaps");
        if !dir.exists() {
            return;
        }
        for name in ["RRT_Cube_Light_map_128.dds", "RRT_Cube_Light_map_128_SW.dds"] {
            let px = octahedral(&dir.join(name)).unwrap();
            let lum = |d: [f32; 3]| {
                let s = d[0].abs() + d[1].abs() + d[2].abs();
                let at = |v: f32| ((v / s + 1.0) * 0.5 * (SIDE - 1) as f32).round() as usize;
                let i = (at(d[1]) * SIDE + at(d[0])) * 4;
                px[i] as u32 + px[i + 1] as u32 + px[i + 2] as u32
            };
            assert!(lum(SUN) > 700, "{name}: {}", lum(SUN));
            assert!(lum([-1.0, 1.0, 0.1]) < 300, "{name}: {}", lum([-1.0, 1.0, 0.1]));
        }
        assert_eq!(face_uv([0.0, 0.0, 1.0]), (4, 0.5, 0.5));
    }
}
