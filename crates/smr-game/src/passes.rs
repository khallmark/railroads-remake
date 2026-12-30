//! The pictures drawn before the frame itself: cast shadows as seen from the sun.

use crate::clouds::Clouds;
use crate::direct::Paint;
use crate::light::direction;
use anyhow::Result;
use macroquad::miniquad::{PipelineParams, TextureWrap};
use macroquad::prelude::*;
use std::path::Path;

/// Height of the water's surface (WATER_HEIGHT 48.8 · 12).
pub const WATER_LEVEL: f32 = 585.6;

/// A view given by its matrix, drawn into a texture.
pub(crate) struct Pass<'a> {
    pub view_proj: Mat4,
    pub to: &'a RenderTarget,
    pub depth: bool,
}

impl Camera for Pass<'_> {
    fn matrix(&self) -> Mat4 {
        self.view_proj
    }
    fn depth_enabled(&self) -> bool {
        self.depth
    }
    fn render_pass(&self) -> Option<RenderPass> {
        Some(self.to.render_pass.clone())
    }
    fn viewport(&self) -> Option<(i32, i32, i32, i32)> {
        None
    }
}

/// Keep transient depth on the GPU tile. Only call after flushing the last
/// draw of a colour-only result that clears depth on every redraw.
pub(crate) fn discard_depth(to: &RenderTarget) {
    if crate::native_metal() {
        // SAFETY: on the render thread, after set_default_camera flushed the pass.
        unsafe { get_internal_gl() }.quad_context.discard_render_pass_depth(to.render_pass.raw_miniquad_id());
    }
}

/// Draw `what` into `to`, cleared to nothing (alpha 0).
pub fn into(to: &RenderTarget, view_proj: Mat4, what: impl FnOnce()) {
    set_camera(&Pass { view_proj, to, depth: true });
    clear_background(Color::new(0.0, 0.0, 0.0, 0.0));
    what();
    set_default_camera();
}

/// Draw `what`, from -1 to 1 across the picture, over what there is in `to`.
fn onto(to: &RenderTarget, what: impl FnOnce()) {
    set_camera(&Pass { view_proj: Mat4::IDENTITY, to, depth: false });
    what();
    set_default_camera();
}

/// A shadow matrix that puts every place beyond the picture of the shadows.
pub const NOWHERE: Mat4 = Mat4::from_cols(Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::new(9.0, 9.0, 0.0, 1.0));

/// The land as seen from straight above, `half` from the middle to each edge, north up, its rows
/// running upwards.
pub fn ground_picture(side: u32, half: f32, what: impl FnOnce(Mat4, Vec3)) -> RenderTarget {
    let to = target(side, true);
    ground_square(&to, [0, 0], 1, half, what);
    to
}

/// Square `at` of that picture cut into `cut` by `cut`.
fn ground_square(to: &RenderTarget, at: [usize; 2], cut: usize, half: f32, what: impl FnOnce(Mat4, Vec3)) {
    let eye = vec3(0.0, 0.0, 20_000.0);
    let [[west, east], [south, north]] = at.map(|k| [k, k + 1].map(|k| half * (2.0 * k as f32 / cut as f32 - 1.0)));
    let view = Mat4::orthographic_rh_gl(west, east, south, north, 10.0, 30_000.0) * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
    into(to, view, || what(view, eye));
}

/// A picture of the map that is drawn anew square by square, one a frame: all of it at once
/// would hold up the game every time something is built.
pub struct Mosaic {
    pub picture: RenderTarget,
    square: RenderTarget,
    /// From the middle of the map to its edges.
    half: f32,
    /// Squares still to be drawn.
    left: usize,
}

impl Mosaic {
    const CUT: usize = 4;

    pub fn new(side: u32, half: f32, what: impl FnOnce(Mat4, Vec3)) -> Self {
        Self { picture: ground_picture(side, half, what), square: target(side / Self::CUT as u32, true), half, left: 0 }
    }

    /// Begin again with the first square.
    pub fn renew(&mut self) {
        self.left = Self::CUT * Self::CUT;
    }

    pub fn whole(&self) -> bool {
        self.left == 0
    }

