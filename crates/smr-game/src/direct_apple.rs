//! The GL drivers share their optimized vertex arrays and binding cache.
//! Native Metal uses the same call sites with its own pipeline and buffer types.
//! Driver changes require a restart, so resources can never cross backends.
#[path = "direct.rs"]
mod gl;
#[path = "direct_metal.rs"]
mod metal;
use crate::native_metal;
use anyhow::Result;
use macroquad::miniquad as mq;
use macroquad::prelude::{Material, MaterialParams, Texture2D};
use std::rc::Rc;

pub use gl::Takes;
pub(crate) use metal::{clipped, culling_view};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Picture {
    Gl(u32),
    Metal(mq::TextureId),
}

pub fn picture(t: &Texture2D) -> Picture {
    if native_metal() { Picture::Metal(metal::picture(t)) } else { Picture::Gl(gl::picture(t)) }
}

#[derive(Clone)]
pub enum Line {
    Gl(gl::Line),
    Metal(metal::Line),
}
impl Line {
    pub fn all<const N: usize>(vertex: &str, fragment: &str, takes: &Takes, params: [mq::PipelineParams; N]) -> Result<[Self; N]> {
        if native_metal() {
            Ok(metal::Line::all(vertex, fragment, takes, params)?.map(Self::Metal))
        } else {
            Ok(gl::Line::all(vertex, fragment, takes, params)?.map(Self::Gl))
        }
    }

    pub fn new(vertex: &str, fragment: &str, takes: &Takes, params: mq::PipelineParams) -> Result<Self> {
        let [line] = Self::all(vertex, fragment, takes, [params])?;
        Ok(line)
    }
}

pub enum Paint {
    Gl(gl::Paint),
    Metal(metal::Paint),
}
impl Paint {
    pub fn new(vertex: &str, fragment: &str, params: MaterialParams) -> Result<Self> {
        if native_metal() {
            metal::Paint::new(vertex, fragment, params).map(Self::Metal)
        } else {
            gl::Paint::new(vertex, fragment, params).map(Self::Gl)
        }
    }
}
impl std::ops::Deref for Paint {
    type Target = Material;
    fn deref(&self) -> &Material {
        match self {
            Self::Gl(p) => p,
            Self::Metal(p) => p,
        }
    }
}

pub enum Buffer {
    Gl(Rc<gl::Buffer>),
    Metal(Rc<metal::Buffer>),
}
impl Buffer {
    pub fn new<T: Copy>(all: &[T], changes: bool) -> Self {
        if native_metal() { Self::Metal(metal::Buffer::new(all, changes).into()) } else { Self::Gl(gl::Buffer::new(all, changes).into()) }
    }
    pub fn update<T: Copy>(&self, all: &[T]) {
        match self {
            Self::Gl(b) => b.update(all),
            Self::Metal(b) => b.update(all),
        }
    }
}

pub enum Mesh {
    Gl(gl::Mesh),
    Metal(metal::Mesh),
}
impl Mesh {
    pub fn new<I: Copy>(vertices: Vec<Rc<Buffer>>, triangles: &[I]) -> Self {
        if native_metal() {
            let buffers = vertices.iter().map(|v| match &**v {
                Buffer::Metal(b) => b.clone(),
                _ => unreachable!(),
            });
            Self::Metal(metal::Mesh::new(buffers.collect(), triangles))
        } else {
            let buffers = vertices.iter().map(|v| match &**v {
                Buffer::Gl(b) => b.clone(),
                _ => unreachable!(),
            });
            Self::Gl(gl::Mesh::new(buffers.collect(), triangles))
        }
    }
}

pub enum Pen<'a, 'b> {
    Gl(&'a mut gl::Pen<'b>),
    Metal(&'a mut metal::Pen<'b>),
}
impl Pen<'_, '_> {
    pub fn line(&mut self, line: &Line) {
        match (self, line) {
            (Self::Gl(p), Line::Gl(l)) => p.line(l),
            (Self::Metal(p), Line::Metal(l)) => p.line(l),
            _ => unreachable!(),
        }
    }

    pub fn pictures(&mut self, all: &[Picture], needed: usize) {
        match self {
            Self::Gl(p) => p.bind_pictures(
                all.iter().map(|&t| match t {
                    Picture::Gl(id) => id,
                    _ => unreachable!(),
                }),
                needed,
            ),
            Self::Metal(p) => p.pictures(all),
        }
    }

    pub fn numbers<T: Copy>(&mut self, all: &T) {
        match self {
            Self::Gl(p) => p.numbers(all),
            Self::Metal(p) => p.numbers(all),
        }
    }

    pub fn draw(&mut self, mesh: &Mesh, copies: i32) {
        match (self, mesh) {
            (Self::Gl(p), Mesh::Gl(m)) => p.draw(m, copies),
            (Self::Metal(p), Mesh::Metal(m)) => p.draw(m, copies),
            _ => unreachable!(),
        }
    }
}

pub fn draw(what: impl FnOnce(&mut Pen)) {
    if native_metal() { metal::draw(|p| what(&mut Pen::Metal(p))) } else { gl::draw(|p| what(&mut Pen::Gl(p))) }
}

pub fn within(part: [i32; 4], what: impl FnOnce()) {
    if native_metal() { metal::within(part, what) } else { gl::within(part, what) }
}

pub fn prepare_shadows() {
    if native_metal() {
        metal::prepare_shadows()
    }
}

pub fn drawn() -> [usize; 2] {
    if native_metal() { metal::drawn() } else { gl::drawn() }
}
