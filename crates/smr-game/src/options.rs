//! The options screen (`Options Menu`; sections, titles and help lines from the original). Only
//! settings this game has: Game (auto save, everyone's floating text, metric), Controls
//! (scroll speeds), Graphics (window and how much is drawn how well), Sound (mute and volumes),
//! Alerts, Keyboard and Mods. Stored as JSON next to the saves; the original keeps them under the keys
//! AutosaveEnabled, MasterVolume, …

use crate::droplist::{self, DropList};
use crate::field::{self, Sel};
use crate::pace::get_time;
use crate::{enter_pressed, focus, held, hold, is_key_pressed, is_mouse_button_pressed, keys_struck, mouse_position};
use crate::{screen, tips, ui};
use macroquad::prelude::*;
use serde::{Deserialize, Serialize};
#[cfg(target_vendor = "apple")]
use smr_game::driver::Driver;
use smr_game::files::Mod;
use smr_game::keys::{self, Chord};

// Keep the numeric preference readable in both directions with older builds.
mod focus_setting {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        Ok(f32::deserialize(d)? > 0.)
    }

    pub fn serialize<S: Serializer>(enabled: &bool, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f32(f32::from(*enabled))
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Whose defaults the file began with: 0 ours, 1 the original's.
    #[serde(default)]
    defaults: u8,
    /// Name in the Hall of Fame; at first the computer's, as in the original.
    pub player_name: String,
    pub auto_save: bool,
    pub check_updates: bool,
    pub all_floats: bool,
    pub metric: bool,
    pub mouse_scroll: f32,
    pub key_scroll: f32,
    /// How far the camera goes out: as in the original, twice as far, or until the whole map is seen.
    pub zoom_out: u8,
    pub full_screen: bool,
    pub ui_scale: u16,
    pub lighting: bool,
    pub daylight: usize,
    pub weather: usize,
    pub intensity: f32,
    pub lamps: bool,
    pub anisotropy: u8,
    pub mirror_quality: usize,
    pub fxaa: bool,
    #[serde(rename = "focus_blur", with = "focus_setting")]
    pub depth_of_field: bool,
    pub motion_blur: f32,
    pub fog: f32,
    pub volumetrics: usize,
    /// Straight to the main menu (the original's SkipOpeningMovies, which only its Settings.ini has).
    pub skip_opening: bool,
    /// Since 1.1 (SkipEraIntro, CopyConsists, CloudsDisabled).
    pub skip_era: bool,
    pub copy_consists: bool,
    pub no_clouds: bool,
    /// Whether water mirrors what stands by it (EnableReflections, which only the original's
    /// Settings.ini has).
    pub reflections: bool,
    #[cfg(target_os = "macos")]
    pub ray_water: bool,
    #[cfg(target_os = "macos")]
    pub ray_ao: bool,
    #[cfg(target_os = "macos")]
    pub ray_shadows: bool,
    /// Size of the window when it opens, and how many samples make a dot of it (0: one).
    pub window: (u32, u32),
    pub samples: i32,
    /// Older GL defaults should not turn MSAA on for existing Metal players.
    pub metal_samples: i32,
    #[cfg(target_vendor = "apple")]
    #[serde(default, deserialize_with = "Driver::read", skip_serializing_if = "Option::is_none")]
    pub driver: Option<Driver>,
    /// None preserves the original per-driver backing scale on iPad.
    #[cfg(any(target_os = "ios", test))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retina: Option<bool>,
    /// Texture, Shadow and Shader Quality from 0 to 2, Tree Density from 0 to 3.
    pub textures: u8,
    pub shadows: u8,
    pub shaders: u8,
    pub trees: u8,
    pub mute: bool,
    pub master: f32,
    pub sfx: f32,
    pub music: f32,
    pub interface: f32,
    pub ambience: f32,
    /// Windows that open by themselves: new train, newspaper, fastest train, objective, auctions.
    pub alerts: [bool; 5],
    /// Last choices of the Scenario Setup screen (the original's LastScenarioName, LastDifficulty,
    /// LastRoutingDifficulty, LastNumAIPlayers).
    pub last_scenario: String,
    pub last_difficulty: usize,
    pub last_routing: usize,
    pub last_ai: usize,
    /// Numbers of the eras (LastStartYearIndex, LastEndYearIndex).
    pub last_start: usize,
    pub last_end: usize,
    pub last_land: bool,
    pub last_cities: bool,
    pub last_size: u8,
    pub last_original_sites: bool,
    /// The rules of the game begun last (ours).
    pub last_rules: smr_game::rules::Rules,
    /// What the list of engines shows (ours).
    pub engines: crate::enginesui::Filter,
    /// Mods whose switch is not as they come (`files::Mod::id`), in order.
    pub mods_turned: Vec<String>,
}

/// As the original starts: it scrolls 500 a second by keys and by the edge, and every
/// volume is full. What it draws how well goes by the card (`RRT_DriverSettings.xml`), and these
/// are its choices for those with pixel shaders 3.0; only the edges it leaves as they are.
impl Default for Options {
    fn default() -> Self {
        Self {
            defaults: 1,
            player_name: "Player".into(),
            auto_save: true,
            check_updates: true,
            all_floats: false,
            metric: false,
            mouse_scroll: 1.0 / 3.0,
            key_scroll: 1.0 / 7.0,
            zoom_out: 0,
            full_screen: false,
            ui_scale: 0,
            lighting: true,
            daylight: 0,
            weather: 0,
            intensity: 0.65,
            lamps: true,
            anisotropy: 1,
            mirror_quality: 0,
            fxaa: false,
            depth_of_field: false,
            motion_blur: 0.0,
            fog: 0.0,
            volumetrics: 0,
            skip_opening: false,
            skip_era: false,
            copy_consists: true,
            no_clouds: false,
            reflections: true,
            #[cfg(target_os = "macos")]
            ray_water: false,
            #[cfg(target_os = "macos")]
            ray_ao: false,
            #[cfg(target_os = "macos")]
            ray_shadows: false,
            window: (1280, 900),
            samples: 4,
            metal_samples: 0,
            #[cfg(target_vendor = "apple")]
            driver: None,
            #[cfg(any(target_os = "ios", test))]
            retina: None,
            textures: 2,
            shadows: 2,
            shaders: 1,
            trees: 3,
            mute: false,
            master: 1.0,
            sfx: 1.0,
            music: 1.0,
            interface: 1.0,
            ambience: 1.0,
            alerts: [true; 5],
            last_scenario: String::new(),
            last_difficulty: 1,
            last_routing: 1,
            last_ai: 0,
            last_start: 0,
            last_end: 0,
            last_land: false,
            last_cities: false,
            last_size: 0,
            last_original_sites: false,
            last_rules: Default::default(),
            engines: Default::default(),
            mods_turned: Vec::new(),
        }
    }
}

/// Seconds between auto saves and how many files they go to in turn (`AutosaveInterval (in
/// minutes)` 1, `MaxAutosaves` 5).
pub const AUTOSAVE_SECONDS: f64 = 60.0;
pub const AUTOSAVES: usize = 5;

impl Options {
    #[cfg(target_vendor = "apple")]
    fn selected_driver(&self) -> Driver {
        self.driver.filter(|d| Driver::choices().contains(d)).unwrap_or_else(Driver::active)
    }

    #[cfg(target_vendor = "apple")]
    pub fn replacement(&self, before: &Self) -> Option<Driver> {
        let next = self.selected_driver();
        #[cfg(target_os = "ios")]
        let resize = self.retina != before.retina;
        #[cfg(not(target_os = "ios"))]
        let resize = false;
        let format = cfg!(target_os = "macos") && next != Driver::Metal && self.samples != before.samples;
        (next != Driver::active() || resize || format).then_some(next)
    }

    /// Bits read by the contact visibility pass in contacts.metal.
    #[cfg(target_os = "macos")]
    pub fn contact_mask(&self) -> u8 {
        u8::from(self.ray_ao) | (u8::from(self.ray_shadows) << 1)
    }

    fn aa(&self) -> i32 {
        if smr_game::native_metal() { self.metal_samples } else { self.samples }
    }

    fn path() -> std::path::PathBuf {
        crate::save_dir().join("options.json")
    }

