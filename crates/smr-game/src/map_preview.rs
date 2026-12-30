//! Scenario Setup uses the playable square of the generated world. The stock
//! thumbnails already contain buildings at the original sites.
use crate::ui::{self, Face};
use macroquad::prelude::*;
use smr_game::landscape::Layout;
use smr_game::world::{SPACING, World};
use std::path::Path;
use std::thread::JoinHandle;

const SIDE: u16 = 512;

/// The authored picture only describes the fixed scenario at its original size.
pub fn artwork<T>(layout: Layout, thumb: Option<T>) -> Option<T> {
    thumb.filter(|_| layout.size == 0 && !layout.land && !layout.cities && !layout.manhattan && !layout.regional)
}

struct Picture<T> {
    terrain: T,
    cities: Vec<(Vec2, String)>,
}

// Use the same north-up projection as the HUD minimap.
fn project([x, y]: [f32; 2], half: f32) -> Vec2 {
    (vec2(x, -y) / half + Vec2::ONE) * 0.5
}

fn generate(world: &World) -> Picture<Vec<u8>> {
    let half = world.map_half();
    let cities = world.cities.iter().map(|c| (project(c.pos, half), c.name.clone())).collect();
    let mut terrain = Vec::with_capacity(4 * usize::from(SIDE).pow(2));
    let side = f32::from(SIDE);
    for row in 0..SIDE {
        for col in 0..SIDE {
            let p = (vec2(col as f32, row as f32) + 0.5) / side;
            let [x, y] = world.to_grid([(2. * p.x - 1.) * half, (1. - 2. * p.y) * half]).map(|v| v.round() as usize);
            let i = world.index(x, y);
            let depth = world.water_level(x, y) - world.heights[i];
            let rgb = if depth >= 0. {
                let [shallow, deep] = world.water_colors.map(|c| Vec3::from(c.map(f32::from)));
                shallow.lerp(deep, (depth / 380.).clamp(0., 1.).sqrt())
            } else {
                // Relief from the filtered heights, lit from the northwest.
                let ground = match smr_game::terrain_mat::material_of(world.material[i]) {
                    5..=7 => vec3(224., 206., 152.),
                    8..=10 | 18..=23 => vec3(156., 149., 131.),
                    11..=12 => vec3(244., 245., 233.),
                    13..=17 | 28..=37 => vec3(195., 155., 110.),
                    24 => vec3(88., 126., 72.),
                    _ => vec3(163., 182., 103.),
                };
                let h = |x, y| world.heights[world.index(x, y)];
                let dx = h((x + 1).min(world.grid - 1), y) - h(x.saturating_sub(1), y);
                let dy = h(x, (y + 1).min(world.grid - 1)) - h(x, y.saturating_sub(1));
                let normal = vec3(dx, dy, 2. * SPACING).normalize();
                let light = normal.dot(vec3(0.5, 0.5, 0.707));
                let tint = Vec3::from(world.tint[i].map(f32::from)) / 255.;
                ground * (0.48 + 0.78 * light.max(0.)) * (0.4 + 0.6 * tint)
            };
            terrain.extend(rgb.to_array().map(|v| v as u8));
            terrain.push(255);
        }
    }
    Picture { terrain, cities }
}