    /// Draw the next square.
    pub fn go(&mut self, what: impl FnOnce(Mat4, Vec3)) {
        self.left -= 1;
        let at = [self.left % Self::CUT, self.left / Self::CUT];
        ground_square(&self.square, at, Self::CUT, self.half, what);
        let [x, y] = at.map(|k| [k, k + 1].map(|k| 2.0 * k as f32 / Self::CUT as f32 - 1.0));
        let corner = |i: usize, j: usize| Vertex::new(x[i], y[j], 0.0, i as f32, j as f32, WHITE);
        let quad = Mesh {
            vertices: vec![corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)],
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: Some(self.square.texture.clone()),
        };
        onto(&self.picture, || draw_mesh(&quad));
    }
}

/// A picture to draw a scene into, with 24 bits of depth. The 16 of macroquad's are too few for what
/// is painted on an engine: it lies a quarter of a unit over the body.
pub fn scene_picture(w: u32, h: u32, samples: i32) -> RenderTarget {
    use macroquad::miniquad::{RawId, gl::*};
    const GL_TEXTURE_BINDING_2D: u32 = 0x8069;
    let samples = if crate::native_metal() { 1 } else { samples.max(1) };
    let to = render_target_ex(w, h, RenderTargetParams { depth: true, sample_count: samples });
    if crate::native_metal() {
        return to;
    }
    let (w, h) = (w as i32, h as i32);
    let depth = to.render_pass.depth_texture.as_ref().map(Texture2D::raw_miniquad_id);
    // SAFETY: render thread; nothing is in the depth buffer yet. With samples it was made last and is
    // still bound
    unsafe {
        if samples > 1 {
            glRenderbufferStorageMultisample(GL_RENDERBUFFER, samples, GL_DEPTH_COMPONENT24, w, h);
        } else if let Some(RawId::OpenGl(id)) = depth.map(|d| get_internal_gl().quad_context.texture_raw_id(d)) {
            let mut bound = 0;
            glGetIntegerv(GL_TEXTURE_BINDING_2D, &mut bound);
            glBindTexture(GL_TEXTURE_2D, id);
            glTexImage2D(GL_TEXTURE_2D, 0, GL_DEPTH_COMPONENT24 as i32, w, h, 0, GL_DEPTH_COMPONENT, GL_UNSIGNED_INT, std::ptr::null());
            glBindTexture(GL_TEXTURE_2D, bound as u32);
        }
    }
    to
}

fn target(side: u32, depth: bool) -> RenderTarget {
    let t = render_target_ex(side, side, RenderTargetParams { depth, ..Default::default() });
    t.texture.set_filter(FilterMode::Linear);
    t
}

/// `shadow_at(p)`: the shadow's colour factor and, in alpha, the blue it adds.
pub const GLSL_SHADOW: &str = r#"
uniform mat4 shadow_matrix;
vec2 shadow_uv(vec3 p) { return (shadow_matrix * vec4(p, 1.0)).xy * 0.5 + 0.5; }
"#;

const QUAD_VS: &str = r#"#version 150
#define attribute in
#define varying out
attribute vec3 position;
attribute vec2 texcoord;
varying vec2 uv;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * Model * vec4(position, 1.0);
    uv = texcoord;
}
"#;

/// `ShadowMap.fx` ShadowMapPS14: both pictures of casters blurred, faded out at the edges by a
/// mask. The original draws the clouds over the moving casters, mixing alpha like a colour.
const SHADOW_FS: &str = r#"
varying vec2 uv;
uniform sampler2D Still;
uniform sampler2D Moving;
uniform sampler2D Mask;
uniform sampler2D Clouds;
uniform vec3 cloud_u;
uniform vec3 cloud_v;
uniform vec3 still_at;
float covered(sampler2D t, vec2 at) {
    // the original reads half a pixel around a pixel's corner: four whole pixels, here all at once
    float h = 0.5 / float(textureSize(t, 0).x);
    return texture2D(t, at + vec2(-h, h)).a;
}
void main() {
    vec3 p = vec3(uv * 2.0 - 1.0, 1.0);
    float cloud = texture2D(Clouds, vec2(dot(cloud_u, p), dot(cloud_v, p))).a;
    float moving = mix(covered(Moving, uv), cloud, cloud);
    float lit = 1.0 - clamp(covered(Still, still_at.xy + uv * still_at.z) + moving, 0.0, 1.0) * 0.55;
    vec3 s = clamp(vec3(lit) + 0.55 * texture2D(Mask, uv).rgb, 0.0, 1.0);
    frag = vec4(pow(s, vec3(1.5, 1.5, 1.0)), 0.05 * (1.0 - s.r));
}
"#;

