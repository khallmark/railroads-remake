//! Camera motions in logical device points. Both Apple hosts use the
//! same angular response and ray-plane anchoring.
use super::Cam;
use macroquad::miniquad::window;
use macroquad::prelude::*;

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Motion {
    pub pan: Vec2,
    pub turn: f32,
    pub zoom: f32,
    pub tilt: f32,
    pub pivot: Option<Vec2>,
    #[cfg(any(target_os = "ios", test))]
    pub tap: Option<Vec2>,
}

/// Keep full speed on the dominant axis. The other component starts at
/// zero 10 degrees off-axis and reaches its full speed on a diagonal.
pub(super) fn orbit_delta(shift: Vec2) -> Vec2 {
    let slope = 10f32.to_radians().tan();
    let along = |a: f32, b: f32| {
        let minor = (a.abs() - b.abs() * slope) / (1. - slope);
        minor.clamp(0., a.abs()).copysign(a)
    };
    vec2(along(shift.x, shift.y), along(shift.y, shift.x))
}

pub(super) fn orient(cam: &mut Cam, motion: Motion, limit: f32) {
    if motion.turn != 0. {
        cam.turn(motion.turn);
    }
    if motion.tilt != 0. {
        cam.tilt(motion.tilt);
    }
    if motion.zoom != 0. {
        // Otherwise Cam::glide derives a new pitch from distance next frame.
        cam.manual_pitch = true;
        cam.dist = (cam.dist * (-motion.zoom).exp()).clamp(super::DIST[0], limit);
        cam.goal.1 = cam.dist;
    }
}

impl Motion {
    pub fn orbit(&mut self, shift: Vec2) {
        if self.zoom != 0. {
            return;
        }
        let delta = orbit_delta(shift);
        self.turn += delta.x * 0.5f32.to_radians();
        self.tilt += delta.y * 0.004;
    }
    pub fn pinch(&mut self, scale: f32, pivot: Vec2) {
        if !scale.is_finite() || scale <= 0. || scale == 1. {
            return;
        }
        if self.zoom == 0. {
            *self = Self { pivot: Some(pivot), ..Self::default() };
        }
        self.zoom += scale.ln();
    }
    pub fn apply(self, cam: &mut Cam, limit: f32, half: f32) {
        let m = self;
        if m.pan == Vec2::ZERO && m.zoom == 0. {
            orient(cam, m, limit);
            return;
        }
        let k = window::native_dpi_scale() / window::dpi_scale();
        let size = vec2(screen_width(), screen_height());
        let anchor = |cam: &Cam, p: Vec2| {
            let (a, d) = super::mouse_ray(&cam.camera().matrix(), p, size);
            (d.z < -0.05).then(|| (a + d * ((cam.target.z - a.z) / d.z)).truncate())
        };
        let pivot = m.pivot.map_or(size * 0.5, |p| p * k);
        let before = anchor(cam, pivot - m.pan * k);
        orient(cam, m, limit);
        if let (Some(a), Some(b)) = (before, anchor(cam, pivot)) {
            cam.goal.0 = (cam.target.truncate() + a - b).clamp(Vec2::splat(-half), Vec2::splat(half));
            cam.target = cam.goal.0.extend(cam.target.z);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinch_clears_orbit_and_keeps_its_anchor() {
        let mut m = Motion::default();
        m.orbit(vec2(15., 30.));
        assert!(m.turn > 0. && m.tilt > 0.);
        m.pinch(1.2, Vec2::X);
        m.orbit(Vec2::ONE);
        m.pinch(1.25, Vec2::Y);
        assert_eq!((m.turn, m.tilt, m.pivot), (0., 0., Some(Vec2::X)));
        assert!((m.zoom.exp() - 1.5).abs() < 0.0001);
    }
}