fn hovered(cities: &[(Vec2, String)], r: Rect, mouse: Vec2) -> Option<usize> {
    if !r.contains(mouse) {
        return None;
    }
    cities
        .iter()
        .enumerate()
        .map(|(i, (p, _))| (i, (r.point() + *p * r.size()).distance_squared(mouse)))
        .filter(|(_, d)| *d <= 10. * 10.)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

impl Picture<Texture2D> {
    fn draw(&self, r: Rect, mouse: Vec2) {
        draw_texture_ex(&self.terrain, r.x, r.y, WHITE, DrawTextureParams { dest_size: Some(r.size()), ..Default::default() });
        let at = |p: Vec2| r.point() + p * r.size();
        let closest = hovered(&self.cities, r, mouse);
        let ink = Color::from_rgba(40, 31, 24, 255);
        for (p, _) in &self.cities {
            let p = at(*p);
            draw_circle(p.x, p.y + 1., 5., ink);
            draw_circle(p.x, p.y, 4.5, Color::from_rgba(255, 238, 175, 255));
            draw_circle(p.x, p.y, 3., Color::from_rgba(143, 45, 25, 255));
        }
        if let Some(i) = closest {
            let (p, name) = &self.cities[i];
            let center = at(*p);
            draw_circle_lines(center.x, center.y, 8., 2., ink);
            draw_circle_lines(center.x, center.y, 7., 2., YELLOW);
            let w = ui::said(name, 16., Face::Bold) + 18.;
            let x = (center.x - w * 0.5).clamp(r.x, (r.right() - w).max(r.x));
            let y = if center.y < r.y + 42. { center.y + 14. } else { center.y - 41. };
            draw_rectangle(x, y, w, 26., ink);
            ui::say(name, x + 9., y + 18., 16., Face::Bold, WHITE);
        }
    }
}

type Key = (String, Layout);
type Job = JoinHandle<anyhow::Result<Picture<Vec<u8>>>>;

#[derive(Default)]
pub struct Preview {
    pending: Option<(Key, Job)>,
    cache: Vec<(Key, Option<Picture<Texture2D>>)>,
}

impl Preview {
    /// Run just one generator at a time. A late result can populate the cache
    /// but only a picture matching the current selection is ever displayed.
    pub fn draw(&mut self, install: &Path, folder: &str, layout: Layout, r: Rect, mouse: Vec2) -> bool {
        if self.pending.as_ref().is_some_and(|(_, job)| job.is_finished()) {
            let (key, job) = self.pending.take().unwrap();
            let picture = job
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("preview worker stopped")))
                .map_err(|e| eprintln!("Preview of {}: {e:#}", key.0))
                .ok()
                .map(|p| Picture { terrain: Texture2D::from_rgba8(SIDE, SIDE, &p.terrain), cities: p.cities });
            // Three sizes with both choices of city placement.
            if self.cache.len() == 6 {
                self.cache.remove(0);
            }
            self.cache.push((key, picture));
        }
        let hit = self.cache.iter().find(|((id, l), _)| id == folder && *l == layout);
        if let Some((_, Some(picture))) = hit {
            picture.draw(r, mouse);
            return true;
        }
        if hit.is_none() && self.pending.is_none() {
            let root = install.to_owned();
            let id = folder.to_owned();
            let job = std::thread::spawn(move || World::load_layout(&root, &id, layout).map(|w| generate(&w)));
            self.pending = Some(((folder.to_owned(), layout), job));
        }
        draw_rectangle(r.x, r.y, r.w, r.h, ui::DARK);
        let message = if hit.is_some() { "Preview unavailable" } else { "Drawing map..." };
        ui::bright(message, ui::middle(message, 14., Face::Bold, r.x, r.w), r.y + r.h * 0.5);
        hit.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn north_is_up_and_the_playable_square_fills_the_preview() {
        for half in [13440., 20160., 26880.] {
            assert_eq!(project([-half, half], half), Vec2::ZERO);
            assert_eq!(project([0., 0.], half), Vec2::splat(0.5));
            assert_eq!(project([half, -half], half), Vec2::ONE);
        }
    }

    #[test]
    fn only_the_unmodified_map_uses_its_artwork() {
        let original = Layout::default();
        assert_eq!(artwork(original, Some(1)), Some(1));
        assert_eq!(artwork(original, None::<u8>), None);
        for size in 0..smr_game::bigmap::SIZES {
            let layout = Layout { size, ..original };
            assert_eq!(artwork(layout, Some(1)), (size == 0).then_some(1));
            assert_eq!(artwork(layout.with_enhanced_sites("US_East", true), Some(1)), None);
            assert_eq!(artwork(Layout { land: true, ..layout }, Some(1)), None);
            assert_eq!(artwork(Layout { cities: true, ..layout }, Some(1)), None);
        }
    }

    #[test]
    fn hover_selects_the_nearest_marker_only_inside_the_preview() {
        let r = Rect::new(20., 40., 200., 100.);
        let cities = [(vec2(0., 0.5), "A".into()), (vec2(0.06, 0.5), "B".into())];
        assert_eq!(hovered(&cities, r, vec2(24., 90.)), Some(0));
        assert_eq!(hovered(&cities, r, vec2(28., 90.)), Some(1));
        assert_eq!(hovered(&cities, r, vec2(19., 90.)), None);
        assert_eq!(hovered(&cities, r, vec2(32., 101.)), None);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn preview_matches_launch_for_both_placements_at_every_size() {
        let install = smr_game::world::install_dir();
        for size in 0..smr_game::bigmap::SIZES {
            for enhanced in [false, true] {
                let layout = Layout { size, seed: 2741, ..Layout::default() }.with_enhanced_sites("US_East", enhanced);
                let preview = generate(&World::load_layout(&install, "US_East", layout).unwrap());
                let launched = World::load_layout(&install, "US_East", layout).unwrap();
                assert_eq!(preview.cities.len(), launched.cities.len());
                for ((p, name), city) in preview.cities.iter().zip(&launched.cities) {
                    assert_eq!(name, &city.name);
                    let [x, y] = launched.to_grid(city.pos);
                    let grid = (launched.grid - 1) as f32;
                    let expected = (vec2(x, y) / grid - 0.15) / 0.7;
                    assert!(p.distance(expected) < 0.00001, "{name}, {size}, {enhanced}");
                }
            }
        }
    }
}