/// `ShadowMap.fx` RoundhouseShadowShader over ShadowBlurShader: 0.55 of the light is gone where the
/// blurred picture of the casters is full, less and less towards the picture's edges.
const HALL_FS: &str = r#"
varying vec2 uv;
uniform sampler2D Casters;
uniform sampler2D Mask;
void main() {
    float s = 0.0;
    for (int i = 0; i < 4; i++) for (int j = 0; j < 4; j++)
        s += texture2D(Casters, uv + (vec2(float(i), float(j)) - 1.5) / 1024.0).a;
    frag = vec4(vec3(clamp(1.0 - 0.55 * s / 16.0 + 0.55 * texture2D(Mask, uv).r, 0.0, 1.0)), 1.0);
}
"#;

/// The shadows of the engines in the roundhouse, as its lamp sees them.
pub struct HallShadows {
    casters: RenderTarget,
    out: RenderTarget,
    blend: Paint,
    _mask: Texture2D,
}

impl HallShadows {
    pub fn new(install: &Path) -> Result<Self> {
        let fs = [crate::light::FS_HEAD, HALL_FS].concat();
        let blend = blender(&fs, &[], &["Casters", "Mask"])?;
        let mask = mask(install)?;
        let [casters, out] = [true, false].map(|depth| target(1024, depth));
        blend.set_texture("Casters", casters.texture.clone());
        blend.set_texture("Mask", mask.clone());
        Ok(Self { casters, out, blend, _mask: mask })
    }

    /// What is left of the light, to be drawn from `view` by `casters`.
    pub fn update(&self, view: Mat4, casters: impl FnOnce()) {
        into(&self.casters, view, casters);
        discard_depth(&self.casters);
        into(&self.out, Mat4::IDENTITY, || fill(&self.blend));
        discard_depth(&self.out);
    }

    pub fn texture(&self) -> &Texture2D {
        &self.out.texture
    }
}

/// How shadows fade at the edges of their picture.
fn mask(install: &Path) -> Result<Texture2D> {
    crate::scene3d::load_dds(&crate::files::file(install, "Assets/Terrain/Shaders/ShadowMask.dds"), false)
}

/// What works a picture out of others.
fn blender(fragment: &str, vectors: &[&str], textures: &[&str]) -> Result<Paint> {
    let uniforms = vectors.iter().map(|name| UniformDesc::new(name, UniformType::Float3)).collect();
    let textures = textures.iter().map(|t| t.to_string()).collect();
    Paint::new(QUAD_VS, fragment, MaterialParams { pipeline_params: PipelineParams::default(), uniforms, textures })
}

/// Fill the picture with it.
fn fill(blend: &Material) {
    gl_use_material(blend);
    let corner = |x: f32, y: f32| Vertex::new(x, y, 0.0, (x + 1.0) * 0.5, (y + 1.0) * 0.5, WHITE);
    draw_mesh(&Mesh {
        vertices: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)],
        indices: vec![0, 1, 2, 0, 2, 3],
        texture: None,
    });
    gl_use_default_material();
}

/// The sun's view of a square `2 * half` wide around `centre`.
fn sun_view(centre: Vec3, half: f32) -> Mat4 {
    // (a wide one takes in ground far nearer to the sun and farther from it than its middle)
    let out = (half * 0.8).max(10_000.0);
    let eye = centre + Vec3::from(direction()) * out;
    Mat4::orthographic_rh_gl(-half, half, -half, half, 200.0, out * 2.0) * Mat4::look_at_rh(eye, centre, Vec3::Z)
}

/// Direct3D 9 draws half a pixel lower and further right than it reads textures. With what
/// `covered` does, the original's shadows lie a pixel of their picture closer to the sun.
fn as_drawn(view: Mat4, wide: i32) -> Mat4 {
    Mat4::from_translation(vec3(1.0, -1.0, 0.0) / wide as f32) * view
}

/// Squares of what stands still along the picture of the shadows, and along the one they are kept in.
const ACROSS: i32 = 4;
const ROUND: i32 = 6;

/// What the sun sees, cut into squares that stay where they are while the view moves over them.
#[derive(Clone, Copy)]
struct Grid {
    /// The middle of the shadows' picture that begins with the square (0, 0), and half its width.
    centre: Vec3,
    half: f32,
    /// Pixels along a square.
    square: i32,
}