    pub fn load() -> Self {
        let mut o = std::fs::read(Self::path()).ok().and_then(|b| Self::read(&b)).unwrap_or_default();
        // `--graphics A,B,C,D,E,F`: another Shader, Shadow and Texture Quality, Tree Density,
        // number of samples, and whether water mirrors (checks)
        let args: Vec<String> = std::env::args().collect();
        if let Some(list) = args.iter().position(|a| a == "--graphics").and_then(|i| args.get(i + 1)) {
            let n: Vec<u8> = list.split(',').filter_map(|n| n.parse().ok()).collect();
            for (to, from) in [&mut o.shaders, &mut o.shadows, &mut o.textures, &mut o.trees].into_iter().zip(&n) {
                *to = *from;
            }
            o.samples = n.get(4).map_or(o.samples, |&n| n.into());
            o.reflections = n.get(5).map_or(o.reflections, |&n| n > 0);
        }
        o
    }

    /// What a file from before the original's defaults has at ours becomes the original's.
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut o: Self = serde_json::from_slice(bytes).ok()?;
        if o.defaults == 0 {
            let new = Self::default();
            for (v, ours, now) in [
                (&mut o.mouse_scroll, 0.5, new.mouse_scroll),
                (&mut o.key_scroll, 0.5, new.key_scroll),
                (&mut o.sfx, 0.8, new.sfx),
                (&mut o.music, 0.5, new.music),
                (&mut o.interface, 0.8, new.interface),
                (&mut o.ambience, 0.8, new.ambience),
            ] {
                if *v == ours {
                    *v = now;
                }
            }
            o.defaults = new.defaults;
        }
        Some(o)
    }

    /// As the screen opens: notes how large the window is now and gives what Cancel goes back to.
    pub fn open(&mut self) -> Self {
        if !self.full_screen {
            self.window = screen::window_size();
        }
        let snapshot = self.clone();
        #[cfg(target_vendor = "apple")]
        if self.selected_driver() != Driver::active() {
            self.driver = Some(Driver::active());
        }
        snapshot
    }

    /// Back to `was`, the window with it.
    pub fn restore(&mut self, was: Self) {
        if !was.full_screen && !self.full_screen && was.window != self.window {
            screen::set_window_size(was.window);
        }
        *self = was;
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(p, b);
        }
    }

    /// Scroll speeds in units a second, slider 0..1.
    pub fn key_speed(v: f32) -> f32 {
        250.0 + v * 1750.0
    }

    pub fn mouse_speed(v: f32) -> f32 {
        250.0 + v * 750.0
    }

    /// Gains of effects, music, interface and ambience after master and mute.
    pub fn gains(&self) -> [f32; 4] {
        let m = self.master();
        [self.sfx, self.music, self.interface, self.ambience].map(|k| m * k)
    }

    /// Loudness of all of it, and of films.
    pub fn master(&self) -> f32 {
        if self.mute { 0.0 } else { self.master }
    }
}

/// Places in [`Options::alerts`]; newspapers, records and objectives go by `events::Paper`.
pub const NEW_TRAIN: usize = 0;
pub const AUCTIONS: usize = 4;

/// The alert groups: the original's Recommended is new and fastest trains only.
const GROUPS: [(&str, Option<[bool; 5]>); 4] =
    [("All", Some([true; 5])), ("Recommended", Some([true, false, true, false, false])), ("Custom", None), ("None", Some([false; 5]))];

enum Row {
    Check(&'static str, &'static str, fn(&mut Options) -> &mut bool),
    Slider(&'static str, &'static str, fn(&mut Options) -> &mut f32),
    Text(&'static str, &'static str, fn(&mut Options) -> &mut String),
    /// One of a list: what there is, which of them it is, and taking another.
    Choice(&'static str, &'static str, fn(&Options) -> Vec<String>, fn(&Options) -> usize, fn(&mut Options, usize)),
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| s.to_string()).collect()
}

const QUALITY: [&str; 3] = ["Low", "Medium", "High"];

/// Sizes for the window: those of common screens that are no larger than this one, from the
/// original's least on, and what it has now.
#[cfg(not(target_os = "ios"))]
fn sizes(o: &Options) -> Vec<(u32, u32)> {
    let screen = screen::for_list();
    // the game takes the whole screen as it is
    if o.full_screen {
        return vec![screen::pixels()];
    }
    let mut all: Vec<_> =
        screen::COMMON.into_iter().filter(|s| s.0 <= screen.0 && s.1 <= screen.1).chain([screen::window_size()]).collect();
    all.sort();
    all.dedup();
    all
}

/// Samples a dot may have on this card.
fn samples() -> Vec<i32> {
    if smr_game::native_metal() {
        // SAFETY: UI is drawn on the thread that owns this device.
        let ctx = unsafe { get_internal_gl() }.quad_context;
        return [0, 2, 4, 8].into_iter().filter(|&n| n == 0 || ctx.supports_sample_count(n)).collect();
    }
    // Both UIKit GL drawables are single-sample, even when the device
    // supports multisample offscreen buffers.
    if cfg!(target_os = "ios") {
        return vec![0];
    }
    let most = screen::card_number(screen::MAX_SAMPLES);
    [0, 2, 4, 8].into_iter().filter(|&n| n <= most).collect()
}

thread_local! {
    static UI: std::cell::Cell<State> = const { std::cell::Cell::new(State { tab: 0, typing: None, sel: Sel::new(0, 0), action: 0, hot: false, group: 0, key_top: 0, at: None, list: DropList::SHUT, top: 0, away: false, round: 0, ask: Ask::Nothing }) };
}

/// The open screen: its section, the text row typed in and what is selected of it, the action chosen, whether its new key is
/// waited for, the row whose drop-down box has the keys with its list, and the question over it all.
#[derive(Clone, Copy)]
struct State {
    tab: usize,
    typing: Option<usize>,
    sel: Sel,
    action: usize,
    hot: bool,
    group: usize,
    key_top: usize,
    at: Option<usize>,
    list: DropList,
    /// Mods scrolled away.
    top: usize,
    /// Another window is in front of the game's.
    away: bool,
    /// How often mods had been unpacked when the list was made.
    round: u32,
    ask: Ask,
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Nothing,
    /// The key is another action's.
    Key(Chord),
    ResetKeys,
    WriteFailed,
    Reset,
    WasReset,
    /// Keep the window's new size? Else, and after ten seconds, it gets this one back.
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    Size((u32, u32), f64),
    #[cfg(not(target_vendor = "apple"))]
    Restart,
    NoFolder,
    /// What is wrong with an installer among the mods.
    Trouble(&'static str),
}

impl Ask {
    /// The question and its buttons; one of them alone when it is only to be read.
    fn text(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Ask::Nothing => ("", &["OK"]),
            Ask::Key(_) => ("This key is mapped to another action. Do you want to change it?", &["Yes", "No"]),
            Ask::ResetKeys => ("Restore all keyboard shortcuts? Other options will stay unchanged.", &["Yes", "No"]),
            Ask::WriteFailed => ("Could not save KeyMap.xml. Check the game folder in Documents and try again.", &["OK"]),
            Ask::Reset => ("Are you certain you want to reset all values to their defaults?", &["Yes", "No"]),
            Ask::WasReset => ("Game options have been reset to their default values.", &["OK"]),
            Ask::Size(..) => ("Keep this resolution?", &["Yes", "No"]),
            #[cfg(not(target_vendor = "apple"))]
            Ask::Restart => ("You must restart the game for this change to take effect.", &["OK"]),
            Ask::NoFolder => (NO_FOLDER, &["OK"]),
            Ask::Trouble(why) => (why, &["OK"]),
        }
    }

    fn window(self) -> ui::Popup {
        let (text, buttons) = self.text();
        if let Ask::Key(new) = self {
            let names = keys::taken(UI.get().action, new).into_iter().map(|i| keys::COMMANDS[i].1).collect::<Vec<_>>().join(", ");
            let question = format!("{} is assigned to {}. Move it to {}?", keys::display(new), names, keys::COMMANDS[UI.get().action].1);
            return ui::Popup::new(&question, buttons, false).moved("Key conflict", Vec2::from(mouse_position()));
        }
        // each question is a window of its own
        ui::Popup::new(text, buttons, false).moved(text, Vec2::from(mouse_position()))
    }
}

/// Longest player name (for it).
const NAME_LEN: usize = 20;

type Section = (&'static str, &'static [Row]);

