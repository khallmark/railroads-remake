//! Native Metal draws share the active Macroquad pass and miniquad resource lifetimes.
use anyhow::{Result, anyhow};
use macroquad::miniquad as mq;
use macroquad::prelude::{Material, MaterialParams, ShaderSource, Texture2D, get_internal_gl, load_material};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

pub type Picture = mq::TextureId;
pub fn picture(t: &Texture2D) -> Picture {
    t.raw_miniquad_id()
}

struct Program {
    shader: mq::ShaderId,
    pipelines: Vec<mq::Pipeline>,
}

macro_rules! source {
    ("model" $(,$define:literal)?) => {
        if cfg!(target_os = "macos") {
            concat!("#define SOLAR 1\n", $($define,)? include_str!("../shaders/common.metal"), include_str!("../shaders/model.metal"))
        } else {
            concat!($($define,)? include_str!("../shaders/common.metal"), include_str!("../shaders/model.metal"))
        }
    };
    ($file:literal $(,$define:literal)?) => {
        concat!($($define,)? include_str!("../shaders/common.metal"),include_str!(concat!("../shaders/",$file,".metal")))
    }
}

/// One of miniquad's pipelines, to be drawn with by a [`Pen`] alone.
#[derive(Clone)]
pub struct Line {
    pub pipeline: mq::Pipeline,
    _program: Rc<Program>,
}

use super::Takes;

impl Line {
    /// A pipeline for each of `params`, all of one shader.
    pub fn all<const N: usize>(_vertex: &str, _fragment: &str, takes: &Takes, params: [mq::PipelineParams; N]) -> Result<[Self; N]> {
        // SAFETY: render thread.
        let ctx = unsafe { get_internal_gl() }.quad_context;
        let meta = mq::ShaderMeta {
            images: takes.pictures.iter().map(|s| s.to_string()).collect(),
            uniforms: mq::UniformBlockLayout { uniforms: takes.numbers.to_vec() },
        };
        let program = match takes.pictures.first().copied() {
            None => source!("terrain", "#define HIDE 1\n"),
            Some("S0") if takes.pictures.len() == 11 => source!("terrain", "#define BUMPS 1\n"),
            Some("S0") => source!("terrain"),
            Some("N0") => source!("water"),
            #[cfg(target_os = "macos")]
            Some("ContactDepth") => source!("contacts"),
            #[cfg(target_os = "macos")]
            Some("RayWater") => source!("water", "#define TRACE_WATER 1\n"),
            Some("Foam") => source!("wave"),
            Some("Texture") if takes.vertex.len() == 4 => source!("model", "#define POSED 1\n"),
            Some("Texture") => source!("model"),
            Some("tex0") => source!("model", "#define INSTANCED 1\n"),
            name => anyhow::bail!("unknown Metal vertex layout {name:?}"),
        };
        let shader = ctx.new_shader(ShaderSource::Msl { program }, meta).map_err(|e| anyhow!("{e:?}"))?;
        let buffers = takes.vertex.iter().map(|a| a.buffer_index + 1).max().unwrap_or(1);
        let step = |b| if takes.copies.contains(&b) { mq::VertexStep::PerInstance } else { mq::VertexStep::PerVertex };
        let layouts: Vec<_> = (0..buffers).map(|b| mq::BufferLayout { step_func: step(b), ..Default::default() }).collect();
        let pipelines = params.map(|p| ctx.new_pipeline(&layouts, takes.vertex, shader, p));

        let program = Rc::new(Program { shader, pipelines: pipelines.to_vec() });
        Ok(pipelines.map(|pipeline| Self { pipeline, _program: program.clone() }))
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // SAFETY: render thread.
        let ctx = unsafe { get_internal_gl() }.quad_context;
        self.pipelines.iter().for_each(|&p| ctx.delete_pipeline(p));
        ctx.delete_shader(self.shader);
    }
}

pub struct Paint(Material);
impl Paint {
    pub fn new(_: &str, _: &str, params: MaterialParams) -> Result<Self> {
        let program = match params.textures.first().map(String::as_str) {
            #[cfg(target_os = "macos")]
            Some("Depth") if params.textures.len() == 3 => source!("optics", "#define CONTACTS 1\n"),
            Some("Depth") => source!("optics"),
            Some("Glow") => source!("quad", "#define GLOW 1\n"),
            Some("Still") => source!("quad", "#define SHADOW 1\n"),
            Some("Casters") => source!("quad", "#define HALL 1\n"),
            name => anyhow::bail!("unknown Metal material {name:?}"),
        };
        Ok(Self(load_material(ShaderSource::Msl { program }, params)?))
    }
}
impl std::ops::Deref for Paint {
    type Target = Material;
    fn deref(&self) -> &Material {
        &self.0
    }
}

pub struct Buffer(mq::BufferId);
impl Buffer {
    pub fn new<T: Copy>(all: &[T], changes: bool) -> Self {
        let usage = if changes { mq::BufferUsage::Dynamic } else { mq::BufferUsage::Immutable };
        // SAFETY: buffers are created and updated on the render thread.
        Self(unsafe { get_internal_gl() }.quad_context.new_buffer(mq::BufferType::VertexBuffer, usage, mq::BufferSource::slice(all)))
    }
    pub fn update<T: Copy>(&self, all: &[T]) {
        // SAFETY: render thread.
        unsafe { get_internal_gl() }.quad_context.buffer_update(self.0, mq::BufferSource::slice(all));
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: render thread, Metal retains buffers used by pending commands.
        unsafe { get_internal_gl() }.quad_context.delete_buffer(self.0);
    }
}
pub struct Mesh {
    _vertices: Vec<Rc<Buffer>>,
    ids: Vec<mq::BufferId>,
    triangles: Buffer,
    count: i32,
}
impl Mesh {
    #[cfg(target_os = "macos")]
    pub fn triangles(&self) -> (mq::BufferId, mq::BufferId) {
        (self.ids[0], self.triangles.0)
    }

