//! Resolve the world once, before drawing weather particles, labels and UI.
use crate::{options::Options, screen};
use macroquad::{miniquad as mq, prelude::*};
use smr_game::direct::Paint;

#[derive(Default)]
pub struct Lens {
    scene: Option<RenderTarget>,
    shader: Option<Paint>,
    previous: Option<(Mat4, (u32, u32))>,
    failed: bool,
}

fn enabled(o: &Options) -> bool {
    o.fxaa || o.fog > 0.0 || o.volumetrics > 0 || o.motion_blur > 0.0 || o.focus_blur > 0.0
}

// Motion blur alone has no work on a stationary camera. FXAA only needs colour.
fn needs_depth(o: &Options, moved: bool) -> bool {
    o.fog > 0.0 || o.volumetrics > 0 || o.focus_blur > 0.0 || (moved && o.motion_blur > 0.0)
}

fn material() -> anyhow::Result<Paint> {
    use UniformType::{Float4, Mat4};
    let uniforms = [("back", Mat4), ("last", Mat4), ("eye", Float4), ("sun", Float4), ("effects", Float4), ("viewport", Float4)]
        .map(|(name, kind)| UniformDesc::new(name, kind))
        .to_vec();
    Paint::new(
        "#version 150\nin vec3 position; uniform mat4 Projection, Model; void main(){ gl_Position=Projection*Model*vec4(position,1.0); }",
        include_str!("optics.glsl"),
        MaterialParams { uniforms, textures: vec!["Depth".into(), "Clouds".into()], ..Default::default() },
    )
}

// Macroquad 0.4.16 leaves depth_texture empty even for a depth pass.
// Borrow its backend attachment and match the window's 24+8 format.
fn target(w: u32, h: u32) -> Option<RenderTarget> {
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

fn resolve(scene: &RenderTarget, w: i32, h: i32, depth: bool) -> bool {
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
        let mask = GL_COLOR_BUFFER_BIT | if depth { GL_DEPTH_BUFFER_BIT } else { 0 };
        glBlitFramebuffer(0, 0, w, h, 0, 0, w, h, mask, GL_NEAREST);
        let result = glGetError();
        gl.quad_context.end_render_pass();
        if result != GL_NO_ERROR {
            eprintln!("Optics: framebuffer resolve failed ({result:#x})");
            return false;
        }
    }
    true
}

impl Lens {
    // Motion-only frames can skip target allocation, so track the viewport independently.
    fn previous_matrix(&mut self, matrix: Mat4, pixels: (u32, u32)) -> Mat4 {
        match self.previous.replace((matrix, pixels)) {
            Some((last, size)) if size == pixels => last,
            _ => {
                self.scene = None;
                matrix
            }
        }
    }

    pub fn draw(&mut self, o: &Options, camera: &Camera3D, sun: [f32; 3], clouds: &Texture2D, time: f32, dt: f32) {
        let (w, h) = screen::pixels();
        if !enabled(o) || self.failed || w == 0 || h == 0 {
            self.scene = None;
            self.previous = None;
            return;
        }
        let matrix = camera.matrix();
        let last = self.previous_matrix(matrix, (w, h));
        let depth = needs_depth(o, last != matrix);
        if !depth && !o.fxaa {
            return;
        }
        if self.shader.is_none() {
            match material() {
                Ok(shader) => self.shader = Some(shader),
                Err(e) => {
                    eprintln!("Optics: {e:#}");
                    self.failed = true;
                    return;
                }
            }
        }
        if self.scene.is_none() {
            self.scene = target(w, h);
        }
        let Some(scene) = self.scene.as_ref() else {
            self.failed = true;
            eprintln!("Optics: depth attachment unavailable");
            return;
        };
        if !resolve(scene, w as i32, h as i32, depth) {
            self.failed = true;
            return;
        }
        crate::perf::mark("resolve");
        let shader = self.shader.as_ref().unwrap();
        let focus = camera.position.distance(camera.target);
        let shutter = if last == matrix { 0.0 } else { (1.0 / (120.0 * dt.max(0.001))).min(1.0) };
        let drift = smr_game::clouds::Clouds::drift(time);
        shader.set_texture("Depth", scene.render_pass.depth_texture.as_ref().unwrap().clone());
        shader.set_texture("Clouds", clouds.clone());
        shader.set_uniform("back", matrix.inverse());
        shader.set_uniform("last", last);
        shader.set_uniform("eye", camera.position.extend(focus));
        shader.set_uniform("sun", Vec3::from(sun).extend([0., 4., 10.][o.volumetrics.min(2)]));
        shader.set_uniform("effects", vec4(o.focus_blur, o.motion_blur * shutter, o.fog, o.fxaa as u8 as f32));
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

#[test]
fn optional_pass_is_idle_by_default() {
    let mut o = Options::default();
    assert!(!enabled(&o));
    o.volumetrics = 1;
    assert!(enabled(&o));
    o.volumetrics = 0;
    o.fxaa = true;
    assert!(enabled(&o));
    assert!(!needs_depth(&o, true));
    o.motion_blur = 0.5;
    assert!(!needs_depth(&o, false));
    assert!(needs_depth(&o, true));
    o.fog = 0.2;
    assert!(needs_depth(&o, false));
}

#[test]
fn motion_only_ignores_resize_then_detects_pan() {
    let mut o = Options::default();
    o.motion_blur = 0.5;
    let mut lens = Lens::default();
    let first = Mat4::perspective_rh_gl(1., 960. / 640., 1., 1000.);
    let resized = Mat4::perspective_rh_gl(1., 1000. / 640., 1., 1000.);
    let pan = resized * Mat4::from_translation(Vec3::X);
    assert!(!needs_depth(&o, lens.previous_matrix(first, (960, 640)) != first));
    assert!(lens.scene.is_none());
    assert!(!needs_depth(&o, lens.previous_matrix(resized, (1000, 640)) != resized));
    assert!(needs_depth(&o, lens.previous_matrix(pan, (1000, 640)) != pan));
}