impl Grid {
    fn pixel(&self) -> f32 {
        self.half * 2.0 / (self.square * ACROSS) as f32
    }

    /// To the right and up as the sun sees them.
    fn sides() -> [Vec3; 2] {
        let right = Vec3::Z.cross(direction().into()).normalize();
        [right, Vec3::from(direction()).cross(right)]
    }

    /// The pixel the shadows' picture begins at when `centre` is in its middle.
    fn corner(&self, centre: Vec3) -> IVec2 {
        let d = Self::sides().map(|s| s.dot(centre - self.centre) / self.pixel());
        Vec2::from(d).round().as_ivec2()
    }

    /// The sun's view of `wide` pixels both ways from `at` on.
    fn view(&self, at: IVec2, wide: i32) -> Mat4 {
        let ([right, up], sun) = (Self::sides(), Vec3::from(direction()));
        let d = (at.as_vec2() + (wide - self.square * ACROSS) as f32 * 0.5) * self.pixel();
        // moved along the ground
        let middle = self.centre + right * d.x + (up - sun * (up.z / sun.z)) * d.y;
        sun_view(middle, wide as f32 * 0.5 * self.pixel())
    }

    /// The first and the last of the squares under the shadows' picture that begins at `corner`.
    fn under(&self, corner: IVec2) -> [IVec2; 2] {
        [corner, corner + self.square * ACROSS - 1].map(|c| c.div_euclid(IVec2::splat(self.square)))
    }
}

/// What stands still, from one distance of the camera. Its picture starts over at its edges: a view
/// that moves on needs only the squares it comes to. (The original draws all of it anew every 400
/// units, the original: a jerk each time.)
struct Still {
    grid: Grid,
    picture: RenderTarget,
    /// The square in each part of the picture and the state of the world it shows.
    squares: [Option<(IVec2, u64)>; (ROUND * ROUND) as usize],
}

impl Still {
    fn new(side: i32) -> Self {
        let square = side / ACROSS;
        let picture = target((square * ROUND) as u32, true);
        // SAFETY: render thread.
        let ctx = unsafe { get_internal_gl() }.quad_context;
        ctx.texture_set_wrap(picture.texture.raw_miniquad_id(), TextureWrap::Repeat, TextureWrap::Repeat);
        Self { grid: Grid { centre: Vec3::ZERO, half: 1.0, square }, picture, squares: [None; (ROUND * ROUND) as usize] }
    }

    fn begin(&mut self, centre: Vec3, half: f32) {
        (self.grid.centre, self.grid.half) = (centre, half);
        self.squares.fill(None);
    }

    fn part(at: IVec2) -> usize {
        let p = at.rem_euclid(IVec2::splat(ROUND));
        (p.y * ROUND + p.x) as usize
    }

    /// Those from `first` to `last` that are not there or do not show `state`, the middle ones first.
    fn lacking(&self, [first, last]: [IVec2; 2], state: Option<u64>) -> Vec<IVec2> {
        let there = |at: IVec2| self.squares[Self::part(at)].is_some_and(|s| s.0 == at && state.is_none_or(|now| s.1 == now));
        let mut all: Vec<_> =
            (first.y..=last.y).flat_map(|y| (first.x..=last.x).map(move |x| ivec2(x, y))).filter(|&at| !there(at)).collect();
        all.sort_by_key(|&at| (at * 2 - first - last).length_squared());
        all
    }

    /// Draw `n` by `n` squares from `at` on.
    fn draw(&mut self, at: IVec2, n: i32, state: u64, what: &mut impl FnMut(Mat4)) {
        let wide = self.grid.square * n;
        let view = as_drawn(self.grid.view(at * self.grid.square, wide), wide);
        let part = at.rem_euclid(IVec2::splat(ROUND)) * self.grid.square;
        set_camera(&Pass { view_proj: view, to: &self.picture, depth: true });
        crate::direct::within([part.x, part.y, wide, wide], || what(view));
        set_default_camera();
        for k in 0..n * n {
            let at = at + ivec2(k % n, k / n);
            self.squares[Self::part(at)] = Some((at, state));
        }
    }
}

/// Do the shadows of the clouds of `now` differ from those of `last`?
fn drifted(last: Option<f32>, now: Option<f32>) -> bool {
    match (last, now) {
        // they drift by less than half a pixel in this time
        (Some(last), Some(now)) => (now - last).abs() > 0.05,
        (last, now) => last.is_some() != now.is_some(),
    }
}