const SECTIONS: [Section; 9] = [
    (
        "Game",
        &[
            Row::Text("Player Name", "Your personal name.", |o| &mut o.player_name),
            Row::Check("Auto Save", "If selected, the game will automatically save every few minutes.", |o| &mut o.auto_save),
            Row::Check(
                "Skip Era Introduction",
                "If selected, the era introduction that appears at the beginning of single player scenarios will not be displayed.",
                |o| &mut o.skip_era,
            ),
            Row::Check("Use Metric System", "If selected, units of measure and distance will be displayed using the metric system.", |o| {
                &mut o.metric
            }),
            Row::Check(
                "Copy Consist Changes to Following Stops",
                "If selected, cars added or removed from a consist will be reflected in subsequent stops in the route.",
                |o| &mut o.copy_consists,
            ),
            // gone in 1.1
            Row::Check(
                "Show All Players Floating Text",
                "If selected, you will see information about other player's shipments and expenses on your screen.",
                |o| &mut o.all_floats,
            ),
            Row::Check("Check for Updates", "Asks GitHub once a day. Nothing is downloaded.", |o| &mut o.check_updates),
        ],
    ),
    (
        "Controls",
        &[
            Row::Slider("Mouse Scroll Speed", "Controls the speed with which the mouse scrolls the map.", |o| &mut o.mouse_scroll),
            Row::Slider("Keyboard Scroll Speed", "Controls the speed with which the cursor keys scroll the map.", |o| &mut o.key_scroll),
            Row::Choice(
                "Camera Distance",
                "Controls how far the camera can be moved away from the map.",
                |_| names(&["Default", "Far", "Whole Map"]),
                |o| o.zoom_out.into(),
                |o, k| o.zoom_out = k as u8,
            ),
        ],
    ),
    (
        "Graphics",
        &[
            Row::Check(
                "Full Screen",
                "If selected, the game will run in full-screen mode.  Changes to this setting will take place immediately.",
                |o| &mut o.full_screen,
            ),
            #[cfg(target_os = "ios")]
            Row::Choice(
                "Render Resolution",
                "Auto uses full Retina on Native Metal and 1x on GL. Full Retina draws four times as many pixels as 1x. Press OK to apply.",
                |_| names(&["Auto", "Standard (1x)", "Full Retina (2x)"]),
                |o| o.retina.map_or(0, |on| 1 + usize::from(on)),
                |o, k| {
                    let next = [None, Some(false), Some(true)][k];
                    if next != o.retina {
                        o.retina = next;
                    }
                },
            ),
            #[cfg(not(target_os = "ios"))]
            Row::Choice(
                "Screen Resolution",
                "Full screen uses the display’s native drawable pixels. Window sizes are in points on Mac.",
                |o| {
                    sizes(o)
                        .iter()
                        .map(|s| {
                            let (w, h) = *s;
                            if o.full_screen { format!("Native ({w} x {h})") } else { format!("{w} x {h}") }
                        })
                        .collect()
                },
                |o| sizes(o).iter().position(|s| *s == screen::window_size()).unwrap_or(0),
                |o, k| {
                    let new = sizes(o)[k];
                    let old = screen::window_size();
                    if !o.full_screen && new != old {
                        o.window = new;
                        screen::set_window_size(new);
                        ask(Ask::Size(old, get_time() + 10.0));
                    }
                },
            ),
            Row::Choice(
                "Anti-Aliasing (MSAA)",
                "Smooth geometry edges on the active driver. More samples use more GPU memory. FXAA is under Optics.",
                |_| samples().iter().map(|&n| if n == 0 { "None".into() } else { format!("{n} x") }).collect(),
                |o| samples().iter().position(|&n| n == o.aa()).unwrap_or(0),
                |o, k| {
                    let new = samples()[k];
                    if smr_game::native_metal() {
                        o.metal_samples = new;
                    } else if new != o.samples {
                        o.samples = new;
                        #[cfg(not(target_vendor = "apple"))]
                        ask(Ask::Restart);
                    }
                },
            ),
            Row::Choice(
                "Texture Quality",
                "Controls the quality of textures.",
                |_| names(&QUALITY),
                |o| o.textures.into(),
                |o, k| o.textures = k as u8,
            ),
            Row::Check(
                "Disable Clouds",
                "If selected, the clouds will not be displayed when the game world is zoomed out.  Changes to this setting will take place immediately.",
                |o| &mut o.no_clouds,
            ),
            Row::Choice(
                "Tree Density",
                "Changes the tree density of the world. Changes to this setting will take place immediately.",
                |_| names(&["Off", "Low", "Medium", "High"]),
                |o| o.trees.into(),
                |o, k| o.trees = k as u8,
            ),
            Row::Choice(
                "Shadow Quality",
                "Controls the quality of the shadows cast by buildings and trains.",
                |_| names(&["Off", "Low", "High"]),
                |o| o.shadows.into(),
                |o, k| o.shadows = k as u8,
            ),
            Row::Choice(
                "Shader Quality",
                "Shaders make visuals better, at the cost of speed.",
                |_| names(&QUALITY),
                |o| o.shaders.into(),
                |o, k| o.shaders = k as u8,
            ),
            Row::Choice(
                "Interface Scale",
                "Auto adapts to the window. Larger sizes are limited to keep menus on screen.",
                |_| screen::SCALES.map(|s| if s == 0 { "Auto".into() } else { format!("{s}%") }).to_vec(),
                |o| screen::SCALES.iter().position(|&s| s == o.ui_scale).unwrap_or(0),
                |o, k| o.ui_scale = screen::SCALES[k],
            ),
            Row::Check("Water Reflections", "Mirror the shoreline in water with Medium or High shader quality.", |o| &mut o.reflections),
            #[cfg(target_vendor = "apple")]
            Row::Choice(
                "Graphics Driver",
                "Press OK to rebuild graphics and return to your game. Cancel keeps the current driver.",
                |_| Driver::choices().iter().map(|d| d.name().to_owned()).collect(),
                |o| Driver::choices().iter().position(|d| *d == o.selected_driver()).unwrap_or(0),
                |o, k| {
                    let next = Driver::choices()[k];
                    if next != o.selected_driver() {
                        o.driver = Some(next);
                    }
                },
            ),
        ],
    ),
    (
        "Sound",
        &[
            Row::Check("Mute All Audio", "Mutes all game audio.", |o| &mut o.mute),
            Row::Slider("Master Sound Volume", "Controls the master volume of all game audio.", |o| &mut o.master),
            Row::Slider("SFX Sound Volume", "Controls the volume of game sound effects.", |o| &mut o.sfx),
            Row::Slider("Music Volume", "Controls the volume of game music.", |o| &mut o.music),
            Row::Slider("Ambience Volume", "Controls the volume of game ambience.", |o| &mut o.ambience),
            Row::Slider("Interface Volume", "Controls the volume of interface sounds.", |o| &mut o.interface),
        ],
    ),
    (
        "Alerts",
        &[
            Row::Choice(
                "Groups",
                "Sets the alerts to a given specific group.",
                |_| names(&GROUPS.map(|g| g.0)),
                |o| GROUPS.iter().position(|g| g.1 == Some(o.alerts)).unwrap_or(2),
                |o, k| o.alerts = GROUPS[k].1.unwrap_or(o.alerts),
            ),
            Row::Check("New Train", "If selected, game will announce the invention of new trains.", |o| &mut o.alerts[NEW_TRAIN]),
            Row::Check("Newspaper Events", "If selected, game will show newspaper articles.", |o| &mut o.alerts[1]),
            Row::Check("Fastest Train", "If selected, game will show alerts for the fastest train.", |o| &mut o.alerts[2]),
            Row::Check("Scenario Objective", "If selected, game will show alerts for each objective.", |o| &mut o.alerts[3]),
            Row::Check("Auctions", "If selected, game will show alerts for each auction.", |o| &mut o.alerts[AUCTIONS]),
        ],
    ),
    (
        "Atmosphere",
        &[
            Row::Check("Dynamic Lighting", "Move the sun and cast directional shadows with the time of day.", |o| &mut o.lighting),
            Row::Choice(
                "Time of Day",
                "Choose a fixed sky or the time for one full day in real minutes.",
                |_| names(&["Noon", "Dawn", "Sunset", "Night", "Cycle (3 min)", "Cycle (10 min)", "Cycle (30 min)"]),
                |o| o.daylight.min(6),
                |o, k| o.daylight = k,
            ),
            Row::Check("Town Lights", "Warm lights appear over towns after sunset.", |o| &mut o.lamps),
            Row::Choice(
                "Weather",
                "Changing weather fades between clear skies, mist, rain and snow.",
                |_| names(&["Clear", "Mist", "Rain", "Snow", "Changing"]),
                |o| o.weather.min(4),
                |o, k| o.weather = k,
            ),
            Row::Slider("Weather Intensity", "Adjust haze and precipitation density.", |o| &mut o.intensity),
        ],
    ),
    (
        "Optics",
        &[
            Row::Choice(
                "Anisotropic Filtering",
                "Sharpen textures seen at an angle. Choices depend on your graphics card.",
                |_| smr_game::scene3d::anisotropy_levels().iter().map(|n| if *n == 1 { "Off".into() } else { format!("{n}x") }).collect(),
                |o| smr_game::scene3d::anisotropy_levels().iter().rposition(|&n| n <= o.anisotropy).unwrap_or(0),
                |o, k| o.anisotropy = smr_game::scene3d::anisotropy_levels()[k],
            ),
            Row::Choice(
                "Reflection Resolution",
                "Detail of shoreline reflections. Enable Water Reflections under Graphics.",
                |_| names(&["512", "1024", "2048"]),
                |o| o.mirror_quality.min(2),
                |o, k| o.mirror_quality = k,
            ),
            Row::Check("FXAA", "Smooth high-contrast edges after rendering. Can be combined with hardware anti-aliasing.", |o| &mut o.fxaa),
            Row::Check(
                "Depth of Field",
                "Focus on the camera target. Close views soften the foreground and background. Zoom out for a sharper map.",
                |o| &mut o.depth_of_field,
            ),
            Row::Slider("Camera Motion Blur", "Soften motion when panning or rotating. Move fully left to disable.", |o| {
                &mut o.motion_blur
            }),
            Row::Slider("Distance Fog", "Fade distant scenery into haze. Move fully left to disable.", |o| &mut o.fog),
            Row::Choice(
                "Volumetric Lighting",
                "Sample sunlight through low fog and moving clouds. High costs more GPU time.",
                |_| names(&["Off", "Low", "High"]),
                |o| o.volumetrics.min(2),
                |o, k| o.volumetrics = k,
            ),
            #[cfg(target_os = "macos")]
            Row::Check(
                "Ray-Traced Water",
                "Experimental. Trace shoreline and bridge reflections on supported Macs. Requires Native Metal and Water Reflections. Costs GPU time.",
                |o| &mut o.ray_water,
            ),
            #[cfg(target_os = "macos")]
            Row::Check(
                "Ray-Traced Ambient Occlusion",
                "Darken recesses near buildings, bridges and terrain. Requires ray tracing in Native Metal. Costs GPU time.",
                |o| &mut o.ray_ao,
            ),
            #[cfg(target_os = "macos")]
            Row::Check(
                "Ray-Traced Shadows",
                "Trace contact shadows toward the sun. For a moving sun, enable Dynamic Lighting and choose a cycle under Atmosphere. Requires Native Metal.",
                |o| &mut o.ray_shadows,
            ),
        ],
    ),
    // its rows are the commands of the key map
    ("Keyboard", &[]),
    // and here what mods there are
    ("Mods", &[]),
];
const KEYBOARD: usize = SECTIONS.len() - 2;
const MODS: usize = SECTIONS.len() - 1;

