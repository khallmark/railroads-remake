//! What the camera sees, to skip drawing the rest.

use crate::direct::{self, Buffer, Pen};
use macroquad::prelude::*;

/// Only the reflection pass has a smaller visible region than its render
/// target. Keep the original projection for every vertex and shader.
pub(crate) fn culling_view(view: Mat4) -> Mat4 {
    #[cfg(target_vendor = "apple")]
    return direct::culling_view(view);
    #[cfg(not(target_vendor = "apple"))]
    view
}

#[cfg(any(target_vendor = "apple", test))]
pub(crate) fn crop(view: Mat4, [x, y, w, h]: [i32; 4], side: f32) -> Mat4 {
    // Expand by one pixel for rounding at the clip planes. Metal's scissor
    // uses bottom-left coordinates here, before the backend flips Y.
    let size = vec2(w as f32, h as f32) + 2.;
    let offset = (Vec2::splat(side) - 2. * vec2(x as f32 - 1., y as f32 - 1.)) / size - 1.;
    Mat4::from_scale_rotation_translation((Vec2::splat(side) / size).extend(1.), Quat::IDENTITY, offset.extend(0.)) * view
}

#[test]
fn reflection_crop_preserves_depth_and_the_filter_border() {
    let clip = crop(Mat4::IDENTITY, [60, 10, 30, 20], 100.);
    let f = Frustum::new(clip);
    for x in [0.2, 0.8] {
        for y in [-0.8, -0.4] {
            for z in [-1., 1.] {
                assert!(f.sees_sphere(vec3(x, y, z), 0.));
            }
        }
    }
    assert!(f.sees_sphere(vec3(0.19, -0.81, 0.), 0.));
    assert!(!f.sees_sphere(vec3(0.5, 0.6, 0.), 0.));
    assert!(!f.sees_sphere(vec3(0.5, -0.6, 1.1), 0.));
    assert!(!f.sees_sphere(Vec3::ZERO, 0.1));
}

/// The six planes of a view-projection matrix, normals inwards.
pub struct Frustum([Vec4; 6]);

impl Frustum {
    pub fn new(view_proj: Mat4) -> Self {
        let m = view_proj.transpose();
        let (x, y, z, w) = (m.x_axis, m.y_axis, m.z_axis, m.w_axis);
        Self([w + x, w - x, w + y, w - y, w + z, w - z].map(|p| p / p.truncate().length().max(1e-12)))
    }

    pub fn sees_sphere(&self, centre: Vec3, radius: f32) -> bool {
        self.0.iter().all(|p| p.dot(centre.extend(1.0)) >= -radius)
    }

    /// An axis-aligned box needs just the corner farthest inside each plane.
    pub(crate) fn sees_aligned(&self, min: Vec3, max: Vec3) -> bool {
        self.0.iter().all(|p| {
            let n = p.truncate();
            n.dot(Vec3::select(n.cmpge(Vec3::ZERO), max, min)) + p.w >= 0.0
        })
    }

    /// The same of a box standing at `at`, which fits long and flat things better.
    pub fn sees_box(&self, [min, max]: [Vec3; 2], at: Mat4) -> bool {
        let (centre, half) = (at.transform_point3((min + max) * 0.5), (max - min) * 0.5);
        let sides = [at.x_axis * half.x, at.y_axis * half.y, at.z_axis * half.z];
        self.0.iter().all(|p| p.dot(centre.extend(1.0)) >= -sides.iter().map(|s| p.dot(*s).abs()).sum::<f32>())
    }
}

/// How far along the ray from `o` by `d` it meets the box `solid` of a model standing at `root`.
pub fn meets(root: Mat4, solid: [Vec3; 2], o: Vec3, d: Vec3) -> Option<f32> {
    let back = root.inverse();
    let (o, d) = (back.transform_point3(o), back.transform_vector3(d));
    let [a, b] = solid.map(|p| (p - o) / d);
    let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element());
    (near <= far).then_some(near)
}

/// The points of a building's model, for the mouse to find it on the map.
pub struct Solid {
    points: Vec<Vec3>,
    middle: Vec3,
    reach: f32,
}

impl Solid {
    pub fn new(points: Vec<Vec3>) -> Self {
        let (lo, hi) = around(points.iter().copied());
        let middle = if points.is_empty() { Vec3::ZERO } else { (lo + hi) * 0.5 };
        let reach = points.iter().map(|p| p.distance(middle)).fold(0.0, f32::max);
        Self { points, middle, reach }
    }