/// Shadows around the point the camera looks at.
pub struct Shadows {
    /// Side of their pictures: 1024 at the best quality, else 512. The original
    /// has them at 512 when they are off as well; here there are none then (0).
    side: u32,
    /// What shows where there are none.
    none: Texture2D,
    still: Still,
    /// The same for the distance the camera is coming to, while it is not whole yet.
    aside: Still,
    growing: bool,
    moving: RenderTarget,
    out: RenderTarget,
    blend: Paint,
    _mask: Texture2D,
    view_proj: Mat4,
    /// Where the camera looked last.
    centre: Vec3,
    /// Is there anything in `moving`?
    moved: bool,
    sheet: Texture2D,
    /// The time the clouds were last drawn for, None without them.
    clouds: Option<f32>,
}

impl Shadows {
    /// `quality` (Options: Shadow Quality): 0 off, 1 low, 2 high.
    pub fn new(install: &Path, clouds: &Clouds, quality: u8) -> Result<Self> {
        let side = [0, 512, 1024][usize::from(quality.min(2))];
        let fs = [crate::light::FS_HEAD, SHADOW_FS].concat();
        let blend = blender(&fs, &["cloud_u", "cloud_v", "still_at"], &["Still", "Moving", "Mask", "Clouds"])?;
        let mask = mask(install)?;
        let [moving, out] = [true, false].map(|depth| target(side.max(1), depth));
        let [still, aside] = [(); 2].map(|_| Still::new((side as i32).max(ACROSS)));
        blend.set_texture("Still", still.picture.texture.clone());
        blend.set_texture("Moving", moving.texture.clone());
        blend.set_texture("Mask", mask.clone());
        blend.set_texture("Clouds", clouds.picture.clone());
        // (nothing covers the ground in this one, so it stands for a sky without clouds too)
        let none = Texture2D::from_rgba8(1, 1, &[255, 255, 255, 0]);
        Ok(Self {
            side,
            none,
            still,
            aside,
            growing: false,
            moving,
            out,
            blend,
            _mask: mask,
            view_proj: NOWHERE,
            centre: Vec3::ZERO,
            moved: true,
            sheet: clouds.picture.clone(),
            clouds: Some(0.0),
        })
    }

    /// Bring what stands still up to date for a view of `half` around `centre` that is to become one
    /// of `goal`, a square a frame unless more come into view at once. Is anything different?
    fn renew(&mut self, centre: Vec3, [half, goal]: [f32; 2], state: u64, what: &mut impl FnMut(Mat4)) -> bool {
        /// How far from the right size the picture may be, as in the original.
        const NEAR: f32 = 400.0;
        let still = &mut self.still;
        let corner = still.grid.corner(centre);
        let under = still.grid.under(corner);
        let new = still.lacking(under, None);
        if new.len() > 8 {
            // the view jumped: all of it at once costs less than square by square
            still.begin(centre, half);
            still.draw(IVec2::ZERO, ACROSS, state, what);
            self.growing = false;
            return true;
        }
        new.iter().for_each(|&at| still.draw(at, 1, state, what));
        // on the way out it is soon to be as large as it will be at the end
        let wanted = goal.max(half - NEAR);
        let wrong = (wanted - still.grid.half).abs() > NEAR;
        self.growing &= wrong;
        if wrong {
            let aside = &mut self.aside;
            if !std::mem::replace(&mut self.growing, true) {
                aside.begin(centre, wanted);
            }
            let left = aside.lacking(aside.grid.under(aside.grid.corner(centre)), None);
            left.iter().take(2).for_each(|&at| aside.draw(at, 1, state, what));
            if left.len() <= 2 {
                std::mem::swap(&mut self.still, &mut self.aside);
                self.blend.set_texture("Still", self.still.picture.texture.clone());
                self.growing = false;
                return true;
            }
            return !new.is_empty();
        }
        // those the view is coming to, then those that show what is no longer so
        let step = (corner - still.grid.corner(self.centre)).signum();
        let ahead = still.lacking([under[0] + step.min(IVec2::ZERO), under[1] + step.max(IVec2::ZERO)], None);
        let next = ahead.first().copied().or_else(|| still.lacking(under, Some(state)).first().copied());
        next.iter().for_each(|&at| still.draw(at, 1, state, what));
        !new.is_empty() || next.is_some()
    }

