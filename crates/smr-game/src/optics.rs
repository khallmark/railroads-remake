//! Resolve the world once, before drawing weather particles, labels and UI.
use crate::{options::Options, screen};
use macroquad::{miniquad as mq, prelude::*};
use smr_game::direct::Paint;

#[derive(Default)]
pub struct Lens {
    scene: Option<RenderTarget>,
    shader: Option<Paint>,
    previous: Option<Mat4>,
    failed: bool,
    samples: i32,
    #[cfg(target_os = "macos")]
    contacts: Option<Result<Contacts, ()>>,
}

fn enabled(o: &Options) -> bool {
    #[cfg(target_os = "macos")]
    if smr_game::native_metal() && o.contact_mask() != 0 {
        return true;
    }
    o.fxaa || o.fog > 0.0 || o.volumetrics > 0 || o.motion_blur > 0.0 || o.depth_of_field
}

/// Thin lens on a model railway. One world unit represents a millimetre
/// on the layout. Derive the focal length from the actual projection and
/// a 36 x 24 mm sensor diagonal, including when the window changes shape.
/// At axial distance z the blur radius is this value times |1 - focus / z|.
fn blur_scale(fovy: f32, pixels: Vec2, focus: f32) -> f32 {
    const F_NUMBER: f32 = 8.0;
    let sensor_diagonal = 36.0_f32.hypot(24.);
    let focal_px = pixels.y / (2. * (0.5 * fovy).tan());
    let focal_mm = focal_px * sensor_diagonal / pixels.length();
    if focus <= focal_mm {
        return 0.;
    }
    focal_px * focal_mm / (2. * F_NUMBER * (focus - focal_mm))
}

fn material(contacts: bool) -> anyhow::Result<Paint> {
    let mut textures = vec!["Depth".into(), "Clouds".into()];
    if contacts {
        textures.push("Contacts".into());
    }
    use UniformType::{Float4, Mat4};
    let uniforms = [("back", Mat4), ("last", Mat4), ("eye", Float4), ("sun", Float4), ("effects", Float4), ("viewport", Float4)]
        .map(|(name, kind)| UniformDesc::new(name, kind))
        .to_vec();
    Paint::new(
        "#version 150\nin vec3 position; uniform mat4 Projection, Model; void main(){ gl_Position=Projection*Model*vec4(position,1.0); }",
        include_str!("optics.glsl"),
        MaterialParams { uniforms, textures, ..Default::default() },
    )
}

// Macroquad 0.4.16 leaves depth_texture empty even for a depth pass.
// Borrow its backend attachment and match the window's 24+8 format.
fn target(w: u32, h: u32) -> Option<RenderTarget> {
    if smr_game::native_metal() {
        // The Metal backend supplies and owns the depth attachment even on a
        // color-only target. Borrow it until this render pass is dropped.
        let mut scene = render_target_ex(w, h, RenderTargetParams { depth: false, sample_count: 1 });
        // SAFETY: render thread, before the pass starts.
        let ctx = unsafe { get_internal_gl() }.quad_context;
        let depth = ctx.render_pass_depth_attachment(scene.render_pass.raw_miniquad_id())?;
        scene.render_pass.depth_texture = Some(Texture2D::from_miniquad_texture(depth));
        return Some(scene);
    }
    use mq::gl::*;
    const DEPTH24_STENCIL8: i32 = 0x88F0;
    const DEPTH_STENCIL: u32 = 0x84F9;
    const UNSIGNED_INT_24_8: u32 = 0x84FA;
    let mut scene = render_target_ex(w, h, RenderTargetParams { depth: true, sample_count: 1 });
    scene.texture.set_filter(FilterMode::Linear);
    // SAFETY: called on the render thread before use. Restore the texture binding.
    unsafe {
        let ctx = get_internal_gl().quad_context;
        let id = ctx.render_pass_depth_attachment(scene.render_pass.raw_miniquad_id())?;
        let mut bound = 0;
        #[allow(irrefutable_let_patterns)]
        let mq::RawId::OpenGl(raw) = ctx.texture_raw_id(id) else {
            return None;
        };
        glGetIntegerv(0x8069, &mut bound);
        glBindTexture(GL_TEXTURE_2D, raw);
        glTexImage2D(GL_TEXTURE_2D, 0, DEPTH24_STENCIL8, w as i32, h as i32, 0, DEPTH_STENCIL, UNSIGNED_INT_24_8, std::ptr::null());
        glBindTexture(GL_TEXTURE_2D, bound as u32);
        let depth = Texture2D::from_miniquad_texture(id);
        depth.set_filter(FilterMode::Nearest);
        scene.render_pass.depth_texture = Some(depth);
    }
    Some(scene)
}