static MODS_THERE: std::sync::RwLock<Option<&'static [Mod]>> = std::sync::RwLock::new(None);

/// The mods there were as somebody last looked.
fn mods() -> &'static [Mod] {
    let known = *MODS_THERE.read().unwrap();
    known.unwrap_or_else(look_for_mods)
}

/// Looks again: the player may have put one into the folder. An installer among them is unpacked
/// in the background.
fn look_for_mods() -> &'static [Mod] {
    let install = smr_game::world::install_dir();
    smr_game::installers::begin(&install);
    let now = smr_game::files::mods(&install);
    let mut all = MODS_THERE.write().unwrap();
    match *all {
        Some(known) if *known == now[..] => known,
        // (a list that changed is kept until the end: a few names)
        _ => all.insert(Vec::leak(now)),
    }
}

/// What a window says when the folder for mods does not open.
pub const NO_FOLDER: &str = "The mods folder could not be opened.";
/// The button that opens it.
pub const OPEN_FOLDER: &str = "Open Mods Folder";

/// Opens the folder for the player's own mods and maps in the system's window for files; false when
/// that fails.
pub fn open_folder() -> bool {
    if crate::monkey::on() || crate::headless::on() {
        return true;
    }
    let opened = smr_game::files::own_folder(&smr_game::health::documents()).and_then(|dir| {
        let windows = std::env::var_os("SystemRoot").map(|r| std::path::PathBuf::from(r).join("explorer.exe"));
        let program = if cfg!(windows) {
            windows.unwrap_or_else(|| "explorer.exe".into())
        } else if cfg!(target_os = "macos") {
            "/usr/bin/open".into()
        } else {
            "xdg-open".into()
        };
        std::process::Command::new(program).arg(dir).spawn()
    });
    match opened {
        Ok(mut window) => {
            std::thread::spawn(move || window.wait());
            true
        }
        Err(e) => {
            eprintln!("mods folder: {e}");
            false
        }
    }
}

/// Where that folder is, from the player's home on.
pub fn folder_told() -> String {
    let dir = smr_game::health::documents().join("mods");
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    home.and_then(|h| dir.strip_prefix(h).ok().map(std::path::Path::to_path_buf)).unwrap_or(dir).display().to_string()
}

impl Options {
    fn uses(&self, m: &Mod) -> bool {
        m.waits == self.mods_turned.binary_search(&m.id).is_ok()
    }

    /// The mods the game does without.
    pub fn mods_off(&self) -> Vec<String> {
        look_for_mods().iter().filter(|m| !self.uses(m)).map(|m| m.id.clone()).collect()
    }
}

/// Put a question over the screen.
fn ask(ask: Ask) {
    UI.set(State { ask, ..UI.get() });
}

fn rows() -> &'static [Row] {
    SECTIONS[UI.get().tab].1
}

/// The window, 800x600 in the middle.
fn frame() -> Rect {
    hold::moved(TITLE, ui::centred(800.0, 600.0))
}

const TITLE: &str = "Options Menu";
const TAB_H: f32 = 27.0;

fn tab_rect(k: usize) -> Rect {
    let c = ui::inside(frame());
    let wide = |k: usize| said(SECTIONS[k].0) + 25.0;
    Rect::new(c.x + (0..k).map(wide).sum::<f32>(), c.y, wide(k), TAB_H)
}

/// Where the section stands: under the tabs, over the line and the buttons.
fn page() -> Rect {
    let c = ui::inside(frame());
    Rect::new(c.x, c.y + TAB_H - 3.0, c.w, c.h - TAB_H + 3.0 - 36.0)
}

/// Room a line of text takes.
fn said(s: &str) -> f32 {
    ui::said(s, 14.0, ui::Face::Bold) + 2.0
}

/// Heights of a line of text, a check box or slider, and a list (`GFC_Control_…_Size_Default`).
const LINE: f32 = 18.0;
const BOX: f32 = 30.0;
const LIST: f32 = 31.0;

