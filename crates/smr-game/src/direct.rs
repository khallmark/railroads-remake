//! Drawing past miniquad. It tells the card every picture, every vertex layout and every number of
//! the shader anew with each part drawn, some 45 calls a part: most of a frame's time on a slow
//! machine. Here only what differs from the part before is told. The vertex arrays and picture units
//! are our own (miniquad has units 0 to 11), so what it knows of the card's state stays true.

use anyhow::{Result, anyhow};
use macroquad::miniquad::gl::*;
use macroquad::miniquad::{self as mq, UniformType};
use macroquad::prelude::{Material, MaterialParams, ShaderSource, get_internal_gl, load_material};
use macroquad::texture::Texture2D;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[cfg(not(target_vendor = "apple"))]
pub type Picture = u32;

/// The first of our picture units, and the most pictures a shader takes.
const UNIT: u32 = 16;
const PICTURES: usize = 12;

struct Input {
    at: u32,
    buffer: usize,
    parts: i32,
    kind: u32,
    stride: i32,
    offset: i32,
    /// 0: one for every vertex, 1: one for every copy.
    step: u32,
}

/// A number of the shader: its place there and in the struct it is told from, both in floats.
struct Number {
    at: i32,
    kind: UniformType,
    from: usize,
    size: usize,
    count: usize,
}

/// A shader, and the numbers it was told last. It leaves the card with the last of its lines.
struct Program {
    id: u32,
    shader: mq::ShaderId,
    pipelines: Vec<mq::Pipeline>,
    inputs: Vec<Input>,
    numbers: Vec<Number>,
    told: RefCell<Vec<f32>>,
}

/// One of miniquad's pipelines, to be drawn with by a [`Pen`] alone.
#[derive(Clone)]
pub struct Line {
    pub pipeline: mq::Pipeline,
    program: Rc<Program>,
}

/// What a shader takes: its pictures, its numbers in the order of the struct they come in (floats
/// alone), and what a vertex has. Buffers named in `copies` hold a record for every copy drawn.
pub struct Takes<'a> {
    pub pictures: &'a [&'a str],
    pub numbers: &'a [mq::UniformDesc],
    pub vertex: &'a [mq::VertexAttribute],
    pub copies: &'a [usize],
}

impl Line {
    /// A pipeline for each of `params`, all of one shader.
    pub fn all<const N: usize>(vertex: &str, fragment: &str, takes: &Takes, params: [mq::PipelineParams; N]) -> Result<[Self; N]> {
        // SAFETY: render thread.
        let ctx = unsafe { get_internal_gl() }.quad_context;
        let meta = mq::ShaderMeta {
            images: takes.pictures.iter().map(|s| s.to_string()).collect(),
            uniforms: mq::UniformBlockLayout { uniforms: takes.numbers.to_vec() },
        };
        let shader = ctx.new_shader(mq::ShaderSource::Glsl { vertex, fragment }, meta).map_err(|e| anyhow!("{e:?}"))?;
        let buffers = takes.vertex.iter().map(|a| a.buffer_index + 1).max().unwrap_or(1);
        let step = |b| if takes.copies.contains(&b) { mq::VertexStep::PerInstance } else { mq::VertexStep::PerVertex };
        let layouts: Vec<_> = (0..buffers).map(|b| mq::BufferLayout { step_func: step(b), ..Default::default() }).collect();
        let pipelines = params.map(|p| ctx.new_pipeline(&layouts, takes.vertex, shader, p));
        ctx.apply_pipeline(&pipelines[0]);
        let program = Rc::new(Program::new(takes, shader, pipelines.to_vec()));
        Ok(pipelines.map(|pipeline| Self { pipeline, program: program.clone() }))
    }

