//! The two small pictures that the water's shader looks into: what stands near it, seen from as far
//! under its surface as the camera is over it, and its bed.

use crate::passes::{NOWHERE, Pass, scene_picture};
use macroquad::prelude::*;

/// How near the shore a thing stands that is mirrored, and the middle of a piece of
/// track whose bridges are.
pub const NEAR: f32 = 800.0;
pub const TRACK_NEAR: f32 = 500.0;

pub struct Sight {
    pub picture: Texture2D,
    to: RenderTarget,
    /// The view it was drawn with.
    pub view: Mat4,
}

impl Default for Sight {
    fn default() -> Self {
        let to = scene_picture(512, 512, 1);
        to.texture.set_filter(FilterMode::Linear);
        Self { picture: to.texture.clone(), to, view: NOWHERE }
    }
}

impl Sight {
    pub fn resolution(&mut self, quality: usize) {
        let side = 512 << quality.min(2);
        if self.picture.width() as u32 != side {
            let to = scene_picture(side, side, 1);
            to.texture.set_filter(FilterMode::Linear);
            *self = Self { picture: to.texture.clone(), to, view: NOWHERE };
        }
    }

    /// Draw anew what water at `level` mirrors for a camera that sees by `view_proj`; `what` is told
    /// the mirrored view.
    pub fn over(&mut self, view_proj: Mat4, level: f32, what: impl FnOnce(Mat4)) {
        self.draw(below(view_proj, level), Color::new(1.0, 1.0, 1.0, 0.0), what);
    }

    /// Draw anew what such a camera sees under `level`, with `deep` behind it.
    pub fn under(&mut self, view_proj: Mat4, level: f32, deep: Color, what: impl FnOnce(Mat4)) {
        self.draw(from(view_proj, vec4(0.0, 0.0, -1.0, level)), deep, what);
    }

    fn draw(&mut self, view: Mat4, back: Color, what: impl FnOnce(Mat4)) {
        self.view = view;
        set_camera(&Pass { view_proj: view, to: &self.to, depth: true });
        clear_background(back);
        what(view);
        set_default_camera();
        crate::passes::discard_depth(&self.to);
    }
}

/// The view `view_proj` has in water at `level`, upside down, so that faces are still seen from their
/// front, and without what is under the water.
fn below(view_proj: Mat4, level: f32) -> Mat4 {
    let over = Mat4::from_translation(Vec3::Z * 2.0 * level) * Mat4::from_scale(vec3(1.0, 1.0, -1.0));
    from(Mat4::from_scale(vec3(1.0, -1.0, 1.0)) * view_proj * over, vec4(0.0, 0.0, 1.0, -level))
}

/// `view` with a plane for its near one: what is behind that is left out.
fn from(view: Mat4, plane: Vec4) -> Mat4 {
    // the corner of the view that is farthest from the plane ends its depth
    let back = view.inverse();
    let far = [[-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0], [1.0, 1.0]].map(|[x, y]| plane.dot(back * vec4(x, y, 1.0, 1.0)));
    let mut rows = view.transpose();
    rows.z_axis = plane * (2.0 / far.into_iter().fold(1e-6, f32::max)) - rows.w_axis;
    rows.transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_shows_what_is_over_it_upside_down() {
        let (eye, level) = (vec3(-2000.0, -3500.0, 4600.0), 585.6);
        let view = Mat4::perspective_rh_gl(0.6, 1.33, 100.0, 150_000.0) * Mat4::look_at_rh(eye, vec3(200.0, 300.0, 600.0), Vec3::Z);
        let m = below(view, level);
        for (x, y, up) in [(0.0, 0.0, 0.0), (300.0, -500.0, 40.0), (-700.0, 900.0, 350.0)] {
            // a thing is seen where the camera would see it as far under the water
            let (there, plain) = (m.project_point3(vec3(x, y, level + up)), view.project_point3(vec3(x, y, level - up)));
            assert!((there.x - plain.x).abs() < 1e-3 && (there.y + plain.y).abs() < 1e-3, "{there} {plain}");
            assert!((-1.001..1.0).contains(&there.z), "{there}");
            assert!(m.project_point3(vec3(x, y, level - 5.0)).z < -1.0);
        }
        // along the way from the eye below, what is nearer hides what is farther
        let from = vec3(eye.x, eye.y, 2.0 * level - eye.z);
        let depth = |far: f32| m.project_point3(from + (vec3(100.0, 50.0, level + 200.0) - from) * far).z;
        assert!(depth(0.98) < depth(1.0) && depth(1.0) < depth(1.02));
        // and what faces both eyes goes round the same way in both
        let round = |m: Mat4| {
            let [a, b, c] =
                [vec3(100.0, 0.0, 900.0), vec3(0.0, 100.0, 900.0), vec3(100.0, 0.0, 1100.0)].map(|p| m.project_point3(p).truncate());
            (b - a).perp_dot(c - a)
        };
        assert!(round(m) * round(view) > 0.0, "{} {}", round(m), round(view));
    }

    #[test]
    fn the_bed_is_seen_where_it_lies() {
        let (eye, level) = (vec3(-2000.0, -3500.0, 4600.0), 635.6);
        let view = Mat4::perspective_rh_gl(0.6, 1.33, 100.0, 150_000.0) * Mat4::look_at_rh(eye, vec3(200.0, 300.0, 600.0), Vec3::Z);
        let m = from(view, vec4(0.0, 0.0, -1.0, level));
        for p in [vec3(0.0, 0.0, 580.0), vec3(300.0, -500.0, 90.0), vec3(-700.0, 900.0, 420.0)] {
            let (there, plain) = (m.project_point3(p), view.project_point3(p));
            assert!((there - plain).truncate().abs().max_element() < 1e-4 && (-1.0..1.0).contains(&there.z), "{there} {plain}");
            assert!(m.project_point3(vec3(p.x, p.y, level + 1.0)).z < -1.0);
            // the nearer hides the farther
            let depth = |far: f32| m.project_point3(eye + (p - eye) * far).z;
            assert!(depth(0.99) < depth(1.0) && depth(1.0) < depth(1.01));
        }
    }
}