    pub fn new<I: Copy>(vertices: Vec<Rc<Buffer>>, triangles: &[I]) -> Self {
        // SAFETY: render thread.
        let id = unsafe { get_internal_gl() }.quad_context.new_buffer(
            mq::BufferType::IndexBuffer,
            mq::BufferUsage::Immutable,
            mq::BufferSource::slice(triangles),
        );
        Self { ids: vertices.iter().map(|b| b.0).collect(), _vertices: vertices, triangles: Buffer(id), count: triangles.len() as i32 }
    }
}
pub struct Pen<'a> {
    ctx: &'a mut dyn mq::RenderingBackend,
    line: Option<mq::Pipeline>,
    pictures: Vec<Picture>,
}
impl Pen<'_> {
    #[cfg(target_os = "macos")]
    pub fn bind_scene(&mut self, scene: &mq::TriangleScene) {
        self.ctx.bind_triangle_scene(scene);
    }

    pub fn line(&mut self, line: &Line) {
        if self.line != Some(line.pipeline) {
            self.ctx.apply_pipeline(&line.pipeline);
            self.line = Some(line.pipeline);
            self.pictures.clear();
        }
    }
    pub fn pictures(&mut self, all: &[super::Picture]) {
        self.pictures.clear();
        self.pictures.extend(all.iter().map(|&p| match p {
            super::Picture::Metal(id) => id,
            _ => unreachable!(),
        }));
    }
    pub fn numbers<T: Copy>(&mut self, all: &T) {
        self.ctx.apply_uniforms(mq::UniformsSource::table(all));
    }
    pub fn draw(&mut self, mesh: &Mesh, copies: i32) {
        if copies <= 0 || mesh.count == 0 {
            return;
        }
        self.ctx.apply_bindings_from_slice(&mesh.ids, mesh.triangles.0, &self.pictures);
        self.ctx.draw(0, mesh.count, copies);
        DRAWN.set([DRAWN.get()[0] + 1, DRAWN.get()[1] + (mesh.count / 3 * copies) as usize]);
    }
}
thread_local! {
    static DRAWN: Cell<[usize; 2]> = const { Cell::new([0; 2]) };
    static SCISSOR: Cell<Option<([i32; 4], f32)>> = const { Cell::new(None) };
    static PART: Cell<Option<[i32; 4]>> = const { Cell::new(None) };
    // One per render thread, shared by every shadow atlas.
    static CLEAR: std::cell::RefCell<OnceCell<(mq::Pipeline, mq::BufferId)>> = const { std::cell::RefCell::new(OnceCell::new()) };
}
pub fn reset_context() {
    CLEAR.take();
    SCISSOR.take();
    PART.take();
}
pub fn drawn() -> [usize; 2] {
    DRAWN.take()
}
fn shadow_clear(ctx: &mut dyn mq::RenderingBackend) -> (mq::Pipeline, mq::BufferId) {
    CLEAR.with_borrow(|clear| {
        *clear.get_or_init(|| {
            let shader = ctx
                .new_shader(
                    ShaderSource::Msl { program: source!("clear") },
                    mq::ShaderMeta { images: vec![], uniforms: mq::UniformBlockLayout { uniforms: vec![] } },
                )
                .expect("shadow tile clear");
            let pipeline = ctx.new_pipeline(
                &[],
                &[],
                shader,
                mq::PipelineParams { depth_write: true, depth_test: mq::Comparison::Always, ..Default::default() },
            );
            let indices = ctx.new_buffer(mq::BufferType::IndexBuffer, mq::BufferUsage::Immutable, mq::BufferSource::slice(&[0u16, 1, 2]));
            (pipeline, indices)
        })
    })
}

/// Create the shadow-atlas clear pipeline on the render thread during loading.
pub fn prepare_shadows() {
    // SAFETY: called by the main game loop between frames.
    shadow_clear(unsafe { get_internal_gl() }.quad_context);
}

pub fn clipped(rect: Option<[i32; 4]>, side: f32, what: impl FnOnce()) {
    let previous = SCISSOR.replace(rect.map(|r| (r, side)));
    what();
    SCISSOR.set(previous);
}

pub fn culling_view(view: macroquad::prelude::Mat4) -> macroquad::prelude::Mat4 {
    SCISSOR.get().map_or(view, |(rect, side)| crate::frustum::crop(view, rect, side))
}

pub fn within(part: [i32; 4], what: impl FnOnce()) {
    PART.set(Some(part));
    draw(|pen| {
        let ctx = &mut *pen.ctx;
        let (pipeline, indices) = shadow_clear(ctx);
        ctx.apply_pipeline(&pipeline);
        ctx.apply_bindings_from_slice(&[], indices, &[]);
        ctx.draw(0, 3, 1);
    });
    what();
    PART.set(None);
}
pub fn draw(what: impl FnOnce(&mut Pen)) {
    // SAFETY: render thread. End the batch before binding native buffers.
    let mut gl = unsafe { get_internal_gl() };
    gl.flush();
    let pass = gl.quad_gl.get_active_render_pass();
    let ctx = gl.quad_context;
    ctx.begin_pass(pass, mq::PassAction::Nothing);
    if let Some([x, y, w, h]) = PART.get() {
        ctx.apply_viewport(x, y, w, h);
        ctx.apply_scissor_rect(x, y, w, h);
    } else if let Some(([x, y, w, h], _)) = SCISSOR.get() {
        ctx.apply_scissor_rect(x, y, w, h);
    }
    what(&mut Pen { ctx, line: None, pictures: vec![] });
    ctx.end_render_pass();
}