    /// Draw all that stands still at once next time, not square by square.
    pub fn forget(&mut self) {
        self.still.squares.fill(None);
    }

    /// Redraw for a camera `dist[0]` away from `centre`, on its way to `dist[1]`, with the clouds of
    /// `time`, None without clouds. What stands still is drawn only where the view had not been or
    /// the `state` of the world changed; `moving` is None when nothing moves.
    pub fn update(
        &mut self,
        centre: Vec3,
        dist: [f32; 2],
        time: Option<f32>,
        state: u64,
        mut still: impl FnMut(Mat4),
        moving: Option<impl FnOnce(Mat4)>,
    ) {
        if self.side == 0 {
            return;
        }
        let mut changed = drifted(self.clouds, time);
        changed |= self.renew(centre, dist.map(|d| d * 0.95 * direction()[2]), state, &mut still);
        self.centre = centre;
        let (grid, side) = (self.still.grid, self.side as i32);
        let corner = grid.corner(centre);
        let view = grid.view(corner, side);
        changed |= view != std::mem::replace(&mut self.view_proj, view);
        let moves = moving.is_some();
        if moves || self.moved {
            let view = as_drawn(view, side);
            into(&self.moving, view, || {
                if let Some(m) = moving {
                    m(view)
                }
            });
            discard_depth(&self.moving);
            self.moved = moves;
            changed = true;
        }
        if !changed {
            return;
        }
        if self.clouds.is_some() != time.is_some() {
            self.blend.set_texture("Clouds", if time.is_some() { &self.sheet } else { &self.none }.clone());
        }
        self.clouds = time;
        for (name, by) in ["cloud_u", "cloud_v"].into_iter().zip(Clouds::over(self.view_proj, time.unwrap_or(0.0))) {
            self.blend.set_uniform(name, by);
        }
        let wide = grid.square * ROUND;
        self.blend
            .set_uniform("still_at", (corner.rem_euclid(IVec2::splat(wide)).as_vec2() / wide as f32).extend(ACROSS as f32 / ROUND as f32));
        into(&self.out, Mat4::IDENTITY, || fill(&self.blend));
        discard_depth(&self.out);
    }

    pub fn texture(&self) -> &Texture2D {
        if self.side == 0 { &self.none } else { &self.out.texture }
    }

    pub fn matrix(&self) -> Mat4 {
        self.view_proj
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_follow_the_clouds_and_their_switch() {
        assert!(!drifted(Some(1.0), Some(1.01)) && drifted(Some(1.0), Some(1.1)));
        assert!(drifted(Some(1.0), None) && drifted(None, Some(1.0)) && !drifted(None, None));
    }

    #[test]
    fn shadows_fall_away_from_the_sun() {
        let m = sun_view(vec3(100.0, 200.0, 600.0), 1000.0);
        let at = |p: Vec3| m.project_point3(p).truncate();
        assert!(at(vec3(100.0, 200.0, 600.0)).length() < 1e-4);
        // the top of a tower and the ground its shadow reaches
        assert!(at(vec3(100.0, 200.0, 900.0)).distance(at(vec3(100.0 - 175.24, 200.0 + 101.18, 600.0))) < 1e-3);
    }

    #[test]
    fn a_square_lies_where_the_whole_picture_has_it() {
        let grid = Grid { centre: vec3(500.0, -700.0, 750.0), half: 6000.0, square: 256 };
        let corner = grid.corner(vec3(9000.0, 4000.0, 750.0));
        let pixel = |from: IVec2, wide: i32, p: Vec3| {
            (grid.view(from, wide).project_point3(p).truncate() * 0.5 + 0.5) * wide as f32 + from.as_vec2()
        };
        for p in [vec3(8000.0, 5000.0, 900.0), vec3(9000.0, 4000.0, 750.0), vec3(12_000.0, 1000.0, 0.0)] {
            let whole = pixel(corner, 256 * ACROSS, p);
            let square = whole.as_ivec2().div_euclid(IVec2::splat(256));
            let [first, last] = grid.under(corner);
            assert!(square.cmpge(first).all() && square.cmple(last).all(), "{square}");
            assert!(whole.distance(pixel(square * 256, 256, p)) < 0.02, "{whole}");
        }
    }
}
