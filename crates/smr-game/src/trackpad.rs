//! Click-drag on bare ground. A click without movement still selects on release.
use macroquad::prelude::*;

#[derive(Default)]
pub struct Drag {
    last: Option<Vec2>,
    moved: bool,
}

impl Drag {
    pub fn start(&mut self, at: Vec2) {
        self.last = Some(at);
        self.moved = false;
    }

    pub fn step(&mut self, at: Vec2, enabled: bool, down: bool) -> Vec2 {
        let Some(prev) = self.last else { return Vec2::ZERO };
        if !enabled {
            *self = Self::default();
            return Vec2::ZERO;
        }
        let delta = at - prev;
        self.moved |= delta.length_squared() > 25.;
        if self.moved {
            self.last = Some(at);
        }
        if !down {
            self.last = None;
        }
        if self.moved { delta } else { Vec2::ZERO }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_pointer_and_short_click_do_not_pan() {
        let mut d = Drag::default();
        assert_eq!(d.step(vec2(90., 0.), true, false), Vec2::ZERO);
        d.start(Vec2::ZERO);
        assert_eq!(d.step(vec2(2., 2.), true, false), Vec2::ZERO);
        assert!(!d.moved);
    }
    #[test]
    fn drag_keeps_the_first_delta_and_cannot_turn_back_into_a_click() {
        let mut d = Drag::default();
        d.start(Vec2::ZERO);
        assert_eq!(d.step(vec2(4., 0.), true, true), Vec2::ZERO);
        assert_eq!(d.step(vec2(8., 0.), true, true), vec2(8., 0.));
        assert_eq!(d.step(Vec2::ZERO, true, false), vec2(-8., 0.));
        assert!(d.moved);
        d.start(Vec2::ONE);
        assert_eq!(d.step(vec2(60., 10.), false, true), Vec2::ZERO);
        assert!(!d.moved);
    }
}