    #[cfg(not(target_vendor = "apple"))]
    pub fn new(vertex: &str, fragment: &str, takes: &Takes, params: mq::PipelineParams) -> Result<Self> {
        Ok(Self::all(vertex, fragment, takes, [params])?.into_iter().next().expect("one"))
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

/// The shader the card draws with now.
fn in_force() -> u32 {
    const GL_CURRENT_PROGRAM: u32 = 0x8B8D;
    let mut id = 0;
    // SAFETY: a plain question on the render thread.
    unsafe { glGetIntegerv(GL_CURRENT_PROGRAM, &mut id) };
    id as u32
}

/// One of macroquad's materials. Those leave their shader on the card for good, this one takes it
/// along.
pub struct Paint {
    material: Material,
    shader: u32,
}

impl Paint {
    pub fn new(vertex: &str, fragment: &str, params: MaterialParams) -> Result<Self> {
        let material = load_material(ShaderSource::Glsl { vertex, fragment }, params)?;
        // a shader just made is the one in force
        Ok(Self { material, shader: in_force() })
    }
}

impl std::ops::Deref for Paint {
    type Target = Material;
    fn deref(&self) -> &Material {
        &self.material
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        // SAFETY: render thread; what was painted with it has been drawn.
        unsafe { glDeleteProgram(self.shader) };
    }
}

impl Program {
    /// Of `shader`, the one in force.
    fn new(takes: &Takes, shader: mq::ShaderId, pipelines: Vec<mq::Pipeline>) -> Self {
        let name = |s: &str| std::ffi::CString::new(s).expect("a name");
        let mut offsets = [0; 4];
        let mut from = 0;
        // SAFETY: plain questions about the shader in force, on the render thread.
        unsafe {
            let id = in_force();
            for (k, p) in takes.pictures.iter().enumerate() {
                glUniform1i(glGetUniformLocation(id, name(p).as_ptr()), UNIT as i32 + k as i32);
            }
            let mut inputs = Vec::new();
            for a in takes.vertex {
                let offset = offsets[a.buffer_index];
                offsets[a.buffer_index] += a.format.size_bytes();
                let at = glGetAttribLocation(id, name(a.name).as_ptr());
                if at >= 0 {
                    let kind = if matches!(a.format, mq::VertexFormat::Byte4) { GL_UNSIGNED_BYTE } else { GL_FLOAT };
                    let step = u32::from(takes.copies.contains(&a.buffer_index));
                    inputs.push(Input {
                        at: at as u32,
                        buffer: a.buffer_index,
                        parts: a.format.components(),
                        kind,
                        stride: 0,
                        offset,
                        step,
                    });
                }
            }
            inputs.iter_mut().for_each(|i| i.stride = offsets[i.buffer]);
            let mut numbers = Vec::new();
            for u in takes.numbers {
                let (at, size) = (glGetUniformLocation(id, name(&u.name).as_ptr()), u.uniform_type.size() / 4);
                if at >= 0 {
                    numbers.push(Number { at, kind: u.uniform_type, from, size, count: u.array_count });
                }
                from += size * u.array_count;
            }
            Self { id, shader, pipelines, inputs, numbers, told: RefCell::new(vec![f32::NAN; from]) }
        }
    }

    /// Tell it those of the numbers that have changed. `all` may end inside the last one, a row of
    /// them: those left out are not needed now.
    fn tell(&self, all: &[f32]) {
        let mut told = self.told.borrow_mut();
        for n in &self.numbers {
            let count = n.count.min(all.len().saturating_sub(n.from) / n.size);
            let place = n.from..n.from + count * n.size;
            if told[place.clone()] == all[place.clone()] {
                continue;
            }
            told[place.clone()].copy_from_slice(&all[place]);
            let (from, count) = (all[n.from..].as_ptr(), count as i32);
            // SAFETY: the shader is in force; `from` has that many numbers.
            unsafe {
                match n.kind {
                    UniformType::Float1 => glUniform1fv(n.at, count, from),
                    UniformType::Float2 => glUniform2fv(n.at, count, from),
                    UniformType::Float3 => glUniform3fv(n.at, count, from),
                    UniformType::Float4 => glUniform4fv(n.at, count, from),
                    UniformType::Mat4 => glUniformMatrix4fv(n.at, count, 0, from),
                    _ => unreachable!("floats alone"),
                }
            }
        }
    }
}

/// Bytes on the card.
pub struct Buffer(u32);

impl Buffer {
    /// `changes`: they will be replaced now and then.
    pub fn new<T: Copy>(all: &[T], changes: bool) -> Self {
        let mut id = 0;
        with_buffer(|| unsafe {
            glGenBuffers(1, &mut id);
            glBindBuffer(GL_ARRAY_BUFFER, id);
            glBufferData(GL_ARRAY_BUFFER, size_of_val(all) as _, all.as_ptr() as _, if changes { GL_DYNAMIC_DRAW } else { GL_STATIC_DRAW });
        });
        Self(id)
    }

    /// Other bytes in place of the first ones.
    pub fn update<T: Copy>(&self, all: &[T]) {
        with_buffer(|| unsafe {
            glBindBuffer(GL_ARRAY_BUFFER, self.0);
            glBufferSubData(GL_ARRAY_BUFFER, 0, size_of_val(all) as _, all.as_ptr() as _);
        });
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: render thread; miniquad never has it bound.
        unsafe { glDeleteBuffers(1, &self.0) };
    }
}

/// Bind buffers in `what`, then again what miniquad had there.
fn with_buffer(what: impl FnOnce()) {
    const GL_ARRAY_BUFFER_BINDING: u32 = 0x8894;
    // SAFETY: plain calls on the render thread.
    unsafe {
        let mut before = 0;
        glGetIntegerv(GL_ARRAY_BUFFER_BINDING, &mut before);
        what();
        glBindBuffer(GL_ARRAY_BUFFER, before as u32);
    }
}

/// Vertices and the triangles between them.
pub struct Mesh {
    vertices: Vec<Rc<Buffer>>,
    triangles: Buffer,
    /// Indices of two bytes or four.
    kind: u32,
    count: i32,
    /// The vertex array for every shader it was drawn with.
    arrays: RefCell<Vec<(u32, u32)>>,
}

impl Mesh {
    /// `I` is u16 or u32.
    pub fn new<I: Copy>(vertices: Vec<Rc<Buffer>>, triangles: &[I]) -> Self {
        let kind = if size_of::<I>() == 2 { GL_UNSIGNED_SHORT } else { GL_UNSIGNED_INT };
        Self { vertices, triangles: Buffer::new(triangles, false), kind, count: triangles.len() as i32, arrays: RefCell::default() }
    }

    /// Its vertex array for that shader; a new one is left in force.
    fn array(&self, program: &Program) -> u32 {
        let mut arrays = self.arrays.borrow_mut();
        if let Some(a) = arrays.iter().find(|a| a.0 == program.id) {
            return a.1;
        }
        let mut array = 0;
        with_buffer(|| unsafe {
            glGenVertexArrays(1, &mut array);
            glBindVertexArray(array);
            glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, self.triangles.0);
            for i in &program.inputs {
                glBindBuffer(GL_ARRAY_BUFFER, self.vertices[i.buffer].0);
                glVertexAttribPointer(i.at, i.parts, i.kind, 0, i.stride, i.offset as _);
                if i.step > 0 {
                    glVertexAttribDivisor(i.at, i.step);
                }
                glEnableVertexAttribArray(i.at);
            }
        });
        arrays.push((program.id, array));
        array
    }
}

impl Drop for Mesh {
    fn drop(&mut self) {
        // SAFETY: render thread; no pen is at work.
        self.arrays.get_mut().iter().for_each(|a| unsafe { glDeleteVertexArrays(1, &a.1) });
    }
}

/// A picture as the card knows it; it lives as long as the texture does.
pub fn picture(t: &Texture2D) -> u32 {
    // SAFETY: render thread.
    #[allow(irrefutable_let_patterns)]
    match unsafe { get_internal_gl().quad_context.texture_raw_id(t.raw_miniquad_id()) } {
        mq::RawId::OpenGl(id) => id,
        #[allow(unreachable_patterns)]
        _ => 0,
    }
}

/// Draws one part after another. Nothing else may be drawn, made or dropped meanwhile.
pub struct Pen<'a> {
    pub ctx: &'a mut dyn mq::RenderingBackend,
    line: Option<Line>,
    pictures: [u32; PICTURES],
    array: u32,
}