fn resolve(scene: &RenderTarget, w: i32, h: i32) -> bool {
    use mq::gl::*;
    // SAFETY: the default camera flushed the world. Both buffers have the same
    // dimensions. Use NEAREST for a multisample resolve including depth.
    unsafe {
        let mut source = 0;
        let prior = glGetError();
        if prior != GL_NO_ERROR {
            eprintln!("GL error before optics: {prior:#x}");
        }
        glGetIntegerv(GL_FRAMEBUFFER_BINDING, &mut source);
        let gl = get_internal_gl();
        gl.quad_context.begin_pass(Some(scene.render_pass.raw_miniquad_id()), mq::PassAction::Nothing);
        glBindFramebuffer(GL_READ_FRAMEBUFFER, source as u32);
        glBlitFramebuffer(0, 0, w, h, 0, 0, w, h, GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT, GL_NEAREST);
        let result = glGetError();
        gl.quad_context.end_render_pass();
        if result != GL_NO_ERROR {
            eprintln!("Optics: framebuffer resolve failed ({result:#x})");
            return false;
        }
    }
    true
}

/// Trace a lower-resolution visibility field, then reconstruct it at the
/// full scene resolution in the optics pass. The HUD is drawn afterwards.
#[cfg(target_os = "macos")]
struct Contacts {
    line: smr_game::direct::Line,
    triangle: smr_game::direct::Mesh,
    visibility: RenderTarget,
    composite: Paint,
}

#[cfg(target_os = "macos")]
impl Contacts {
    // Above 1080p, limit ray bandwidth to one sample per 4 x 4 pixels.
    // Round up so the last row and column cover odd drawable dimensions.
    fn field_size(pixels: Vec2) -> Vec2 {
        (pixels / if pixels.y > 1080. { 4. } else { 3. }).ceil()
    }

    fn new(size: Vec2) -> anyhow::Result<Self> {
        use smr_game::direct::{Buffer, Line, Mesh, Takes};
        let line = Line::new(
            "",
            "",
            &Takes {
                pictures: &["ContactDepth"],
                numbers: &[
                    UniformDesc::new("back", UniformType::Mat4),
                    UniformDesc::new("sun", UniformType::Float4),
                    UniformDesc::new("size", UniformType::Float4),
                ],
                vertex: &[mq::VertexAttribute::new("position", mq::VertexFormat::Float2)],
                copies: &[],
            },
            Default::default(),
        )?;
        let vertices = [[-1f32, -1.], [3., -1.], [-1., 3.]];
        let triangle = Mesh::new(vec![std::rc::Rc::new(Buffer::new(&vertices, false))], &[0u16, 1, 2]);
        Ok(Self { line, triangle, visibility: render_target(size.x as u32, size.y as u32), composite: material(true)? })
    }

    fn trace(&mut self, scene: &mq::TriangleScene, depth: &Texture2D, back: Mat4, sun: [f32; 3], o: &Options) -> &Paint {
        use smr_game::direct::{self, Pen};
        let size = Self::field_size(depth.size());
        if self.visibility.texture.size() != size {
            self.visibility = render_target(size.x as u32, size.y as u32);
        }
        let uniforms = [
            back.x_axis,
            back.y_axis,
            back.z_axis,
            back.w_axis,
            Vec3::from(sun).extend(o.contact_mask() as f32),
            vec4(1. / size.x, 1. / size.y, 1. / depth.width(), 1. / depth.height()),
        ];
        set_camera(&Camera2D { render_target: Some(self.visibility.clone()), ..Default::default() });
        direct::draw(|pen| {
            pen.line(&self.line);
            if let Pen::Metal(p) = pen {
                p.bind_scene(scene);
            }
            pen.numbers(&uniforms);
            pen.pictures(&[direct::picture(depth)], 1);
            pen.draw(&self.triangle, 1);
        });
        set_default_camera();
        self.composite.set_texture("Contacts", self.visibility.texture.clone());
        &self.composite
    }
}

