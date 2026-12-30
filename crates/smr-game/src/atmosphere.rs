//! Cosmetic time and weather. No simulation RNG, save data or network clock.
use crate::{Game, options::Options, project};
use macroquad::prelude::*;
use smr_game::light::SUN;
use std::f32::consts::TAU;

#[derive(Default)]
pub struct Sky {
    seconds: f32,
    phase: f32,
    night: f32,
    gold: f32,
    pub previous: [f32; 3],
    pub shadow_sun: [f32; 3],
}

impl Sky {
    pub fn advance(&mut self, o: &Options, dt: f32) -> [f32; 3] {
        self.solar_step(o, dt, cfg!(target_os = "macos") && smr_game::native_metal())
    }

    fn solar_step(&mut self, o: &Options, dt: f32, continuous: bool) -> [f32; 3] {
        self.seconds += dt;
        let phase = match o.daylight {
            0 => 0.0,
            1 => -0.25,
            2 => 0.25,
            3 => 0.5,
            n => {
                let minutes = [3.0, 10.0, 30.0][(n - 4).min(2)];
                self.phase = (self.phase + dt / (60.0 * minutes)).fract();
                self.phase
            }
        };
        let altitude = (phase * TAU).cos();
        self.night = (0.33 - altitude * 1.6).clamp(0.0, 1.0);
        self.gold = (1.0 - altitude.abs() * 2.2).max(0.0).powi(2);
        // Update the cached atlas every eighth of a degree on Mac Metal.
        // Between refreshes, lights and contact rays still move every frame.
        let phase = if o.lighting { phase } else { 0. };
        let steps = if continuous { 2880. } else { 180. };
        self.shadow_sun = Self::direction((phase * steps).round() * TAU / steps);
        if continuous { Self::direction(phase * TAU) } else { self.shadow_sun }
    }

    fn direction(step: f32) -> [f32; 3] {
        if step == 0.0 {
            return SUN;
        }
        let heading = step + SUN[1].atan2(SUN[0]);
        let z = 0.46 + (SUN[2] - 0.46) * step.cos().abs();
        let r = (1.0 - z * z).sqrt();
        [r * heading.cos(), r * heading.sin(), z]
    }

    fn weather(&self, o: &Options) -> (usize, f32) {
        let strength = o.intensity.clamp(0.0, 1.0);
        if o.weather != 4 {
            return (o.weather, strength);
        }
        let segment = self.seconds / 65.0;
        let fade = (segment.fract().min(1.0 - segment.fract()) * 6.0).min(1.0);
        ([0, 1, 2, 1, 0, 3][segment as usize % 6], strength * fade)
    }

    pub fn draw(&self, o: &Options, game: &Game, matrix: &Mat4) {
        let (kind, strength) = self.weather(o);
        let (w, h) = (screen_width(), screen_height());
        if self.night > 0.0 {
            gradient(Color::new(0.025, 0.055, 0.19, 0.67 * self.night), Color::new(0.025, 0.07, 0.15, 0.56 * self.night));
            if o.lamps {
                for c in &game.world.cities {
                    let [x, y] = c.pos;
                    let z = game.world.height_at(c.pos) + 85.0;
                    for (dx, dy) in [(0., 0.), (110., -75.), (-85., 55.), (155., 60.)] {
                        if let Some(p) = project(matrix, vec3(x + dx, y + dy, z)) {
                            for (radius, alpha) in [(11., 0.06), (6., 0.13), (3., 0.38), (1.4, 0.95)] {
                                draw_circle(p.x, p.y, radius, Color::new(1., 0.76, 0.33, alpha * self.night));
                            }
                        }
                    }
                }
            }
        }
        if self.gold > 0.0 {
            gradient(Color::new(1., 0.52, 0.21, 0.32 * self.gold), Color::new(0.65, 0.18, 0.15, 0.08 * self.gold));
        }
        if kind == 0 || strength <= 0.0 {
            return;
        }
        let (color, opacity) = match kind {
            1 => ([0.82, 0.86, 0.87], 0.72),
            2 => ([0.11, 0.19, 0.29], 0.52),
            _ => ([0.79, 0.88, 0.97], 0.5),
        };
        let [r, g, b] = color.map(|v| v * (1.0 - 0.62 * self.night));
        let haze = opacity * strength;
        gradient(Color::new(r, g, b, haze), Color::new(r, g, b, haze * 0.34));
        if kind == 1 {
            return;
        }
        // Wrap three layers at different velocities. Hash the particle
        // index so changing density never reshuffles the visible drops.
        let count = (w * h / 1450.0).min(2200.0) as usize;
        let t = self.seconds;
        for i in 0..count {
            let mut seed = (i as u32).wrapping_mul(2654435761);
            let mut random = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed as f32 / u32::MAX as f32
            };
            let depth = 0.5 + 0.25 * (i % 3) as f32;
            let alpha = (strength * 1.3 - random()).clamp(0., 0.3) * depth;
            if alpha == 0.0 {
                continue;
            }
            let speed = depth * (0.8 + random() * 0.4);
            let (x, y) = (random() * w, random() * (h + 24.));
            if kind == 2 {
                let x = (x - 175. * speed * t).rem_euclid(w);
                let y = (y + 830. * speed * t).rem_euclid(h + 24.) - 24.;
                draw_line(x, y, x - 3. * depth, y + 14. * depth, 1., Color::new(0.78, 0.89, 1., alpha));
            } else {
                let x = (x + 35. * speed * t + 15. * (y + t * 1.6).sin()).rem_euclid(w);
                let y = (y + 74. * speed * t).rem_euclid(h + 24.) - 12.;
                draw_poly(x, y, 6, 2.1 * depth, 0., Color::new(0.94, 0.97, 1., alpha * 2.6));
            }
        }
    }
}