    /// The same as [`meets`] with the box along the map's axes, however the building is turned
    /// (houses).
    pub fn met(&self, root: Mat4, o: Vec3, d: Vec3) -> Option<f32> {
        // a corner of the box is no further than that
        let reach = self.reach * root.x_axis.length() * 3f32.sqrt();
        let to = root.transform_point3(self.middle) - o;
        if to.cross(d).length_squared() > reach * reach * d.length_squared() {
            return None;
        }
        let (lo, hi) = around(self.points.iter().map(|&p| root.transform_point3(p)));
        meets(Mat4::IDENTITY, [lo, hi], o, d)
    }
}

fn around(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)))
}

/// A mesh that stays on the graphics card, with the box around its vertices (macroquad's own
/// go there anew every frame).
pub struct Still {
    mesh: direct::Mesh,
    any: bool,
    min: Vec3,
    max: Vec3,
}

impl Still {
    /// `margin`: how far the shader may move vertices.
    pub fn new(mesh: &Mesh, margin: f32) -> Self {
        let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for v in &mesh.vertices {
            min = min.min(v.position);
            max = max.max(v.position);
        }
        Self {
            mesh: direct::Mesh::new(vec![Buffer::new(&mesh.vertices, false).into()], &mesh.indices),
            any: !mesh.indices.is_empty(),
            min: min - margin,
            max: max + margin,
        }
    }

    pub fn seen(&self, f: &Frustum) -> bool {
        self.any && f.sees_aligned(self.min, self.max)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn geometry(&self) -> &direct::Mesh {
        &self.mesh
    }

    pub fn draw(&self, pen: &mut Pen) {
        pen.draw(&self.mesh, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_culling_matches_transformed_boxes() {
        let f = Frustum::new(Mat4::perspective_rh_gl(1.2, 1.5, 0.1, 500.0) * Mat4::from_rotation_y(0.37));
        for x in -20..=20 {
            for z in -24..=2 {
                let min = vec3(x as f32, -2.0, z as f32);
                let max = min + vec3(2.0, 4.0, 0.5);
                assert_eq!(f.sees_aligned(min, max), f.sees_box([min, max], Mat4::IDENTITY));
            }
        }
    }

    #[test]
    fn sees_what_is_in_front_only() {
        let view = Mat4::perspective_rh_gl(1.0, 1.0, 1.0, 1000.0) * Mat4::look_at_rh(Vec3::ZERO, Vec3::X, Vec3::Z);
        let f = Frustum::new(view);
        assert!(f.sees_sphere(vec3(100.0, 0.0, 0.0), 1.0));
        assert!(!f.sees_sphere(vec3(-100.0, 0.0, 0.0), 1.0));
        assert!(!f.sees_sphere(vec3(100.0, 80.0, 0.0), 1.0));
        assert!(f.sees_sphere(vec3(100.0, 80.0, 0.0), 40.0));
        assert!(!f.sees_sphere(vec3(1100.0, 0.0, 0.0), 50.0));
        // a wall beside the way ahead, out of view though the ball around it is not
        let wall = |y: f32| [vec3(10.0, y, -30.0), vec3(200.0, y + 1.0, 30.0)];
        assert!(f.sees_box(wall(50.0), Mat4::IDENTITY));
        assert!(!f.sees_box(wall(130.0), Mat4::IDENTITY));
        assert!(f.sees_sphere(vec3(105.0, 130.5, 0.0), 100.0));
        assert!(!f.sees_box(wall(50.0), Mat4::from_translation(vec3(0.0, 80.0, 0.0))));
        assert!(f.sees_box(wall(130.0), Mat4::from_rotation_z(-1.5)));
    }

    /// The box stays along the map's axes when the building is turned.
    #[test]
    fn a_turned_building_is_found_by_its_box_on_the_map() {
        let points = [-1.0, 1.0].into_iter().flat_map(|x| [-10.0, 10.0].map(|y| vec3(x, y, 5.0))).chain([Vec3::ZERO]);
        let plank = Solid::new(points.collect());
        let hit = |turn: f32, x: f32, y: f32| {
            let root = Mat4::from_translation(vec3(100.0, 0.0, 0.0)) * Mat4::from_rotation_z(turn);
            plank.met(root, vec3(100.0 + x, y, 25.0), vec3(1e-6, 1e-6, -2.0))
        };
        assert_eq!(hit(0.0, 6.0, 6.0), None);
        assert!((hit(0.0, 0.5, 9.0).unwrap() - 10.0).abs() < 0.01);
        assert!((hit(std::f32::consts::FRAC_PI_4, 6.0, 6.0).unwrap() - 10.0).abs() < 0.01);
        assert_eq!(hit(std::f32::consts::FRAC_PI_4, 9.0, 0.0), None);
    }
}