impl Lens {
    /// Compile during loading, before the first camera frame. Also handles
    /// enabling the effects mid-game, after the Options dialog closes.
    #[cfg(target_os = "macos")]
    pub fn prepare_contacts(&mut self, o: &Options) {
        if o.contact_mask() == 0 || !smr_game::native_metal() {
            self.contacts = None;
            return;
        }
        self.contacts.get_or_insert_with(|| {
            // SAFETY: on the render thread. Release the context borrow
            // before creating any pipeline or render target.
            if !unsafe { get_internal_gl() }.quad_context.supports_render_rays() {
                eprintln!("Metal contact tracing unavailable, retaining shadow maps");
                return Err(());
            }
            let (w, h) = screen::pixels();
            let size = Contacts::field_size(vec2(w.max(1) as f32, h.max(1) as f32));
            Contacts::new(size).map_err(|e| eprintln!("Metal contacts unavailable: {e:#}"))
        });
    }

    #[cfg(target_os = "macos")]
    pub fn traces_contacts(&self) -> bool {
        matches!(self.contacts, Some(Ok(_))) && !self.failed
    }

    /// Metal renders directly into the lens input. GL resolves the window
    /// after drawing to retain its multisample and depth behavior.
    pub fn world_target(&mut self, o: &Options) -> Option<RenderTarget> {
        #[cfg(target_os = "macos")]
        self.prepare_contacts(o);
        let (w, h) = screen::pixels();
        let samples = if smr_game::native_metal() { o.metal_samples } else { 0 };
        if (!enabled(o) && samples < 2) || self.failed || w == 0 || h == 0 {
            self.scene = None;
            self.previous = None;
            return None;
        }
        if self.shader.is_none() {
            match material(false) {
                Ok(shader) => self.shader = Some(shader),
                Err(e) => {
                    eprintln!("Optics: {e:#}");
                    self.failed = true;
                    return None;
                }
            }
        }
        if self.samples != samples || self.scene.as_ref().is_none_or(|s| s.texture.size() != vec2(w as f32, h as f32)) {
            self.previous = None;
            self.samples = samples;
            self.scene = target(w, h);
            if samples > 1
                && let Some(scene) = &self.scene
            {
                let pass = scene.render_pass.raw_miniquad_id();
                // SAFETY: the render thread has not yet started this pass.
                let ctx = unsafe { get_internal_gl() }.quad_context;
                if !ctx.multisample_pass(pass, samples) {
                    eprintln!("Metal: {samples}x MSAA unavailable, using a single sample");
                } else {
                    eprintln!("Metal: {samples}x MSAA at {w}x{h}");
                }
            }
        }
        if self.scene.is_none() {
            self.failed = true;
            eprintln!("Optics: depth attachment unavailable");
        }
        if smr_game::native_metal() { self.scene.clone() } else { None }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        o: &Options,
        camera: &Camera3D,
        sun: [f32; 3],
        clouds: &Texture2D,
        time: f32,
        dt: f32,
        #[cfg(target_os = "macos")] contacts: Option<&mq::TriangleScene>,
    ) {
        let Some(scene) = self.scene.as_ref() else { return };
        let (w, h) = screen::pixels();
        if !smr_game::native_metal() && !resolve(scene, w as i32, h as i32) {
            self.failed = true;
            return;
        }
        let matrix = camera.matrix();
        let back = matrix.inverse();
        let depth = scene.render_pass.depth_texture.as_ref().unwrap();
        let shader = self.shader.as_ref().unwrap();
        #[cfg(target_os = "macos")]
        let shader = if let (Some(world), Some(Ok(pass))) = (contacts, self.contacts.as_mut()) {
            pass.trace(world, depth, back, sun, o)
        } else {
            shader
        };
        if smr_game::native_metal() {
            // New drawable, completely covered by the optics pass. Avoid a tile load.
            clear_background(BLACK);
        }
        let last = self.previous.replace(matrix).unwrap_or(matrix);
        let focus = camera.position.distance(camera.target);
        let shutter = (1.0 / (120.0 * dt.max(0.001))).min(1.0);
        let drift = smr_game::clouds::Clouds::drift(time);
        shader.set_texture("Depth", depth.clone());
        shader.set_texture("Clouds", clouds.clone());
        shader.set_uniform("back", back);
        shader.set_uniform("last", last);
        shader.set_uniform("eye", camera.position.extend(focus));
        shader.set_uniform("sun", Vec3::from(sun).extend([0., 4., 10.][o.volumetrics.min(2)]));
        let defocus = if o.depth_of_field { blur_scale(camera.fovy, vec2(w as f32, h as f32), focus) } else { 0. };
        shader.set_uniform("effects", vec4(defocus, o.motion_blur * shutter, o.fog, o.fxaa as u8 as f32));
        shader.set_uniform("viewport", vec4(1. / w as f32, 1. / h as f32, drift.x, drift.y));
        gl_use_material(shader);
        draw_texture_ex(
            &scene.texture,
            0.,
            0.,
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(screen_width(), screen_height())), ..Default::default() },
        );
        gl_use_default_material();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn contact_field_covers_retina_and_odd_window_sizes() {
    assert_eq!(Contacts::field_size(vec2(3456., 2234.)), vec2(864., 559.));
    assert_eq!(Contacts::field_size(vec2(1220., 901.)), vec2(407., 301.));
    assert_eq!(Contacts::field_size(Vec2::ONE), Vec2::ONE);
}