impl Pen<'_> {
    /// Draw with this pipeline from now on.
    pub fn line(&mut self, line: &Line) {
        if self.line.as_ref().is_none_or(|l| l.pipeline != line.pipeline) {
            self.ctx.apply_pipeline(&line.pipeline);
            self.line = Some(line.clone());
        }
    }

    /// The pictures of the shader. Those after the first `needed` are not looked at now: it is
    /// enough that there is one.
    #[cfg(not(target_vendor = "apple"))]
    pub fn pictures(&mut self, all: &[u32], needed: usize) {
        self.bind_pictures(all.iter().copied(), needed);
    }

    pub fn bind_pictures(&mut self, all: impl Iterator<Item = u32>, needed: usize) {
        for (k, (old, new)) in self.pictures.iter_mut().zip(all).enumerate() {
            if *old != new && (k < needed || *old == 0) {
                *old = new;
                // SAFETY: a texture that lives.
                unsafe {
                    glActiveTexture(GL_TEXTURE0 + UNIT + k as u32);
                    glBindTexture(GL_TEXTURE_2D, new);
                }
            }
        }
    }

    /// The numbers of the shader: a struct of floats alone.
    pub fn numbers<T: Copy>(&mut self, all: &T) {
        // SAFETY: as said, floats.
        self.tell(unsafe { std::slice::from_raw_parts(all as *const T as *const f32, size_of::<T>() / 4) });
    }

    /// The same as a slice, which may end before the last number, a row of them, does.
    pub fn tell(&mut self, all: &[f32]) {
        self.line.as_ref().expect("a pipeline").program.tell(all);
    }

    /// Draw `copies` of a mesh.
    pub fn draw(&mut self, mesh: &Mesh, copies: i32) {
        let array = mesh.array(&self.line.as_ref().expect("a pipeline").program);
        DRAWN.set([DRAWN.get()[0] + 1, DRAWN.get()[1] + (mesh.count / 3 * copies) as usize]);
        // SAFETY: the vertex array is whole.
        unsafe {
            if array != self.array {
                self.array = array;
                glBindVertexArray(array);
            }
            if copies == 1 {
                glDrawElements(GL_TRIANGLES, mesh.count, mesh.kind, std::ptr::null());
            } else {
                glDrawElementsInstanced(GL_TRIANGLES, mesh.count, mesh.kind, std::ptr::null(), copies);
            }
        }
    }
}