/// Where row `i` of the open section stands: its name (none for a check box, which carries it) and
/// what is clicked. The gaps are the original's, and the room left over goes where its rows and columns send it: a third to
/// this one of the page's three columns, there in equal parts to what may grow.
fn place(i: usize) -> (Option<Vec2>, Rect) {
    let p = page();
    let (x0, y0, room) = (p.x + 8.0, p.y + 8.0, p.w - 16.0);
    let more = |wide: f32| ((room - wide) / 3.0).max(0.0);
    let at = |x: f32, y: f32| vec2((x0 + x).round(), y0 + y);
    let of = |x: f32, y: f32, w: f32, h: f32| Rect::new((x0 + x).round(), y0 + y, w.round(), h);
    let slider = |x: f32, y: f32, w: f32| (Some(at(x + 20.0, y)), of(x, y + LINE, w, BOX));
    let check = |x: f32, y: f32, w: f32| (None, of(x, y, w, BOX));
    let list = |x: f32, y: f32, w: f32| (Some(at(x, y)), of(x + 3.0, y + LINE + 3.0, w - 6.0, ui::COMBO));
    let k = i as f32;
    match SECTIONS[UI.get().tab].0 {
        "Game" => {
            let name = said("Player Name");
            let more = more(420.0 + name);
            if i == 0 {
                (Some(at(100.0, 77.0)), of(100.0 + name + more * 0.5, 70.0, 320.0, field::HEIGHT))
            } else {
                check(150.0, 70.0 + field::HEIGHT + 20.0 + (k - 1.0) * (BOX + 20.0), 270.0 + name + more)
            }
        }
        "Controls" => {
            let (y, wide) = (130.0 + k * (LINE + BOX + 100.0), 500.0 + more(630.0));
            // (the list is ours)
            if i < 2 { slider(130.0, y, wide) } else { list(130.0, y - 50.0, wide) }
        }
        "Graphics" => {
            let wide = 300.0 + more(700.0) * 0.5;
            let step = LINE + LIST + 20.0;
            #[cfg(target_vendor = "apple")]
            if i == 10 {
                return list(50.0, 90.0, wide);
            }
            if i == 9 {
                return check(100.0 + wide, 46.0, wide);
            }
            if i == 8 {
                return list(50.0, 26.0, wide);
            }
            // two columns alike: a check box over three lists
            let (x, y) = (if i < 4 { 50.0 } else { 100.0 + wide }, 100.0 + 2.0 * LINE + 20.0);
            match i % 4 {
                0 => check(x, y, wide),
                n => list(x, y + BOX + 20.0 + (n as f32 - 1.0) * step, wide),
            }
        }
        "Optics" => match i {
            0 | 1 => list(50.0, 64.0 + k * 90.0, 300.0),
            2 => check(50.0, 244.0, 300.0),
            #[cfg(target_os = "macos")]
            7..=9 => check(50.0, 292.0 + (k - 7.0) * 48.0, 300.0),
            3 => check(400.0, 64.0, 300.0),
            4..=5 => slider(400.0, 64.0 + (k - 3.0) * 90.0, 300.0),
            _ => list(400.0, 334.0, 300.0),
        },
        "Atmosphere" => match i {
            0 => check(50.0, 82.0, 300.0),
            1 => list(50.0, 140.0, 300.0),
            2 => check(50.0, 222.0, 300.0),
            3 => list(400.0, 140.0, 300.0),
            _ => slider(400.0, 222.0, 300.0),
        },
        "Sound" => {
            let wide = 300.0 + more(680.0) * 0.5;
            let step = LINE + BOX + 50.0;
            match i {
                0 => check(30.0, 70.0, wide),
                1..3 => slider(30.0, 70.0 + BOX + 50.0 + (k - 1.0) * step, wide),
                _ => slider(80.0 + wide, 70.0 + (k - 3.0) * step, wide),
            }
        }
        _ => {
            let wide = said("Scenario Objective") + 34.0;
            let wide = wide + more(150.0 + wide);
            if i == 0 { list(150.0, 80.0, wide) } else { check(150.0, 80.0 + LINE + LIST + 20.0 + (k - 1.0) * (BOX + 20.0), wide) }
        }
    }
}

const GROUPS_KEYS: [&str; 5] = ["All", "Camera", "Building", "Trains", "Game"];
const KEY_ROWS: usize = 11;
const ROW_HEIGHT: f32 = 27.0;

fn actions(group: usize) -> Vec<usize> {
    keys::COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(i, &(name, _, _, _, place))| {
            let category = if name.starts_with("Camera")
                || name.starts_with("Pan")
                || matches!(name, "TurnLeft" | "TurnRight" | "ZoomIn" | "ZoomOut" | "ResetCameraPosition" | "ToggleFlyingCamera")
            {
                1
            } else if matches!(place, keys::Place::Track | keys::Place::Endpoint)
                || name.starts_with("Tool")
                || name.starts_with("TurnStation")
                || matches!(
                    name,
                    "BuildDepot" | "DoubleTrack" | "ToggleBuildTrackScreen" | "SelectNextDepot" | "ForceTrackColorCoding" | "HideClutter"
                )
            {
                2
            } else if matches!(place, keys::Place::Train | keys::Place::Roundhouse | keys::Place::Route)
                || matches!(name, "BuyTrain" | "SelectNextTrain")
            {
                3
            } else {
                4
            };
            (group == 0 || group == category).then_some(i)
        })
        .collect()
}

fn layout_rect(left: bool) -> Rect {
    let p = page();
    Rect::new(p.x + 95.0 + if left { 140.0 } else { 0.0 }, p.y + 12.0, 132.0, 20.0)
}

fn group_rect(i: usize) -> Rect {
    let p = page();
    let w = (p.w - 32.0) / GROUPS_KEYS.len() as f32;
    Rect::new(p.x + 20.0 + w * i as f32, p.y + 43.0, w - 8.0, 20.0)
}

fn key_row(row: usize) -> Rect {
    let p = page();
    Rect::new(p.x + 17.0, p.y + 94.0 + ROW_HEIGHT * row as f32, p.w - 54.0, ROW_HEIGHT)
}

fn edit_buttons(r: Rect) -> [Rect; 2] {
    [Rect::new(r.right() - 147.0, r.y + 5.0, 64.0, 17.0), Rect::new(r.right() - 76.0, r.y + 5.0, 74.0, 17.0)]
}

fn change_key(state: &mut State, new: Chord) {
    if keys::taken(state.action, new).is_empty() {
        keys::assign(state.action, new);
    } else {
        state.ask = Ask::Key(new);
    }
    state.hot = false;
}

fn edit_keys(state: &mut State, mouse: Vec2, click: bool, escape: bool) -> bool {
    // A preset click also ends capture, even when reapplying the active layout.
    if click && let Some(left) = [false, true].into_iter().find(|&left| layout_rect(left).contains(mouse)) {
        state.hot = false;
        keys::choose_layout(left);
        return true;
    }
    if state.hot {
        if escape || click {
            state.hot = false;
            return true;
        }
        if let Some(key) = keys_struck()
            .into_iter()
            .map(|k| if k == KeyCode::KpEnter { KeyCode::Enter } else { k })
            .find(|&k| k != KeyCode::Unknown && keys::name(k).is_some())
        {
            change_key(state, Chord { key, held: held() });
        }
        return true;
    }
    if !click {
        return false;
    }
    if let Some(group) = (0..GROUPS_KEYS.len()).find(|&i| group_rect(i).contains(mouse)) {
        state.group = group;
        state.key_top = 0;
        return true;
    }
    for (row, action) in actions(state.group).into_iter().skip(state.key_top).take(KEY_ROWS).enumerate() {
        let r = key_row(row);
        if !r.contains(mouse) {
            continue;
        }
        state.action = action;
        let [clear, reset] = edit_buttons(r);
        if clear.contains(mouse) {
            change_key(state, keys::UNBOUND);
        } else if reset.contains(mouse) {
            change_key(state, keys::default_for(action));
        } else {
            state.hot = true;
        }
        return true;
    }
    false
}

/// The drop-down boxes of the open section by its rows: where each stands, how many rows its list
/// has and which is chosen.
fn boxes(o: &Options) -> Vec<Option<(Rect, usize, usize)>> {
    let one = |(i, row): (usize, &Row)| {
        if let Row::Choice(_, _, all, which, _) = row { Some((place(i).1, all(o).len(), which(o))) } else { None }
    };
    rows().iter().enumerate().map(one).collect()
}

/// Mods in sight, the place of one of them, and the scroll bar beside them.
const MODS_SEEN: usize = 8;

fn mod_rect(k: usize) -> Rect {
    let p = page();
    Rect::new(p.x + 83.0, p.y + 78.0 + k as f32 * (BOX + 8.0), p.w - 166.0, BOX)
}

fn mods_bar() -> Rect {
    let (first, last) = (mod_rect(0), mod_rect(MODS_SEEN - 1));
    Rect::new(first.x + first.w + 12.0, first.y, 8.0, last.y + last.h - first.y)
}

/// The button that opens their folder: under them, or up where they would be.
fn folder_rect() -> Rect {
    let r = mod_rect(if mods().is_empty() { 0 } else { MODS_SEEN });
    Rect::new(r.x, r.y + 60.0, ui::push_width(OPEN_FOLDER).ceil() - 6.0, 18.0)
}

fn slider_track(r: Rect) -> Rect {
    Rect::new(r.x + 9.0, r.y, r.w - 18.0, r.h)
}