#[test]
fn lens_tracks_camera_distance_and_render_resolution() {
    let pixels = vec2(1600., 1200.);
    let fovy = 2. * (0.6 * 22.5_f32.to_radians().tan()).atan();
    let radius = |focus, z: f32| blur_scale(fovy, pixels, focus) * (1. - focus / z).abs();
    let map = super::DIST[0];
    let ride = super::RIDE_DIST[0];
    assert_eq!(radius(map, map), 0.);
    assert!(radius(map, map * 1.25) < 0.5);
    assert!(radius(ride, ride * 1.25) > 0.5);
    assert!(radius(ride, ride * 0.5) > radius(ride, ride * 1.5));
    assert!(radius(19500., f32::INFINITY) < 0.5);
    assert_eq!(blur_scale(fovy, pixels * 2., map), 2. * blur_scale(fovy, pixels, map));
    assert!(blur_scale(fovy * 0.8, pixels, map) > blur_scale(fovy, pixels, map));
    assert_eq!(blur_scale(fovy, pixels, 0.), 0.);
}

#[test]
fn inverse_projection_preserves_focus_across_the_whole_plane() {
    let focus = super::DIST[0];
    let projection = Mat4::perspective_rh_gl(0.5, 1.5, 0.02 * focus, 150_000.);
    let view = Mat4::look_at_rh(vec3(300., -1000., 500.), Vec3::ZERO, Vec3::Z);
    let inverse = (projection * view).inverse();
    for x in [-0.95, 0., 0.95] {
        let clip = projection * vec4(0., 0., -focus, 1.);
        let h = inverse * vec4(x, 0.9, clip.z / clip.w, 1.);
        assert!((1. - focus * h.w).abs() < 0.0001);
    }
}

#[test]
fn optional_pass_is_idle_by_default() {
    let mut o = Options::default();
    assert!(!enabled(&o));
    o.depth_of_field = true;
    assert!(enabled(&o));
    o.depth_of_field = false;
    o.motion_blur = 0.5;
    assert!(enabled(&o));
    o.motion_blur = 0.;
    o.fog = 0.5;
    assert!(enabled(&o));
    o.fog = 0.;
    o.volumetrics = 1;
    assert!(enabled(&o));
    o.volumetrics = 0;
    o.fxaa = true;
    assert!(enabled(&o));
}
