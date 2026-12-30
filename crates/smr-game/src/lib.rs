//! Playable slice of Sid Meier's Railroads! rebuilt on the original game data.

pub mod actors;
pub mod ai;
pub mod ani;
pub mod anim;
pub mod assets;
pub mod bigmap;
pub mod cities;
pub mod clouds;
pub mod clutter;
mod crew;
pub mod cues;
mod curve;
pub mod dds;
pub mod decor;
pub mod depots;
#[cfg_attr(target_vendor = "apple", path = "direct_apple.rs")]
pub mod direct;
pub mod draws;
#[cfg(target_vendor = "apple")]
pub mod driver;

/// All render paths use the driver fixed at startup, never a pending preference.
#[inline]
pub fn native_metal() -> bool {
    #[cfg(target_vendor = "apple")]
    return driver::is_metal();
    #[cfg(not(target_vendor = "apple"))]
    false
}
pub mod earthworks;
pub mod economy;
pub mod events;
pub mod far;
pub mod fields;
pub mod files;
pub mod film;
pub mod frustum;
#[cfg(test)]
mod fuzz;
pub mod fx;
pub mod gait;
pub mod game;
mod geography;
pub mod goals;
pub mod health;
pub mod industries;
pub mod installers;
pub mod keys;
pub mod landscape;
pub mod lang;
pub mod letters;
pub mod light;
pub mod lists;
pub mod locate;
pub mod maps;
pub mod meshes;
pub mod mirror;
pub mod missing;
pub mod model;
pub mod network;
pub mod now;
pub mod parallel;
pub mod passes;
pub mod people;
pub mod players;
pub mod producers;
pub mod puffs;
pub mod render_model;
pub mod rules;
pub mod scene3d;
mod sliding;
pub mod stands;
pub mod steel;
pub mod stocks;
pub mod structures;
pub mod tables;
pub mod tally;
pub mod terrain_mat;
pub mod tga;
pub mod towns;
pub mod traffic;
pub mod train;
mod wagon_model;
pub mod wagons;
pub mod ways;
pub mod works;
pub mod world;
pub mod worth;
pub mod yards;