/// Bottom buttons: Reset All, OK, Cancel, each at the start of a third of the window.
fn button_rect(k: usize) -> Rect {
    let c = ui::inside(frame());
    let mut wide = BUTTONS.map(ui::push_width);
    if UI.get().tab == KEYBOARD {
        wide[0] = ui::push_width("Reset Keys");
    }
    let more = (c.w - wide.iter().sum::<f32>()) / 3.0;
    let x = c.x + wide[..k].iter().map(|w| w + more).sum::<f32>();
    Rect::new(x.round() + 3.0, c.y + c.h - 21.0, wide[k] - 6.0, 18.0)
}

const BUTTONS: [&str; 3] = ["Reset All", "OK", "Cancel"];

/// What a frame of the open screen asks for.
pub enum Outcome {
    Stay,
    /// Close; `true` keeps the edits.
    Close(bool),
}

/// Input for the open options screen (`opts` edited in place).
pub fn update(opts: &mut Options, mouse: Vec2) -> Outcome {
    let mut ui = UI.get();
    let front = screen::in_front();
    if ui.tab == MODS && front && ui.away {
        // back from the folder, perhaps with something new in it
        ui.top = ui.top.min(look_for_mods().len().saturating_sub(MODS_SEEN));
    }
    ui.away = !front;
    if ui.tab == MODS && ui.round != smr_game::installers::rounds() {
        ui.round = smr_game::installers::rounds();
        look_for_mods();
        let trouble = smr_game::installers::trouble();
        if !trouble.is_empty() {
            ui.ask = Ask::Trouble(trouble.join("\n").leak());
        }
    }
    UI.set(ui);
    let click = is_mouse_button_pressed(MouseButton::Left);
    let enter = enter_pressed();
    let escape = is_key_pressed(KeyCode::Escape);
    if ui.ask != Ask::Nothing {
        let hit = click.then(|| ui.ask.window().buttons.iter().position(|b| b.contains(mouse))).flatten();
        let agreed = enter || hit == Some(0);
        let late = matches!(ui.ask, Ask::Size(_, until) if get_time() > until);
        if agreed || escape || late || hit.is_some() {
            let ask = std::mem::replace(&mut ui.ask, Ask::Nothing);
            match ask {
                Ask::Size(old, _) if !agreed => {
                    opts.window = old;
                    screen::set_window_size(old);
                }
                Ask::Key(k) if agreed => keys::assign(ui.action, k),
                Ask::ResetKeys if agreed => keys::reset(),
                Ask::Reset if agreed => {
                    opts.restore(Options::default());
                    keys::choose_layout(false);
                    ui.ask = Ask::WasReset;
                }
                _ => {}
            }
            UI.set(ui);
        }
        return Outcome::Stay;
    }
    hold::drag(TITLE, frame(), mouse);
    let boxes = boxes(opts);
    let was_down = ui.at.and_then(|i| boxes[i]).is_some_and(|(r, all, _)| ui.list.holds(r, all, mouse));
    if !was_down
        && let Some((i, f)) = rows().iter().enumerate().find_map(|(i, r)| if let Row::Text(_, _, f) = r { Some((i, f)) } else { None })
    {
        let (name, r) = (f(opts), place(i).1);
        if focus::on(r) != (ui.typing == Some(i)) {
            // what was typed before does not count
            field::forget();
            ui.typing = focus::on(r).then_some(i);
        }
        let on = ui.typing == Some(i);
        if on {
            field::typed(name, &mut ui.sel, NAME_LEN);
        }
        if field::picked(r, name, &mut ui.sel, on, NAME_LEN) {
            focus::to(r);
        }
        UI.set(ui);
        if on && enter {
            focus::none();
            UI.set(State { typing: None, ..ui });
            return Outcome::Stay;
        }
    }
    let escape = escape && !field::escaped();
    if ui.tab == KEYBOARD && edit_keys(&mut ui, mouse, click, escape) {
        UI.set(ui);
        return Outcome::Stay;
    }
    if !was_down {
        ui.at = droplist::held(&boxes.iter().map(|b| b.map_or(Rect::default(), |b| b.0)).collect::<Vec<_>>());
    }
    ui.list.focus = ui.at.is_some();
    let chosen = ui.at.zip(ui.at.and_then(|i| boxes[i])).and_then(|(i, (r, all, now))| Some((i, ui.list.update(r, all, now, mouse)?)));
    UI.set(ui);
    if let Some((i, k)) = chosen {
        if let Some(Row::Choice(.., take)) = rows().get(i) {
            take(opts, k);
        } else {
            UI.set(State { action: k, ..ui });
        }
    }
    if was_down {
        return Outcome::Stay;
    }
    if escape {
        UI.set(State { typing: None, hot: false, at: None, ..ui });
        keys::restore();
        return Outcome::Close(false);
    }
    for (i, row) in rows().iter().enumerate() {
        if let Row::Slider(_, _, f) = row {
            let r = place(i).1;
            *f(opts) = hold::slide(r, slider_track(r), *f(opts), mouse);
        }
    }
    if !click {
        return Outcome::Stay;
    }
    ui.hot = false;
    UI.set(ui);
    if let Some(tab) = (0..SECTIONS.len()).find(|&k| tab_rect(k).contains(mouse)) {
        if tab == MODS {
            look_for_mods();
        }
        // the list that was open belongs to the section left behind
        UI.set(State { tab, top: 0, at: None, ..ui });
        return Outcome::Stay;
    }
    match (0..BUTTONS.len()).find(|&k| button_rect(k).contains(mouse)) {
        Some(0) => {
            UI.set(State { ask: if ui.tab == KEYBOARD { Ask::ResetKeys } else { Ask::Reset }, ..ui });
            return Outcome::Stay;
        }
        Some(1) => {
            if keys::save().is_err() {
                ask(Ask::WriteFailed);
                return Outcome::Stay;
            }
            return Outcome::Close(true);
        }
        Some(_) => {
            keys::restore();
            return Outcome::Close(false);
        }
        None => {}
    }
    if ui.tab == MODS && folder_rect().contains(mouse) && !open_folder() {
        ask(Ask::NoFolder);
        return Outcome::Stay;
    }
    if ui.tab == MODS
        && let Some((_, m)) = mods().iter().skip(ui.top).take(MODS_SEEN).enumerate().find(|(k, _)| mod_rect(*k).contains(mouse))
    {
        match opts.mods_turned.binary_search(&m.id) {
            Ok(i) => drop(opts.mods_turned.remove(i)),
            Err(i) => opts.mods_turned.insert(i, m.id.clone()),
        }
    }
    if let Some((_, row)) = rows().iter().enumerate().find(|(i, _)| place(*i).1.contains(mouse)) {
        match row {
            Row::Check(_, _, f) => {
                let v = f(opts);
                *v = !*v;
            }
            Row::Slider(..) | Row::Text(..) | Row::Choice(..) => {}
        }
    }
    Outcome::Stay
}

/// `--options-tab N`: the section a picture shows, and `--options-list N` the list let down.
pub fn show_tab(o: &Options, tab: usize, open: Option<usize>) {
    let open = open.filter(|_| tab < KEYBOARD);
    UI.set(State { tab: tab.min(SECTIONS.len() - 1), top: 0, key_top: 0, at: open, ..UI.get() });
    let mut ui = UI.get();
    if let Some((r, all, now)) = open.and_then(|i| boxes(o).get(i).copied().flatten()) {
        ui.list.let_down(r, all, now, Vec2::NEG_ONE);
        UI.set(ui);
    }
}

/// The screen opens at its mods.
pub fn show_mods() {
    look_for_mods();
    UI.set(State { tab: MODS, top: 0, at: None, ..UI.get() });
}

/// A line of text whose top is `at`.
fn label(s: &str, at: Vec2) {
    ui::bright(s, at.x, at.y + 12.0);
}

/// How the box of row `i` in `r` stands.
fn combo_state(i: usize, r: Rect, mouse: Vec2) -> ui::Combo {
    let ui = UI.get();
    if ui.at == Some(i) { ui.list.state(r, mouse) } else { DropList::SHUT.state(r, if ui.list.is_down() { Vec2::NEG_ONE } else { mouse }) }
}

/// The list let down from the box of row `i` in `r`, if it is.
fn draw_list(tex: &mut ui::UiTex, i: usize, r: Rect, labels: &[&str], mouse: Vec2) {
    let mut ui = UI.get();
    if ui.at == Some(i) {
        ui.list.draw(tex, r, labels, mouse);
        UI.set(ui);
    }
}