fn gradient(top: Color, bottom: Color) {
    let (w, h) = (screen_width(), screen_height());
    draw_mesh(&Mesh {
        vertices: vec![
            Vertex::new(0., 0., 0., 0., 0., top),
            Vertex::new(w, 0., 0., 0., 0., top),
            Vertex::new(w, h, 0., 0., 0., bottom),
            Vertex::new(0., h, 0., 0., 0., bottom),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        texture: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_cycle_wraps_and_pauses() {
        let mut sky = Sky::default();
        let mut o = Options::default();
        assert_eq!(sky.advance(&o, 0.), SUN);
        assert_eq!(sky.night, 0.);
        o.daylight = 4;
        let sunset = sky.advance(&o, 45.);
        assert_eq!(sunset, sky.advance(&o, 0.));
        assert!(sky.gold > 0.99 && sunset[2] < SUN[2]);
        let moon = sky.advance(&o, 45.);
        assert_eq!(sky.night, 1.);
        assert!((Vec3::from(moon).length() - 1.).abs() < 0.0001);
        assert_eq!(sky.advance(&o, 90.), SUN);
        o.lighting = false;
        assert_eq!(sky.advance(&o, 45.), SUN);
    }

    #[test]
    fn mac_sun_moves_between_shadow_steps_and_stops_when_paused() {
        let mut sky = Sky::default();
        let mut o = Options::default();
        o.daylight = 5;
        let next = sky.solar_step(&o, 1.0 / 120., true);
        assert_ne!(next, SUN);
        assert_eq!(sky.shadow_sun, SUN);
        sky.solar_step(&o, 0.25, true);
        assert_ne!(sky.shadow_sun, SUN);
        let next = sky.solar_step(&o, 0., true);
        assert_eq!(sky.solar_step(&o, 0., true), next);
        assert_eq!(sky.solar_step(&o, 0., false), SUN);
        o.daylight = 1;
        let dawn = sky.solar_step(&o, 0., true);
        o.daylight = 2;
        let dusk = sky.solar_step(&o, 0., true);
        assert!((Vec3::from(dawn) + Vec3::from(dusk)).truncate().length() < 0.0001);
        assert!(dawn[2] < SUN[2]);
        o.lighting = false;
        assert_eq!(sky.solar_step(&o, 0., true), SUN);
    }

    #[test]
    fn changing_weather_fades_at_transitions() {
        let mut sky = Sky::default();
        let mut o = Options::default();
        o.weather = 4;
        for expected in [0, 1, 2, 1, 0, 3, 0] {
            assert_eq!(sky.weather(&o), (expected, 0.));
            sky.advance(&o, 32.5);
            assert_eq!(sky.weather(&o), (expected, o.intensity));
            sky.advance(&o, 32.5);
        }
    }
}
