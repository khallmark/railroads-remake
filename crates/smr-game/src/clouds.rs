//! The layer of clouds (drawn): a sheet high over the map. Its
//! shadows wander over the ground, and it is seen itself for a while when the camera goes far out.

use crate::world::{SPACING, World};
use anyhow::Result;
use macroquad::prelude::*;
use std::path::Path;

const HIGH: f32 = 3500.0;
/// The sheet reaches twice as far as the ground; its picture repeats 8 times across it on the
/// game's own maps.
const SPAN: f32 = 2.0 * 600.0 * SPACING / 8.0;

/// The place in the picture of what is over `at` after `time` seconds: it drifts east and a
/// little to the north.
fn picture_at(at: Vec2, time: f32) -> Vec2 {
    vec2(at.x, -at.y) / SPAN + vec2(-(time / 150.0).fract(), (time / 700.0).fract())
}

pub struct Clouds {
    pub picture: Texture2D,
    /// From the middle of the sheet to its edges.
    reach: f32,
    /// How much of them is left to see: it goes in ten seconds of looking at them from above,
    /// and comes back in ten closer to the ground.
    left: f32,
}

impl Clouds {
    pub fn new(install: &Path, world: &World) -> Result<Self> {
        let picture = crate::scene3d::load_dds(&crate::files::file(install, "Assets/Terrain/Clouds/clouds2.dds"), true)?;
        Ok(Self { picture, reach: (world.grid - 1) as f32 * SPACING, left: 0.0 })
    }

    /// For a picture taken from the sun with `view`: what to take a place in it (-1 to 1, and 1)
    /// by for the place in the picture of the clouds.
    pub fn over(view: Mat4, time: f32) -> [Vec3; 2] {
        let (back, sun) = (view.inverse(), Vec3::from(crate::light::direction()));
        let at = |x: f32, y: f32| {
            let p = back.project_point3(vec3(x, y, 0.0));
            picture_at((p + sun * ((HIGH - p.z) / sun.z)).truncate(), time)
        };
        let o = at(0.0, 0.0);
        let (x, y) = (at(1.0, 0.0) - o, at(0.0, 1.0) - o);
        [vec3(x.x, y.x, o.x), vec3(x.y, y.y, o.y)]
    }

    /// The place in the picture of the middle of the map after `time` seconds; the picture spans
    /// 9600, to the east and to the south.
    pub fn drift(time: f32) -> Vec2 {
        picture_at(Vec2::ZERO, time)
    }

    /// The clouds themselves, over everything else, for a camera at `eye`.
    pub fn draw(&mut self, eye: Vec3, time: f32, dt: f32) {
        let k = ((eye.z - 150.0 - 5000.0) / 300.0).clamp(0.0, 1.0);
        let step = if k > 0.0 { -dt } else { dt };
        self.left = (self.left + step * 0.1).clamp(0.0, 1.0);
        if k * self.left == 0.0 {
            return;
        }
        let corner = |x: f32, y: f32| {
            let uv = picture_at(vec2(x, y), time);
            Vertex::new(x, y, HIGH, uv.x, uv.y, Color::new(1.0, 1.0, 1.0, k * self.left))
        };
        let far = self.reach;
        draw_mesh(&Mesh {
            vertices: vec![corner(-far, -far), corner(far, -far), corner(far, far), corner(-far, far)],
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: Some(self.picture.clone()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_of_clouds_fall_away_from_the_sun() {
        let sun = Vec3::from(crate::light::SUN);
        let centre = vec3(1200.0, -3400.0, 750.0);
        let view = Mat4::orthographic_rh_gl(-4000.0, 4000.0, -4000.0, 4000.0, 200.0, 20_000.0)
            * Mat4::look_at_rh(centre + sun * 10_000.0, centre, Vec3::Z);
        let [u, v] = Clouds::over(view, 1000.0);
        for cloud in [vec2(3000.0, -2000.0), vec2(-500.0, -5000.0)] {
            let shade = cloud.extend(HIGH) - sun * ((HIGH - 700.0) / sun.z);
            let p = view.project_point3(shade).truncate().extend(1.0);
            assert!(vec2(u.dot(p), v.dot(p)).distance(picture_at(cloud, 1000.0)) < 1e-3);
        }
        // the picture repeats every 9600, and what is there drifts 64 a second to the east
        assert!((picture_at(vec2(9600.0, 0.0), 0.0) - picture_at(Vec2::ZERO, 0.0)).distance(Vec2::X) < 1e-4);
        assert!((picture_at(vec2(64.0, 0.0), 1.0).x - picture_at(Vec2::ZERO, 0.0).x).abs() < 1e-5);
    }
}