fn draw_keyboard(tex: &mut ui::UiTex, mouse: Vec2) {
    let mut state = UI.get();
    let left = keys::left_hand();
    label("Layout", vec2(page().x + 23.0, page().y + 16.0));
    ui::toggle(layout_rect(false), "Original (Default)", !left, mouse);
    ui::toggle(layout_rect(true), "Left-Handed", left, mouse);
    let hint = if left { "WASD move, Q/E turn, R/F tilt, Z/X zoom" } else { "Arrow keys move, Shift+X/Z zoom" };
    label(hint, vec2(page().x + 380.0, page().y + 16.0));
    for (i, name) in GROUPS_KEYS.iter().enumerate() {
        ui::toggle(group_rect(i), name, state.group == i, mouse);
    }
    let rows = actions(state.group);
    let first = key_row(0);
    let area = Rect::new(first.x, first.y, first.w, ROW_HEIGHT * KEY_ROWS as f32);
    let bar = Rect::new(area.right() + 4.0, area.y, 17.0, area.h);
    let x = area.right() - 332.0;
    label("Action", vec2(area.x + 6.0, area.y - 20.0));
    label("Shortcut", vec2(x, area.y - 20.0));
    let mouse = if state.hot || state.ask != Ask::Nothing { Vec2::NEG_ONE } else { mouse };
    state.key_top = ui::scroll(tex, bar, area, rows.len(), KEY_ROWS, state.key_top, mouse);
    for (row, &index) in rows.iter().skip(state.key_top).take(KEY_ROWS).enumerate() {
        let (_, name, id, ctrl, _) = keys::COMMANDS[index];
        let r = key_row(row);
        hold::control(r);
        let focused = focus::add(Rect::new(r.x, r.y, r.w - 150.0, r.h), focus::Kind::Button);
        let hot = state.hot && state.action == index;
        let fill = if hot {
            Color::from_rgba(166, 100, 15, 212)
        } else if focused || r.contains(mouse) {
            Color::from_rgba(80, 123, 150, 185)
        } else {
            Color::from_rgba(0, 0, 0, if row % 2 == 0 { 65 } else { 32 })
        };
        draw_rectangle(r.x, r.y, r.w, r.h - 1.0, fill);
        let chord = keys::bound(id, ctrl).unwrap_or(keys::UNBOUND);
        let caption = if hot {
            if held() == [false; 3] { "Press a key".into() } else { keys::display(Chord { held: held(), ..keys::UNBOUND }) }
        } else {
            keys::display(chord)
        };
        let size = if said(name) > x - r.x - 12.0 { 12.0 } else { 14.0 };
        ui::typed(name, r.x + 6.0, r.y + 18.0, size, ui::Face::Bold, WHITE);
        let size = (14.0 * 176.0 / ui::typed_width(&caption, 14.0, ui::Face::Bold).max(176.0)).floor();
        ui::typed(&caption, x, r.y + 18.0, size, ui::Face::Bold, if hot || chord.key != KeyCode::Unknown { GOLD } else { LIGHTGRAY });
        let [clear, reset] = edit_buttons(r);
        ui::button_if(clear, "Clear", chord.key != KeyCode::Unknown, mouse);
        ui::button(reset, "Default", mouse);
    }
    if state.hot {
        focus::busy();
    }
    let help = if state.hot {
        "Press a key combination. Esc cancels."
    } else {
        "A layout replaces all shortcuts. Click an action to edit it. OK saves. Cancel undoes."
    };
    label(help, vec2(area.x + 6.0, area.bottom() + 13.0));
    label(
        &format!("{}–{} of {}", state.key_top + 1, (state.key_top + KEY_ROWS).min(rows.len()), rows.len()),
        vec2(area.right() - 94.0, area.bottom() + 13.0),
    );
    UI.set(state);
}

fn draw_mods(opts: &Options, tex: &mut ui::UiTex, mouse: Vec2) {
    let ui = UI.get();
    let at = vec2(mod_rect(0).x, page().y + 48.0);
    let busy = smr_game::installers::working();
    if busy.is_none() {
        let some = "Changes to these settings will take place when the next game starts.";
        label(if mods().is_empty() { "You have no mods yet." } else { some }, at);
    }
    // names of mods are not words to translate ("Track")
    let _plain = smr_game::lang::plain();
    if let Some((name, done)) = busy {
        label(&format!("Unpacking {name}: {:.0}%", done * 100.0), at);
    }
    for (k, m) in mods().iter().skip(ui.top).take(MODS_SEEN).enumerate() {
        let r = mod_rect(k);
        ui::check(tex, r, &m.title, opts.uses(m), mouse);
        tips::over(r, mouse, tips::says(&m.about));
    }
    if mods().len() > MODS_SEEN {
        let top = ui::scroll(tex, mods_bar(), page(), mods().len(), MODS_SEEN, ui.top, mouse);
        UI.set(State { top, ..ui });
    }
    let r = folder_rect();
    label(&format!("Put your mods and maps in this folder: {}", folder_told()), vec2(r.x, r.y - 64.0));
    label("Maps (.7z) and mods with an installer (.exe) can stay as they are. Unpack other mods first.", vec2(r.x, r.y - 46.0));
    label("To play a map, click Player Maps in Scenario Setup.", vec2(r.x, r.y - 28.0));
    ui::button(r, OPEN_FOLDER, mouse);
}