thread_local! {
    /// Parts and triangles drawn since [`drawn`] was asked last.
    static DRAWN: Cell<[usize; 2]> = const { Cell::new([0; 2]) };
    /// The part of the picture that is drawn: left, bottom, width and height.
    static PART: Cell<Option<[i32; 4]>> = const { Cell::new(None) };
}

/// Parts and triangles drawn since it was asked last, for `--profile`.
pub fn drawn() -> [usize; 2] {
    DRAWN.take()
}

/// Let `what` draw into this part alone of the picture the current camera draws, cleared to nothing.
pub fn within(part: [i32; 4], what: impl FnOnce()) {
    PART.set(Some(part));
    draw(|pen| {
        // SAFETY: render thread; miniquad turns it off again after each pass.
        unsafe { glEnable(GL_SCISSOR_TEST) };
        pen.ctx.clear(Some((0.0, 0.0, 0.0, 0.0)), Some(1.0), None);
    });
    what();
    PART.set(None);
}

/// Draw past macroquad's batcher, where the current camera draws.
pub fn draw(what: impl FnOnce(&mut Pen)) {
    const GL_VERTEX_ARRAY_BINDING: u32 = 0x85B5;
    // SAFETY: render thread; the batcher is emptied before drawing past it, and miniquad gets its
    // vertex array back.
    unsafe {
        let mut gl = get_internal_gl();
        gl.flush();
        let pass = gl.quad_gl.get_active_render_pass();
        gl.quad_context.begin_pass(pass, mq::PassAction::Nothing);
        if let Some([x, y, w, h]) = PART.get() {
            gl.quad_context.apply_viewport(x, y, w, h);
            gl.quad_context.apply_scissor_rect(x, y, w, h);
        }
        let mut theirs = 0;
        glGetIntegerv(GL_VERTEX_ARRAY_BINDING, &mut theirs);
        what(&mut Pen { ctx: &mut *gl.quad_context, line: None, pictures: [0; PICTURES], array: 0 });
        glBindVertexArray(theirs as u32);
        gl.quad_context.end_render_pass();
    }
}