pub fn draw(opts: &Options, tex: &mut ui::UiTex, mouse: Vec2) {
    ui::window(frame(), TITLE);
    let c = ui::inside(frame());
    if let Some(t) = tex.tga("separator_h.tga") {
        let line = Rect::new(c.x, c.y + c.h - 36.0, c.w, 2.0);
        ui::nine(&t, Rect::new(0.0, 0.0, t.width(), t.height()), line, [48.0, 0.0, 48.0, 0.0], ui::Fill::Stretch, WHITE);
    }
    let ui = UI.get();
    ui::tab_page(tex, page());
    for (k, (name, _)) in SECTIONS.iter().enumerate() {
        ui::tab(tex, tab_rect(k), name, k == ui.tab, mouse);
    }
    let mut o = opts.clone();
    if SECTIONS[ui.tab].0 == "Graphics" {
        let (card, driver) = screen::card();
        let scale = screen::ui_scale(opts.ui_scale) * 100.0;
        label(&format!("Current scale {scale:.0}%"), vec2(place(9).1.x, page().y + 34.0));
        #[cfg(target_vendor = "apple")]
        let at = {
            let driver = opts.selected_driver();
            let pos = vec2(place(9).1.x, page().y + 96.);
            for (i, line) in driver.description().iter().enumerate() {
                label(line, pos + vec2(0., LINE * i as f32));
            }
            let current = Driver::active();
            let note = if driver != current {
                "OK to switch"
            } else if !Driver::choices().contains(&Driver::Angle) {
                "ANGLE unavailable"
            } else {
                "Active"
            };
            label(&format!("{note}  ·  {}", current.name()), pos + vec2(0., 2. * LINE));
            vec2(page().x + 50., place(7).1.bottom() + 12.)
        };
        #[cfg(not(target_vendor = "apple"))]
        let at = vec2(page().x + 158.0, page().y + 108.0);
        label(&format!("Graphics Card Type: {card}"), at);
        label(&format!("Driver Version: {driver}"), at + vec2(0.0, LINE));
    }
    for (i, row) in rows().iter().enumerate() {
        let (name, r) = place(i);
        let (Row::Check(t, d, _) | Row::Slider(t, d, _) | Row::Text(t, d, _) | Row::Choice(t, d, ..)) = row;
        if !ui.list.is_down() {
            tips::over(r, mouse, tips::says(d));
        }
        if let Some(at) = name {
            label(t, at);
        }
        match row {
            Row::Check(_, _, get) => ui::check(tex, r, t, *get(&mut o), mouse),
            Row::Slider(_, _, get) => ui::slider(tex, r, slider_track(r), *get(&mut o), mouse),
            Row::Text(_, _, get) => {
                let mut ui = UI.get();
                field::draw(tex, r, get(&mut o), &mut ui.sel, ui.typing == Some(i));
                UI.set(ui);
            }
            Row::Choice(_, _, all, which, _) => {
                ui::combo(tex, r, all(&o).get(which(&o)).map_or("", String::as_str), combo_state(i, r, mouse));
            }
        }
    }
    for (k, t) in BUTTONS.iter().enumerate() {
        ui::button(button_rect(k), if k == 0 && ui.tab == KEYBOARD { "Reset Keys" } else { t }, mouse);
    }
    match ui.tab {
        KEYBOARD => draw_keyboard(tex, mouse),
        MODS => draw_mods(opts, tex, mouse),
        _ => {}
    }
    // the list let down hangs over the rest
    if let Some(i) = ui.at
        && let Some(Row::Choice(_, _, all, ..)) = rows().get(i)
    {
        draw_list(tex, i, place(i).1, &all(&o).iter().map(String::as_str).collect::<Vec<_>>(), mouse);
    }
    if ui.ask != Ask::Nothing {
        tips::none();
        ui.ask.window().draw(if matches!(ui.ask, Ask::Key(_)) { "KeyMap" } else { "Options" }, ui.ask.text().1, mouse);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_vendor = "apple")]
    #[test]
    fn only_context_changes_request_a_new_view() {
        Driver::activate(Driver::Metal);
        let before = Options::read(br#"{"samples":4}"#).unwrap();
        assert_eq!(before.aa(), 0);
        let mut next = before.clone();
        next.metal_samples = 2;
        next.anisotropy = 16;
        assert_eq!(next.replacement(&before), None);
        let saved = Options::read(&serde_json::to_vec(&next).unwrap()).unwrap();
        assert_eq!((saved.aa(), saved.samples, saved.anisotropy), (2, 4, 16));
        next.driver = Some(Driver::OpenGl);
        assert_eq!(next.replacement(&before), Some(Driver::OpenGl));
        assert_eq!(Driver::active(), Driver::Metal);
        next.driver = Some(Driver::Metal);
        assert_eq!(next.replacement(&before), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ray_effects_are_independent_and_opt_in() {
        let mut legacy = Options::read(br#"{"reflections":false}"#).unwrap();
        assert!(!legacy.ray_water && !legacy.ray_ao && !legacy.ray_shadows);
        assert_eq!(legacy.contact_mask(), 0);
        legacy.ray_shadows = true;
        assert_eq!(legacy.contact_mask(), 2);
        legacy.ray_shadows = false;
        legacy.ray_ao = true;
        let ao = Options::read(&serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(ao.contact_mask(), 1);
        assert!(!ao.ray_water);
        legacy.ray_shadows = true;
        legacy.ray_water = true;
        let read = Options::read(&serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(read.contact_mask(), 3);
        assert!(read.ray_water && !read.reflections);
        let rows = SECTIONS.iter().find(|s| s.0 == "Optics").unwrap().1;
        assert!(matches!(rows[2], Row::Check("FXAA", ..)));
        assert!(matches!(rows[6], Row::Choice("Volumetric Lighting", ..)));
        assert!(matches!(rows[7], Row::Check("Ray-Traced Water", ..)));
        assert!(matches!(rows[8], Row::Check("Ray-Traced Ambient Occlusion", ..)));
        assert!(matches!(rows[9], Row::Check("Ray-Traced Shadows", ..)));
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn graphics_driver_round_trips_without_changing_legacy_settings() {
        let mut o = Options::read(br#"{"samples":2}"#).unwrap();
        assert_eq!(o.driver, None);
        let newer = Options::read(br#"{"driver":"future","samples":8}"#).unwrap();
        assert_eq!((newer.driver, newer.samples), (None, 8));
        for &d in Driver::choices() {
            o.driver = Some(d);
            let loaded = Options::read(&serde_json::to_vec(&o).unwrap()).unwrap();
            assert_eq!((loaded.samples, loaded.driver), (2, Some(d)));
        }
    }

    #[test]
    fn retina_is_independent_of_legacy_window_size() {
        let mut o = Options::read(br#"{"window":[1280,900]}"#).unwrap();
        assert_eq!(o.retina, None);
        for mode in [Some(false), Some(true), None] {
            o.retina = mode;
            let loaded = Options::read(&serde_json::to_vec(&o).unwrap()).unwrap();
            assert_eq!((loaded.retina, loaded.window), (mode, (1280, 900)));
        }
    }

    /// Whether there are mods or not, their page has its place among the others, and what stands on it
    /// has room.
    #[test]
    fn mods_have_a_page_of_their_own() {
        show_tab(&Options::default(), usize::MAX, None);
        assert_eq!((UI.get().tab, SECTIONS[MODS].0), (MODS, "Mods"));
        let folder = folder_told();
        assert!(folder.ends_with("mods") && !std::path::Path::new(&folder).is_absolute(), "{folder}");
        UI.set(State { tab: 0, ..UI.get() });
    }

    #[test]
    fn keyboard_and_mods_do_not_share_scroll_positions_or_dropdowns() {
        let opts = Options::default();
        for tab in [KEYBOARD, MODS, KEYBOARD] {
            UI.set(State { top: 5, key_top: 5, ..UI.get() });
            show_tab(&opts, tab, Some(0));
            let ui = UI.get();
            assert_eq!((ui.tab, ui.top, ui.key_top, ui.at), (tab, 0, 0, None));
        }
        show_tab(&opts, 0, None);
    }

    #[test]
    fn legacy_focus_slider_maps_to_one_switch() {
        assert!(!Options::read(b"{}").unwrap().depth_of_field);
        for (slider, enabled) in [(0., false), (0.01, true), (0.614, true), (1., true)] {
            let old = serde_json::json!({"focus_blur": slider, "motion_blur": 0.25});
            let prefs = Options::read(&serde_json::to_vec(&old).unwrap()).unwrap();
            assert_eq!(prefs.depth_of_field, enabled);
            assert_eq!(prefs.motion_blur, 0.25);
            let saved = serde_json::to_value(prefs).unwrap();
            assert_eq!(saved["focus_blur"], f32::from(enabled));
        }
        let rows = SECTIONS.iter().find(|s| s.0 == "Optics").unwrap().1;
        assert!(matches!(rows[3], Row::Check("Depth of Field", ..)));
    }

    #[test]
    fn display_and_atmosphere_round_trip() {
        let mut o = Options::read(b"{}").unwrap();
        assert_eq!((o.ui_scale, o.weather, o.daylight), (0, 0, 0));
        o.anisotropy = 8;
        o.mirror_quality = 2;
        o.fxaa = true;
        o.motion_blur = 0.2;
        o.depth_of_field = true;
        o.volumetrics = 2;
        o.fog = 0.3;
        o.ui_scale = 250;
        o.daylight = 6;
        o.weather = 4;
        o.lamps = false;
        o.lighting = false;
        o.intensity = 0.75;
        assert!(Options::read(&serde_json::to_vec(&o).unwrap()).unwrap() == o);
    }

    #[test]
    fn each_action_has_one_category() {
        let mut grouped: Vec<_> = (1..super::GROUPS_KEYS.len()).flat_map(super::actions).collect();
        grouped.sort_unstable();
        assert_eq!(grouped, super::actions(0));
    }

    #[test]
    fn update_checks_can_be_turned_off() {
        let mut opts = Options::read(b"{}").unwrap();
        assert!(opts.check_updates);
        opts.check_updates = false;
        assert!(!Options::read(&serde_json::to_vec(&opts).unwrap()).unwrap().check_updates);
    }

    #[test]
    fn our_old_defaults_become_those_of_the_original() {
        let read = |text: &str| Options::read(text.as_bytes()).unwrap();
        let o = read(r#"{"sfx":0.8,"music":0.3,"key_scroll":0.5}"#);
        assert_eq!((o.sfx, o.music, o.key_scroll, o.defaults), (1.0, 0.3, 1.0 / 7.0, 1));
        // chosen since
        assert_eq!(read(r#"{"key_scroll":0.5,"defaults":1}"#).key_scroll, 0.5);
    }

    #[test]
    fn old_options_keep_the_level_with_or_without_rules() {
        let plain = Options::read(br#"{"last_difficulty":0}"#).unwrap();
        assert_eq!((plain.last_difficulty, plain.last_rules), (0, Default::default()));
        let old = Options::read(br#"{"last_difficulty":7,"last_rules":{"any_year":true},"last_routing":0}"#).unwrap();
        let again = Options::read(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!((again.last_difficulty, again.last_rules.any_year, again.last_routing), (7, true, 0));
    }
}
