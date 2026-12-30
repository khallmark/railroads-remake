//! The original's interface pictures (Interface FPKs): action icons, event and new
//! locomotive pictures, loaded by file name on first use.

use crate::focus::{self, Kind};
use crate::hold::{Bar, Part};
use crate::{hold, is_mouse_button_down, is_mouse_button_pressed, pace, tips};
use macroquad::prelude::*;
use smr_game::assets::Assets;
use smr_game::files::Folder;
use smr_game::lang::{self, tr};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, mpsc};

pub struct UiTex {
    assets: Option<Arc<Assets>>,
    cache: HashMap<String, Option<Texture2D>>,
    root: Folder,
    /// Pictures read aside before anybody asks for them, by their keys in `cache`.
    coming: Option<mpsc::Receiver<(String, smr_game::dds::Rgba)>>,
}

fn put(img: &smr_game::dds::Rgba) -> Texture2D {
    let t = Texture2D::from_rgba8(img.width as u16, img.height as u16, &img.pixels);
    t.set_filter(FilterMode::Linear);
    t
}

fn picture(name: &str, raw: &[u8]) -> Option<smr_game::dds::Rgba> {
    if name.to_ascii_lowercase().ends_with(".tga") { decode_tga(raw) } else { smr_game::dds::decode(raw).ok() }
}

impl UiTex {
    pub fn new(install: &Path) -> Self {
        Self {
            assets: Assets::open(install).ok().map(Arc::new),
            cache: HashMap::new(),
            root: Folder::new(install, "Resource/Railroad"),
            coming: None,
        }
    }

    /// Read the pictures of the windows, and `named` ones, aside: the first look at a window would
    /// hold up the game for them.
    pub fn expect(&mut self, named: Vec<String>) {
        let (tell, coming) = mpsc::sync_channel(2);
        let (assets, root) = (self.assets.clone(), self.root.clone());
        self.coming = Some(coming);
        std::thread::spawn(move || {
            for part in ["mainingame", "mainingame/alerts", "auction", "report", "routing", "routing/stops", "GoodIcons", ""] {
                for file in root
                    .all()
                    .iter()
                    .flat_map(|d| smr_game::files::cased(d, part))
                    .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
                {
                    let name = file.file_name().to_string_lossy().into_owned();
                    let key = tga_key(&if part.is_empty() { name.clone() } else { format!("{part}/{name}") });
                    let img = if key.ends_with(".tga") { std::fs::read(file.path()).ok().and_then(|raw| decode_tga(&raw)) } else { None };
                    if img.is_some_and(|img| tell.send((key, img)).is_err()) {
                        return;
                    }
                }
            }
            for name in named {
                let img = assets.as_ref().and_then(|a| a.read(&name).ok()).and_then(|raw| picture(&name, &raw));
                if img.is_some_and(|img| tell.send((name.to_ascii_lowercase(), img)).is_err()) {
                    return;
                }
            }
        });
    }

    /// On iPad, drain the existing decoder during loading. Yield to UIKit
    /// between batches and keep all GPU uploads on the render thread.
    #[cfg(target_os = "ios")]
    pub fn prepare_batch(&mut self) -> bool {
        use std::time::{Duration, Instant};
        let Some(queue) = &self.coming else { return false };
        let until = Instant::now() + Duration::from_millis(4);
        while Instant::now() < until {
            match queue.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok((key, img)) => {
                    self.cache.entry(key).or_insert_with(|| Some(put(&img)));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.coming = None;
                    return false;
                }
            }
        }
        true
    }

    /// Take one of those pictures, once a frame.
    pub fn take(&mut self) {
        if let Some((key, img)) = self.coming.as_ref().and_then(|c| c.try_recv().ok()) {
            self.cache.entry(key).or_insert_with(|| Some(put(&img)));
        }
    }

    /// A TGA of Resource/Railroad (`rel`, e.g. "mainingame/Tint_box.tga").
    pub fn tga(&mut self, rel: &str) -> Option<Texture2D> {
        let key = tga_key(rel);
        if let Some(t) = self.cache.get(&key) {
            return t.clone();
        }
        let t = std::fs::read(self.root.join(rel)).ok().and_then(|b| decode_tga(&b)).map(|img| put(&img));
        self.cache.insert(key, t.clone());
        t
    }

    /// A grey skin the theme lays over what is below: `Modulate` (brushed metal) darkens it, `Add`
    /// (shine) lightens it. Here black or white with the matching alpha.
    pub fn veil(&mut self, rel: &str, add: bool) -> Option<Texture2D> {
        let key = format!("veil:{rel}");
        if let Some(t) = self.cache.get(&key) {
            return t.clone();
        }
        let t = std::fs::read(self.root.join(rel)).ok().and_then(|b| decode_tga(&b)).map(|img| {
            // white over the panel's grey (77) adds what the picture says
            let px: Vec<u8> = img
                .pixels
                .chunks(4)
                .flat_map(|c| if add { [255, 255, 255, (c[1] as u32 * 255 / 178).min(255) as u8] } else { [0, 0, 0, 255 - c[1]] })
                .collect();
            let t = Texture2D::from_rgba8(img.width as u16, img.height as u16, &px);
            t.set_filter(FilterMode::Linear);
            t
        });
        self.cache.insert(key, t.clone());
        t
    }

    /// The shape of a picture in white: the theme gives such ones a colour of its own.
    pub fn shape(&mut self, name: &str) -> Option<Texture2D> {
        let key = format!("shape:{}", name.to_ascii_lowercase());
        if let Some(t) = self.cache.get(&key) {
            return t.clone();
        }
        let t = self.assets.as_ref().and_then(|a| picture(name, &a.read(name).ok()?)).map(|mut img| {
            img.pixels.chunks_mut(4).for_each(|p| p[..3].fill(255));
            put(&img)
        });
        self.cache.insert(key, t.clone());
        t
    }

    /// How many logos for trains there are: `train_decal_1.dds` and on to the first number missing, 20 in the original and more with a player's own.
    pub fn logos(&self) -> u8 {
        let has = |n: &u8| self.assets.as_ref().is_some_and(|a| a.contains(&format!("train_decal_{n}.dds")));
        (1..=u8::MAX).take_while(has).last().unwrap_or(1)
    }

    pub fn get(&mut self, name: &str) -> Option<Texture2D> {
        let key = name.to_ascii_lowercase();
        if let Some(t) = self.cache.get(&key) {
            return t.clone();
        }
        let t = self.assets.as_ref().and_then(|a| picture(&key, &a.read(&key).ok()?)).map(|img| put(&img));
        self.cache.insert(key, t.clone());
        t
    }
}

fn tga_key(rel: &str) -> String {
    format!("tga:{}", rel.to_ascii_lowercase())
}

/// Actions the HUD buttons stand for (main maps them onto the keys).
pub mod act {
    pub const TRACK: usize = 0;
    pub const STATION: usize = 1;
    pub const SIGNAL: usize = 2;
    pub const BUY: usize = 3;
    pub const MARKET: usize = 4;
    pub const GOALS: usize = 5;
    pub const LOG: usize = 6;
    pub const PARALLEL: usize = 7;
    pub const PAUSE: usize = 8;
    pub const PLAY: usize = 9;
    pub const SLOWER: usize = 10;
    pub const FASTER: usize = 11;
    pub const SAVE: usize = 12;
    pub const FINANCE: usize = 13;
    pub const TRAINS: usize = 14;
    pub const GOODS: usize = 15;
    pub const INDUSTRIES: usize = 16;
    pub const PATENTS: usize = 17;
    pub const CENTER: usize = 18;
    pub const CITY: usize = 19;
    pub const CYCLE: usize = 20;
}

/// The original in-game interface (Resource/Railroad/mainingame): the main panel with the
/// minimap bottom left, the button strip top left, cash and date top right; the game's
/// own fonts (Resource/Railroad/fonts).
pub struct Hud {
    main: Option<Texture2D>,
    upper_left: Option<Texture2D>,
    upper_right: Option<Texture2D>,
    /// 4 columns (buy train, station, track, parallel track) × 4 states, 54×44.
    buttons: Option<Texture2D>,
    /// 14 icons × 4 states, 27×27.
    small: Option<Texture2D>,
    nav: Option<Texture2D>,
}

fn tga(install: &Path, name: &str) -> Option<Texture2D> {
    let img = decode_tga(&std::fs::read(smr_game::files::file(install, &format!("Resource/Railroad/mainingame/{name}"))).ok()?)?;
    let t = Texture2D::from_rgba8(img.width as u16, img.height as u16, &img.pixels);
    t.set_filter(FilterMode::Linear);
    Some(t)
}

/// (sheet column, action) of the main panel's big buttons, top to bottom.
const BIG: [(usize, usize); 4] = [(0, act::BUY), (1, act::STATION), (2, act::TRACK), (3, act::PARALLEL)];
/// (icon, action) of the top left bar: Financial, Competition, Victory, Trains,
/// Goods, Industries, Patents; icons of Int_MinimapButtons.
const STRIP: [(usize, usize); 7] =
    [(7, act::FINANCE), (9, act::MARKET), (8, act::GOALS), (10, act::TRAINS), (11, act::GOODS), (12, act::INDUSTRIES), (13, act::PATENTS)];
const STRIP_X: [f32; 7] = [5.0, 36.0, 69.0, 100.0, 132.0, 164.0, 196.0];
/// (icon, action) of the main panel's left sockets: CenterCamera, GameEvent, GoToCity and
/// Chat (ours: signals, there is no chat).
const SIDE: [(usize, usize); 4] = [(0, act::CENTER), (1, act::LOG), (2, act::CITY), (3, act::SIGNAL)];

fn big_rect(i: usize) -> Rect {
    Rect::new(277.0, panel_y() + [13.0, 63.0, 113.0, 164.0][i], 54.0, 44.0)
}

fn strip_rect(i: usize) -> Rect {
    Rect::new(STRIP_X[i], 4.0, 26.0, 26.0)
}

/// Main panel top (`(0, H−218)`).
fn panel_y() -> f32 {
    screen_height() - 218.0
}

/// Sockets of the main panel's left column.
fn side_rect(i: usize) -> Rect {
    Rect::new(23.0, panel_y() + [32.0, 74.0, 117.0, 159.0][i], 27.0, 27.0)
}

/// Top right bar `(W−534, 0)`: game speed (Play → FFPlay → HalfPlay), Pause, Menu.
fn corner_rects() -> [Rect; 3] {
    let x = screen_width() - 534.0;
    [Rect::new(x + 430.0, 4.0, 26.0, 26.0), Rect::new(x + 463.0, 4.0, 26.0, 26.0), Rect::new(x + 503.0, 4.0, 26.0, 26.0)]
}

impl Hud {
    pub fn new(install: &Path) -> Self {
        Self {
            main: tga(install, "Int_MainUI.tga"),
            upper_left: tga(install, "Int_Main_UpperLeft.tga"),
            upper_right: tga(install, "Int_Main_UpperRight.tga"),
            buttons: tga(install, "Int_Main_buttons.tga"),
            small: tga(install, "Int_MinimapButtons.tga"),
            nav: tga(install, "Int_NavButtons.tga"),
        }
    }

    /// The action under the mouse, if any.
    pub fn action_at(&self, m: Vec2) -> Option<usize> {
        Self::button_at(m).map(|b| b.1)
    }

    /// The button under the mouse and its action.
    fn button_at(m: Vec2) -> Option<(Rect, usize)> {
        let big = (0..4).map(|i| (big_rect(i), BIG[i].1));
        let side = (0..4).map(|i| (side_rect(i), SIDE[i].1));
        let strip = (0..7).map(|i| (strip_rect(i), STRIP[i].1));
        let corner = corner_rects().into_iter().zip([act::CYCLE, act::PAUSE, act::SAVE]);
        big.chain(side).chain(strip).chain(corner).inspect(|b| crate::monkey::spot(b.0)).filter(|b| b.0.contains(m)).last()
    }

    /// Is the mouse over any part of the HUD, the end of the closed side panel with it?
    pub fn covers(&self, m: Vec2) -> bool {
        self.panels().iter().any(|r| r.contains(m))
    }

    /// The minimap, closed side panel and the two bars at the top.
    pub fn panels(&self) -> [Rect; 4] {
        let h = screen_height();
        [
            Rect::new(0.0, h - 218.0, 344.0, 219.0),
            Rect::new(344.0, h - 187.0, 31.0, 183.0),
            Rect::new(0.0, 0.0, 233.0, 43.0),
            Rect::new(screen_width() - 534.0, 0.0, 535.0, 42.0),
        ]
    }

    fn cell(t: &Texture2D, src: Rect, dst: Rect) {
        draw_texture_ex(
            t,
            dst.x,
            dst.y,
            WHITE,
            DrawTextureParams { source: Some(src), dest_size: Some(vec2(dst.w, dst.h)), ..Default::default() },
        );
    }

    /// Frames, buttons (row 0 normal, 1 hover, 2 active), cash, date and speed.
    /// `speed`: 0 half, 1 normal, 2 fast (the speed button's icon).
    pub fn draw(&self, mouse: Vec2, active: &[usize], cash: &str, date: &str, speed: usize, signal: Option<&Texture2D>) {
        let h = screen_height();
        let state = |r: Rect, a: usize| {
            if active.contains(&a) {
                2.0
            } else if r.contains(mouse) {
                1.0
            } else {
                0.0
            }
        };
        if let Some(t) = &self.upper_left {
            draw_texture(t, 0.0, 0.0, WHITE);
        }
        if let Some(t) = &self.small {
            for (i, &(icon, a)) in STRIP.iter().enumerate() {
                let r = strip_rect(i);
                Self::cell(t, Rect::new(icon as f32 * 27.0, state(r, a) * 27.0, 27.0, 27.0), r);
            }
        }
        let x = screen_width() - 534.0;
        if let Some(t) = &self.upper_right {
            draw_texture(t, x, 0.0, WHITE);
        }
        // right-aligned in their labels, the shadow within: cash (54, 5) 128×22, date (227, 5) 182×22
        for (s, end) in [(cash, 54.0 + 128.0), (date, 227.0 + 182.0)] {
            bright(s, x + end - 1.0 - measure(s, 14.0), 20.0);
        }
        let c = corner_rects();
        let paused = active.contains(&act::PAUSE);
        match (speed, &self.nav, &self.small) {
            (1, _, Some(t)) | (_, None, Some(t)) => Self::cell(t, Rect::new(4.0 * 27.0, state(c[0], usize::MAX) * 27.0, 27.0, 27.0), c[0]),
            (s, Some(n), _) => {
                let col = if s == 2 { 2.0 } else { 3.0 };
                Self::cell(n, Rect::new(col * 27.0, state(c[0], usize::MAX) * 27.0, 27.0, 27.0), c[0])
            }
            _ => {}
        }
        if let Some(t) = &self.small {
            let p = if paused { 2.0 } else { state(c[1], usize::MAX) };
            Self::cell(t, Rect::new(5.0 * 27.0, p * 27.0, 27.0, 27.0), c[1]);
            Self::cell(t, Rect::new(6.0 * 27.0, state(c[2], usize::MAX) * 27.0, 27.0, 27.0), c[2]);
        }
        if let Some(t) = &self.main {
            draw_texture(t, 0.0, h - 218.0, WHITE);
        }
        if let Some(t) = &self.buttons {
            for (i, &(col, a)) in BIG.iter().enumerate() {
                let r = big_rect(i);
                Self::cell(t, Rect::new(col as f32 * 54.0, state(r, a) * 44.0, 54.0, 44.0), r);
            }
        }
        if let Some(t) = &self.small {
            for (i, &(icon, a)) in SIDE.iter().enumerate().take(3) {
                let r = side_rect(i);
                Self::cell(t, Rect::new(icon as f32 * 27.0, state(r, a) * 27.0, 27.0, 27.0), r);
            }
        }
        if let Some(t) = signal {
            let r = side_rect(3);
            let tint = if active.contains(&act::SIGNAL) {
                YELLOW
            } else if r.contains(mouse) {
                Color::new(1.0, 1.0, 0.8, 1.0)
            } else {
                WHITE
            };
            draw_texture_ex(t, r.x, r.y, tint, DrawTextureParams { dest_size: Some(vec2(r.w, r.h)), ..Default::default() });
        }
        if let Some((r, a)) = Self::button_at(mouse) {
            tips::over(r, mouse, tips::button(a, speed, paused));
        }
    }
}

/// Company colours: the player-slot table (RGBA floats, passed to the player
/// constructor the original): blue, red, green, orange.
pub fn owner_color(p: usize) -> Color {
    // the original's four, then ours for more rivals
    const COLOURS: [[f32; 3]; 11] = [
        [0.3, 0.3, 1.0],
        [1.0, 0.1, 0.1],
        [0.2, 0.6352, 0.2],
        [1.0, 0.6352, 0.2],
        [0.72, 0.35, 0.95],
        [0.1, 0.85, 0.9],
        [1.0, 0.45, 0.75],
        [0.97, 0.93, 0.2],
        [0.95, 0.95, 0.95],
        [0.62, 0.38, 0.18],
        [0.62, 0.95, 0.35],
    ];
    let [r, g, b] = COLOURS[p % COLOURS.len()];
    Color::new(r, g, b, 1.0)
}

/// A name the player gave to a train.
pub const NAMED: Color = Color::new(1.0, 1.0, 15.0 / 255.0, 1.0);

pub fn minimap_rect() -> Rect {
    Rect::new(70.0, panel_y() + 18.0, 185.0, 185.0)
}

/// World position under a minimap point.
pub fn minimap_pick(mouse: Vec2, half: f32) -> Option<[f32; 2]> {
    let r = minimap_rect();
    r.contains(mouse).then(|| [((mouse.x - r.x) / r.w * 2.0 - 1.0) * half, (1.0 - (mouse.y - r.y) / r.h * 2.0) * half])
}

/// The minimap: scenario picture, the player's stations, goods, and above them the trains and
/// the outline of the view `foot`; those two are not there with the options open.
pub fn draw_minimap(
    ground: Option<&Texture2D>,
    game: &smr_game::game::Game,
    foot: Option<[[f32; 2]; 4]>,
    trade: &[smr_game::game::Partner],
    good: Option<(usize, Option<Texture2D>)>,
    tex: &mut UiTex,
) {
    let r = minimap_rect();
    let half = game.world.map_half();
    let at = |p: [f32; 2]| vec2(r.x + (p[0] / half + 1.0) * 0.5 * r.w, r.y + (1.0 - p[1] / half) * 0.5 * r.h);
    // track shows only as far as the picture itself shows it
    if let Some(t) = ground {
        draw_texture_ex(
            t,
            r.x,
            r.y,
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(r.w, r.h)), flip_y: !smr_game::native_metal(), ..Default::default() },
        );
    }
    // the player's own stations
    for s in (0..game.net.stations.len()).filter(|&s| game.net.stations[s].owner == 0) {
        let q = game.net.station_centre(s);
        let p = at([q[0], q[1]]);
        draw_circle(p.x, p.y, 4.5, owner_color(0));
    }
    // the place pointed at and all it trades with: what is made there, "goods
    // needed" where they only take; an industry of its own by what it makes, a city by houses
    for q in trade {
        let c = at([game.seen_at(q.place)[0], game.seen_at(q.place)[1]]);
        let to = |src| DrawTextureParams { source: src, dest_size: Some(vec2(20.0, 20.0)), ..Default::default() };
        match q.good {
            Some(_) if q.deal == smr_game::game::Deal::Demands => {
                if let Some(t) = tex.get("NeedGoodsHere.tga") {
                    draw_texture_ex(&t, c.x - 10.0, c.y - 10.0, WHITE, to(None));
                }
            }
            Some(g) => {
                good_icon(&game.world.goods[g], c.x - 10.0, c.y - 10.0, 20.0);
            }
            None => {
                if let Some(t) = tex.get("CargoIcons64.tga") {
                    draw_texture_ex(&t, c.x - 10.0, c.y - 10.0, WHITE, to(Some(Rect::new(192.0, 128.0, 63.0, 63.0))));
                }
            }
        }
    }
    // a good of the list: its icon where it is made, "goods needed" where it is only taken
    //
    if let Some((g, need)) = good {
        let (makers, takers) = game.good_places(g);
        let place = |p: usize| at([game.seen_at(p)[0], game.seen_at(p)[1]]);
        if let Some(t) = need {
            for q in takers.into_iter().map(place) {
                draw_texture_ex(
                    &t,
                    q.x - 10.0,
                    q.y - 10.0,
                    WHITE,
                    DrawTextureParams { dest_size: Some(vec2(20.0, 20.0)), ..Default::default() },
                );
            }
        }
        for q in makers.into_iter().map(place) {
            good_icon(&game.world.goods[g], q.x - 10.0, q.y - 10.0, 20.0);
        }
    }
    let Some(foot) = foot else { return };
    // both are cut off at the picture's edge
    crate::reports::clip(Some(Rect::new(r.x + 1.0, r.y, r.w - 2.0, r.h)));
    // every train as a 3 px dot
    for t in &game.trains {
        let (q, _) = t.pose(&game.net, t.dist);
        let p = at([q[0], q[1]]);
        draw_rectangle(p.x - 1.5, p.y - 1.5, 3.0, 3.0, owner_color(t.owner));
    }
    for k in 0..4 {
        let (a, b) = (at(foot[k]), at(foot[(k + 1) % 4]));
        draw_line(a.x, a.y, b.x, b.y, 1.0, WHITE);
    }
    crate::reports::clip(None);
}

/// TGA (uncompressed or RLE, 24/32-bit) to RGBA rows top-down; the UI files in
/// Resource/Railroad are not all in the plain 32-bit form `smr_assets` reads.
pub use smr_game::tga::decode as decode_tga;

/// Shared look of the panels: the theme's riveted frame (`panel_frame.tga`, 9-slice) on
/// a dark fill (ours: the original's panel layouts differ), and the fonts.
#[derive(Default)]
struct Kit {
    frame: Option<Texture2D>,
    /// The font files by [`Face`], and the fonts made of them so far, one for each size.
    files: [Option<Vec<u8>>; 8],
    fonts: HashMap<(Face, u16), Option<Font>>,
    /// The slide-out panel beside the main panel (mainingame/Int_Main_Slide.tga, 273×183).
    /// Title bar, border and push buttons of the theme's windows.
    title: Option<Texture2D>,
    border: Option<Texture2D>,
    button: Option<Texture2D>,
}

thread_local! {
    static KIT: std::cell::RefCell<Kit> = std::cell::RefCell::default();
    static STAINS: std::cell::RefCell<Stains> = std::cell::RefCell::default();
}

/// The font of `face` with its letters fitted to `size`; the charts' letters are only scaled.
fn font(face: Face, size: f32) -> Option<Font> {
    KIT.with(|k| {
        let Kit { files, fonts, .. } = &mut *k.borrow_mut();
        let file = files[face as usize].as_ref().or(files[Face::Bold as usize].as_ref())?;
        let size = if face.of_charts() { 0 } else { size as u16 };
        if fonts.len() > 40 {
            // what is written with them so far is drawn first: their letters' pictures go at once
            // SAFETY: render thread
            unsafe { get_internal_gl() }.flush();
            fonts.clear();
        }
        let make = || {
            let fitted = if size == 0 { None } else { smr_game::letters::fitted(file, size) };
            load_ttf_font_from_bytes(fitted.as_ref().unwrap_or(file)).ok()
        };
        fonts.entry((face, size)).or_insert_with(make).clone()
    })
}

pub fn init_kit(install: &Path) {
    let dir = Folder::new(install, "Resource/Railroad");
    let frame = std::fs::read(dir.join("panel_frame.tga")).ok().and_then(|b| decode_tga(&b)).map(|img| {
        let t = Texture2D::from_rgba8(img.width as u16, img.height as u16, &img.pixels);
        t.set_filter(FilterMode::Linear);
        t
    });
    let arial = |file: &str, mac: &str| {
        let all = [
            format!("C:/Windows/Fonts/{file}.ttf"),
            format!("/System/Library/Fonts/Supplemental/{mac}.ttf"),
            format!("/Library/Fonts/{mac}.ttf"),
        ];
        all.iter().find_map(|p| std::fs::read(p).ok())
    };
    let own = |name: &str| std::fs::read(dir.join(format!("fonts/{name}"))).ok();
    let files = [
        own("GARA.TTF"),
        own("GARABD.TTF"),
        own("GARAIT.TTF"),
        arial("arial", "Arial"),
        own("COPPERPLATE.ttf"),
        own("AnglicanText.ttf"),
        own("ARIBLK.TTF"),
        arial("arialbd", "Arial Bold"),
    ];
    let art = |name: &str| {
        let img = decode_tga(&std::fs::read(dir.join(name)).ok()?)?;
        let t = Texture2D::from_rgba8(img.width as u16, img.height as u16, &img.pixels);
        t.set_filter(FilterMode::Linear);
        Some(t)
    };
    let (title, border, button) = (art("wintitle.tga"), art("winborder.tga"), art("button.tga"));
    KIT.with(|k| *k.borrow_mut() = Kit { frame, files, fonts: HashMap::new(), title, border, button });
    goods_of(install);
}

/// The goods' icons come from here, of a player's map its own first.
pub fn goods_of(install: &Path) {
    let found = Assets::open(install).ok().map(|a| (Folder::new(install, "Resource/Railroad/GoodIcons"), a));
    ICONS.with(|c| *c.borrow_mut() = GoodIcons { found, read: HashMap::new() });
}

/// The small pictures of goods that stand in lines of text.
#[derive(Default)]
struct GoodIcons {
    found: Option<(Folder, Assets)>,
    read: HashMap<String, Option<Texture2D>>,
}

/// The shadow a pixel down and right of the theme's light letters (`TextShadow_Default`).
pub const SHADE: Color = Color::new(0.0, 0.0, 0.0, 192.0 / 255.0);

/// `text` with a dark drop shadow (for the see-through slide-out).
pub fn text_shadow(s: impl AsRef<str>, x: f32, y: f32, size: f32, color: Color) {
    dropped(s.as_ref(), x, y, size, Face::Bold, color, SHADE);
}

/// `s` with the shadow most of the theme's fonts have: the same letters in `shade` a
/// pixel down and right.
pub fn dropped(s: &str, x: f32, y: f32, size: f32, face: Face, color: Color, shade: Color) {
    say(s, x + 1.0, y + 1.0, size, face, shade);
    say(s, x, y, size, face, color);
}

/// `s` in the 14 px letters of labels, buttons, lists and menus (`Size2`), whose shadow is a stain
/// of `shade` all round them.
pub fn soft(s: &str, x: f32, y: f32, face: Face, color: Color, shade: Color) {
    let s = &*tr(s);
    STAINS.with(|k| {
        let (mut k, mut x) = (k.borrow_mut(), x.floor());
        for c in s.chars() {
            let (from, at, step) = k.letter(face, c);
            if let Some(t) = k.sheet.as_ref().filter(|_| from.w > 0.0) {
                draw_texture_ex(t, x + at.x, y.floor() + at.y, shade, DrawTextureParams { source: Some(from), ..Default::default() });
            }
            x += step;
        }
    });
    say(s, x, y, 14.0, face, color);
}

/// The stains (`smr_game::letters::shadow`) of the letters written so far, on one picture.
#[derive(Default)]
struct Stains {
    sheet: Option<Texture2D>,
    fitted: HashMap<Face, Option<Vec<u8>>>,
    /// Where on the sheet a letter's stain is, its corner seen from the pen, the way to the next
    /// letter.
    letters: HashMap<(Face, char), (Rect, Vec2, f32)>,
}

impl Stains {
    fn letter(&mut self, face: Face, c: char) -> (Rect, Vec2, f32) {
        // a stain takes 18 px at most
        const CELL: usize = 20;
        const ROW: usize = 25;
        if let Some(l) = self.letters.get(&(face, c)) {
            return *l;
        }
        if self.letters.len() == ROW * ROW {
            self.letters.clear();
        }
        let sheet = self
            .sheet
            .get_or_insert_with(|| Texture2D::from_rgba8((CELL * ROW) as u16, (CELL * ROW) as u16, &[0; CELL * ROW * CELL * ROW * 4]));
        let file = self.fitted.entry(face).or_insert_with(|| {
            KIT.with(|k| {
                let files = &k.borrow().files;
                smr_game::letters::fitted(files[face as usize].as_ref().or(files[Face::Bold as usize].as_ref())?, 14)
            })
        });
        let step = said(c.encode_utf8(&mut [0; 4]), 14.0, face);
        let mut made = (Rect::default(), Vec2::ZERO, step);
        if let Some(s) = file.as_ref().and_then(|f| smr_game::letters::shadow(f, c)) {
            let (cell, high) = (self.letters.len(), s.alpha.len() / s.width);
            let (x, y) = (cell % ROW * CELL, cell / ROW * CELL);
            let mut picture = Image::gen_image_color(CELL as u16, CELL as u16, Color::new(1.0, 1.0, 1.0, 0.0));
            for (i, a) in s.alpha.iter().enumerate() {
                let (i, j) = (i % s.width, i / s.width);
                if i < CELL && j < CELL {
                    picture.bytes[(j * CELL + i) * 4 + 3] = *a;
                }
            }
            sheet.update_part(&picture, x as i32, y as i32, CELL as i32, CELL as i32);
            made =
                (Rect::new(x as f32, y as f32, s.width.min(CELL) as f32, high.min(CELL) as f32), vec2(s.left as f32, -s.top as f32), step);
        }
        self.letters.insert((face, c), made);
        made
    }
}

/// `draw_text` in the UI font.
pub fn text(s: impl AsRef<str>, x: f32, y: f32, size: f32, color: Color) {
    say(s.as_ref(), x, y, size, Face::Bold, color);
}

/// Width of `s` in the UI font.
pub fn measure(s: &str, size: f32) -> f32 {
    said(s, size, Face::Bold)
}

/// The cuts of the interface font (`RailroadTheme_Common.thm`), and the charts' Arial (the
/// system's own file).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Normal,
    Bold,
    Italic,
    Sans,
    /// The map's Copperplate, its small letters small capitals.
    City,
    /// The newspaper's name and headline.
    Mast,
    Headline,
    SansBold,
}

impl Face {
    /// Each letter of a chart takes whole pixels, as ChartDirector sets them.
    pub fn of_charts(self) -> bool {
        matches!(self, Face::Sans | Face::SansBold)
    }
}

/// The width of a chart's letter where Arial's own table for the size (`hdmx`) does not just round it.
fn set_width(c: char, size: f32, face: Face) -> Option<f32> {
    let table: &[(&str, f32)] = match (face, size as u32) {
        (Face::SansBold, 11) => {
            &[("!:;", 3.0), ("r", 5.0), ("EF", 6.0), ("BDHKNRUeks", 7.0), ("GOQV", 8.0), ("%", 9.0), ("Mw", 10.0), ("m", 11.0)]
        }
        (_, 11) => &[("!I|", 2.0), ("f", 4.0), ("Jk", 5.0), ("EFPT", 6.0), ("CDHNRU", 7.0), ("AGMOQVYm", 8.0), ("w", 10.0)],
        (_, 13) => &[("!If", 3.0), ("^v", 5.0), ("J", 6.0), ("TXZ", 7.0), ("W", 13.0)],
        (_, 19) => &[("y", 9.0), ("a", 10.0)],
        (_, 29) => &[("i", 7.0)],
        _ => &[],
    };
    table.iter().find(|t| t.0.contains(c)).map(|t| t.1)
}

/// The letters of a chart's text and where each stands from its start; the text's width.
fn spaced(s: &str, size: f32, face: Face, mut each: impl FnMut(&str, f32, Option<&Font>)) -> f32 {
    let (font, mut x) = (font(face, size), 0.0);
    for letter in s.chars() {
        let mut room = [0; 4];
        let c = &*letter.encode_utf8(&mut room);
        each(c, x, font.as_ref());
        x += set_width(letter, size, face).unwrap_or_else(|| measure_text(c, font.as_ref(), size as u16, 1.0).width.round());
    }
    x
}

/// `s` in the cut `face` at (x, baseline y), on whole pixels as in the original.
pub fn say(s: &str, x: f32, y: f32, size: f32, face: Face, color: Color) {
    typed(&tr(s), x, y, size, face, color);
}

/// [`say`] of what somebody typed, whatever it means.
pub fn typed(s: &str, x: f32, y: f32, size: f32, face: Face, color: Color) {
    if face.of_charts() {
        spaced(s, size, face, |c, dx, font| {
            _ = draw_text_ex(c, x + dx, y, TextParams { font, font_size: size as u16, color, ..Default::default() })
        });
        return;
    }
    draw_text_ex(
        s,
        x.floor(),
        y.floor(),
        TextParams { font: font(face, size).as_ref(), font_size: size as u16, color, ..Default::default() },
    );
}

/// `s` in a chart's letters written upwards from (x, y): the name of an upright axis.
pub fn say_up(s: &str, x: f32, y: f32, size: f32, face: Face, color: Color) {
    let s = &*tr(s);
    let rotation = -std::f32::consts::FRAC_PI_2;
    spaced(s, size, face, |c, dx, font| {
        _ = draw_text_ex(c, x, y - dx, TextParams { font, font_size: size as u16, rotation, color, ..Default::default() })
    });
}

/// Width of what [`say`] writes.
pub fn said(s: &str, size: f32, face: Face) -> f32 {
    typed_width(&tr(s), size, face)
}

/// Width of what [`typed`] writes.
pub fn typed_width(s: &str, size: f32, face: Face) -> f32 {
    if face.of_charts() {
        return spaced(s, size, face, |_, _, _| ());
    }
    measure_text(s, font(face, size).as_ref(), size as u16, 1.0).width
}

/// Where `s` starts in the middle of the `w` pixels from `x`: both halves in whole pixels.
pub fn middle(s: &str, size: f32, face: Face, x: f32, w: f32) -> f32 {
    (x + (w * 0.5).floor() - (said(s, size, face) * 0.5).floor()).floor()
}

/// Copperplate from `x`, with a shadow in place of the map labels' outline.
pub fn caps(s: &str, x: f32, y: f32, size: f32, color: Color) {
    say(s, x + 1.0, y + 1.0, size, Face::City, Color::new(0.0, 0.0, 0.0, 0.8));
    say(s, x, y, size, Face::City, color);
}

/// Width of a [`caps_label`].
pub fn caps_width(s: &str, size: f32) -> f32 {
    said(s, size, Face::City)
}

/// Map label in Copperplate (city names, "supplies" lines), centred on `x`, with a dark
/// outline like the original's.
pub fn caps_label(s: &str, x: f32, y: f32, size: f32, color: Color) {
    let x = x - caps_width(s, size) * 0.5;
    let outline = Color::new(0.0, 0.0, 0.0, 0.75);
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (1.0, 1.0)] {
        say(s, x + dx, y + dy, size, Face::City, outline);
    }
    say(s, x, y, size, Face::City, color);
}

/// A framed panel.
pub fn panel(x: f32, y: f32, w: f32, h: f32) {
    // the frame sits outside the content box
    let (x, y, w, h) = (x - 8.0, y - 6.0, w + 16.0, h + 12.0);
    draw_rectangle(x, y, w, h, Color::new(0.11, 0.10, 0.09, 0.88));
    KIT.with(|k| {
        let Some(t) = &k.borrow().frame else { return };
        let (tw, th, b) = (t.width(), t.height(), 14.0f32);
        let b = b.min(w * 0.5).min(h * 0.5);
        let tint = Color::new(0.80, 0.76, 0.68, 1.0);
        let xs = [(0.0, b, x, b), (b, tw - 2.0 * b, x + b, w - 2.0 * b), (tw - b, b, x + w - b, b)];
        let ys = [(0.0, b, y, b), (b, th - 2.0 * b, y + b, h - 2.0 * b), (th - b, b, y + h - b, b)];
        for (j, &(sy, sh, dy, dh)) in ys.iter().enumerate() {
            for (i, &(sx, sw, dx, dw)) in xs.iter().enumerate() {
                if i == 1 && j == 1 {
                    continue;
                }
                draw_texture_ex(
                    t,
                    dx,
                    dy,
                    tint,
                    DrawTextureParams { source: Some(Rect::new(sx, sy, sw, sh)), dest_size: Some(vec2(dw, dh)), ..Default::default() },
                );
            }
        }
    });
}

/// Height of the title strip of a report.
/// Part `src` of a picture stretched to `to`, its edges (left, top, right, bottom) kept.
fn skin(t: &Texture2D, src: Rect, to: Rect, m: [f32; 4], centre: bool) {
    nine(t, src, to, m, if centre { Fill::Stretch } else { Fill::None }, WHITE);
}

/// What a skin's middle does (`GFC_BITMAPSKIN_CENTER_*`).
#[derive(Clone, Copy, PartialEq)]
pub enum Fill {
    None,
    Stretch,
    Tile,
    /// The edges are repeated as well (`GFC_BITMAPSKIN_SIDES_TILE`): with the middle, and without.
    Tiles,
    Rim,
}

/// `t` stretched over `to`, its light added to what is there.
pub fn shine(t: &Texture2D, to: Rect) {
    lighten(|| draw_texture_ex(t, to.x, to.y, WHITE, DrawTextureParams { dest_size: Some(vec2(to.w, to.h)), ..Default::default() }));
}

thread_local!(static ADD: std::cell::RefCell<std::cell::OnceCell<Option<Material>>> = const {std::cell::RefCell::new(std::cell::OnceCell::new())});

#[cfg(target_vendor = "apple")]
pub fn reset_context() {
    ADD.take();
    ICONS.take();
    KIT.take();
    STAINS.take();
}

/// The light of the pictures `draw` draws is added to what is there.
fn lighten(draw: impl FnOnce()) {
    use macroquad::miniquad::{BlendFactor, BlendState, Equation, PipelineParams};
    const VERT: &str = "#version 100\nattribute vec3 position; attribute vec2 texcoord; varying vec2 uv; uniform mat4 Model; uniform mat4 Projection;\nvoid main() { gl_Position = Projection * Model * vec4(position, 1.0); uv = texcoord; }";
    const FRAG: &str = "#version 100\nprecision mediump float; varying vec2 uv; uniform sampler2D Texture;\nvoid main() { gl_FragColor = vec4(texture2D(Texture, uv).rgb, 0.0); }";
    ADD.with_borrow(|cache| {
        let m = cache.get_or_init(|| {
            load_material(
                if smr_game::native_metal() {
                    ShaderSource::Msl { program: concat!(include_str!("../shaders/common.metal"), include_str!("../shaders/quad.metal")) }
                } else {
                    ShaderSource::Glsl { vertex: VERT, fragment: FRAG }
                },
                MaterialParams {
                    pipeline_params: PipelineParams {
                        color_blend: Some(BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::One)),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .ok()
        });
        let Some(m) = m else { return };
        gl_use_material(m);
        draw();
        gl_use_default_material();
    });
}

/// The thin frame of a panel without a style of its own (`GFC_Control_StandardBorder`).
pub fn thin_frame(tex: &mut UiTex, r: Rect) {
    if let Some(t) = tex.tga("border.tga") {
        let h = t.height() / 2.0;
        let row = |k: f32| nine(&t, Rect::new(0.0, k * h, t.width(), h), r, [5.0; 4], Fill::None, WHITE);
        row(0.0);
        lighten(|| row(1.0));
    }
}

/// A skin of the theme: part `src` of a picture over `to`, its edges (left, top, right, bottom)
/// kept, times `tint`.
pub fn nine(t: &Texture2D, src: Rect, to: Rect, [l, top, r, b]: [f32; 4], centre: Fill, tint: Color) {
    let xs = [(src.x, l, to.x, l), (src.x + l, src.w - l - r, to.x + l, to.w - l - r), (src.x + src.w - r, r, to.x + to.w - r, r)];
    let ys =
        [(src.y, top, to.y, top), (src.y + top, src.h - top - b, to.y + top, to.h - top - b), (src.y + src.h - b, b, to.y + to.h - b, b)];
    for (j, &(sy, sh, dy, dh)) in ys.iter().enumerate() {
        for (i, &(sx, sw, dx, dw)) in xs.iter().enumerate() {
            let middle = i == 1 && j == 1;
            if middle && matches!(centre, Fill::None | Fill::Rim) || dw <= 0.0 || dh <= 0.0 || sw <= 0.0 || sh <= 0.0 {
                continue;
            }
            let corner = i != 1 && j != 1;
            if middle && centre == Fill::Tile || !corner && matches!(centre, Fill::Tiles | Fill::Rim) {
                tile(t, Rect::new(sx, sy, sw, sh), Rect::new(dx, dy, dw, dh), tint);
                continue;
            }
            draw_texture_ex(
                t,
                dx,
                dy,
                tint,
                DrawTextureParams { source: Some(Rect::new(sx, sy, sw, sh)), dest_size: Some(vec2(dw, dh)), ..Default::default() },
            );
        }
    }
}

/// Part `src` of a picture repeated over `to`.
pub fn tile(t: &Texture2D, src: Rect, to: Rect, tint: Color) {
    let mut y = 0.0;
    while y < to.h {
        let h = src.h.min(to.h - y);
        let mut x = 0.0;
        while x < to.w {
            let w = src.w.min(to.w - x);
            draw_texture_ex(
                t,
                to.x + x,
                to.y + y,
                tint,
                DrawTextureParams { source: Some(Rect::new(src.x, src.y, w, h)), dest_size: Some(vec2(w, h)), ..Default::default() },
            );
            x += w;
        }
        y += h;
    }
}

/// A plate of the new-engine screen: `featuretrain/topwindow.tga` or `bottomwindow.tga`.
pub fn plate(tex: &mut UiTex, r: Rect, top: bool) {
    let (name, m) =
        if top { ("featuretrain/topwindow.tga", [51.0; 4]) } else { ("featuretrain/bottomwindow.tga", [25.0, 18.0, 25.0, 18.0]) };
    match tex.tga(name) {
        Some(t) => skin(&t, Rect::new(0.0, 0.0, t.width(), t.height()), r, m, true),
        None => panel(r.x, r.y, r.w, r.h),
    }
}

/// A titled window as the original's theme draws it (RailroadTheme_Window.thm): title bar,
/// riveted border, dark see-through inside.
pub fn window(r: Rect, title: &str) {
    window_over(r, title, 215);
}

/// The same with a ground that lets as much shine through as `cover` of 255 leaves: one with much
/// small text is hard to read over other text (ours).
pub fn window_over(r: Rect, title: &str, cover: u8) {
    crate::hold::window(r);
    focus::window(r, title);
    const TITLE: f32 = 29.0;
    draw_rectangle(r.x + 5.0, r.y + 20.0, r.w - 10.0, r.h - 24.0, Color::from_rgba(50, 49, 46, cover));
    KIT.with(|k| {
        let k = k.borrow();
        // the pictures have 3 px of shadow around
        let out = Rect::new(r.x - 3.0, r.y - 1.0, r.w + 6.0, r.h + 5.0);
        if let Some(t) = &k.border {
            let to = Rect::new(out.x, out.y + TITLE, out.w, out.h - TITLE);
            skin(t, Rect::new(0.0, 0.0, t.width(), t.height()), to, [38.0, 24.0, 38.0, 38.0], false);
        }
        if let Some(t) = &k.title {
            skin(t, Rect::new(0.0, 0.0, t.width(), t.height()), Rect::new(out.x, out.y, out.w, TITLE), [29.0, 17.0, 29.0, 10.0], true);
        }
    });
    let x = middle(title, 14.0, Face::Bold, r.x, r.w);
    let ink = if active(r, title) { 26 } else { 90 };
    dropped(title, x, (r.y + 20.0).round(), 14.0, Face::Bold, Color::from_rgba(ink, ink, ink, 255), WHITE);
}

/// Is the window `title` the one clicked in last? The game opens its windows without the keyboard, so their titles are grey until then.
fn active(r: Rect, title: &str) -> bool {
    thread_local! {
        /// The windows seen lately: title, when last, and whether the last click fell into it.
        static SEEN: std::cell::RefCell<Vec<(String, f64, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let now = get_time();
    SEEN.with_borrow_mut(|seen| {
        seen.retain(|s| now - s.1 < 0.5);
        if let Some(s) = seen.iter_mut().find(|s| s.0 == title) {
            s.1 = now;
            if is_mouse_button_pressed(MouseButton::Left) {
                s.2 = r.contains(Vec2::from(mouse_position()));
            }
            return s.2;
        }
        seen.push((title.to_string(), now, false));
        false
    })
}

/// The room in a window seen at `r` (`RailroadTheme_Window.thm`): under the title bar, 15 px in from
/// the pictures' edge on the other sides (the top measured on the era's introduction).
pub fn inside(r: Rect) -> Rect {
    Rect::new(r.x + 12.0, r.y + 34.0, r.w - 24.0, r.h - 45.0)
}

/// What is seen of a window whose pictures take `w` by `h`, in the middle of the screen.
pub fn centred(w: f32, h: f32) -> Rect {
    let (x, y) = (((screen_width() - w) * 0.5).floor(), ((screen_height() - h) * 0.5).floor());
    Rect::new(x + 3.0, y + 1.0, w - 6.0, h - 5.0)
}

/// A message on a window's dark field: `s` in lines no wider than `w`, the first standing on
/// `y`, 18 px apart (measured on the era's introduction); returns where the next would stand.
pub fn message(s: &str, x: f32, y: f32, w: f32) -> f32 {
    let s = &*tr(s);
    let (x, mut y) = (x.round(), y.round());
    for para in s.split('\n') {
        let mut lines = crate::reports::wrap(para, w, 14.0, Face::Bold);
        if lines.is_empty() {
            lines.push(String::new());
        }
        for l in lines {
            bright(&l, x, y);
            y += 18.0;
        }
    }
    y
}

/// `s`, or as much of it as fits in `w` with three dots after it (`GFC_CF_BUTTON_CROP_DOTTED`).
pub fn dotted(s: &str, w: f32, size: f32, face: Face) -> String {
    let s = &*tr(s);
    if typed_width(s, size, face) <= w {
        return s.into();
    }
    let ends = s.char_indices().map(|c| c.0).rev();
    let short = ends.map(|k| format!("{}...", &s[..k])).find(|t| typed_width(t, size, face) <= w).unwrap_or_default();
    lang::done(&short);
    short
}

/// Room a push button takes: its label with the shadow, 8 px on either side, 64 at least; 3 px on
/// every side of it are air.
pub fn push_width(label: &str) -> f32 {
    (said(label, 14.0, Face::Bold) + 18.0).max(64.0)
}

/// A push button of that label whose right edge stands at `right`.
pub fn push_before(right: f32, y: f32, label: &str) -> Rect {
    let w = push_width(label).ceil() - 6.0;
    Rect::new(right - w, y, w, 18.0)
}

/// A window with a message or a question and buttons, as large as they need.
pub struct Popup {
    pub r: Rect,
    lines: Vec<String>,
    at: Vec2,
    pub buttons: Vec<Rect>,
}

impl Popup {
    /// In the middle of the screen, no wider than it. The game's own has its buttons
    /// at the right; that of the interface's library, about files, in the `middle`.
    pub fn new(text: &str, labels: &[&str], middle: bool) -> Self {
        let text = tr(text);
        let (more, high, gap) = if middle { (55.0, 98.0, 8.0) } else { (60.0, 84.0, 0.0) };
        let lines: Vec<String> = text
            .split('\n')
            .flat_map(|p| {
                Some(crate::reports::wrap(p, screen_width() - more, 14.0, Face::Bold))
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| vec![String::new()])
            })
            .collect();
        let row = labels.iter().map(|l| push_width(l)).sum::<f32>() + gap * (labels.len() as f32 - 1.0);
        let wide = lines.iter().map(|l| said(l, 14.0, Face::Bold) + 2.0).fold(row, f32::max);
        let r = centred(wide + more, lines.len() as f32 * 18.0 + high);
        let c = inside(r);
        let mut x = if middle { c.x + ((c.w - row) * 0.5).floor() } else { c.x + c.w - row };
        let y = c.y + c.h - if middle { 30.0 } else { 22.0 };
        let buttons = labels
            .iter()
            .map(|l| {
                let b = Rect::new(x + 3.0, y, push_width(l) - 6.0, 18.0);
                x += push_width(l) + gap;
                b
            })
            .collect();
        let at = if middle { vec2(c.x + 17.0, c.y + 23.0) } else { vec2(c.x + 1.0, c.y + 15.0) };
        Self { r, lines, at, buttons }
    }

    /// It is held by the mouse and moves, as the window `name`.
    pub fn moved(mut self, name: &'static str, mouse: Vec2) -> Self {
        crate::hold::drag(name, crate::hold::moved(name, self.r), mouse);
        let to = crate::hold::moved(name, self.r);
        let by = to.point() - self.r.point();
        (self.r, self.at) = (to, self.at + by);
        self.buttons.iter_mut().for_each(|b| *b = b.offset(by));
        self
    }

    pub fn draw(&self, title: &str, labels: &[&str], mouse: Vec2) {
        window(self.r, title);
        for (k, l) in self.lines.iter().enumerate() {
            bright(l, self.at.x, self.at.y + k as f32 * 18.0);
        }
        for (b, l) in self.buttons.iter().zip(labels) {
            button(*b, l, mouse);
        }
    }
}

/// White letters with a shadow, as most of a window's text (`Size2_Bold`).
pub fn bright(s: &str, x: f32, y: f32) {
    soft(s, x, y, Face::Bold, WHITE, SHADE);
}

/// The theme's push button.
pub fn button(r: Rect, label: &str, mouse: Vec2) {
    button_if(r, label, true, mouse);
}

/// The same, grey when it is off. Its rows: Default, Rollover, Press, Disable; pressed, the label
/// goes a pixel down (`DownOffset_Content`).
pub fn button_if(r: Rect, label: &str, on: bool, mouse: Vec2) {
    push(r, label, 14.0, Face::Bold, on, mouse);
}

/// A push button with its label in another font.
pub fn push(r: Rect, label: &str, size: f32, face: Face, on: bool, mouse: Vec2) {
    crate::monkey::spot(r);
    let row = if !on {
        3.0
    } else if focus::held(r) {
        2.0
    } else if !r.contains(mouse) {
        0.0
    } else if is_mouse_button_down(MouseButton::Left) {
        2.0
    } else {
        1.0
    };
    key_cap(r, label, size, face, row);
    if focus::add(r, if on { Kind::Button } else { Kind::Off }) {
        ring(r);
    }
}

/// A push button that stays in while its option is on.
pub fn toggle(r: Rect, label: &str, down: bool, mouse: Vec2) {
    if down {
        key_cap(r, label, 14.0, Face::Bold, 2.0);
        if focus::add(r, Kind::Button) {
            ring(r);
        }
    } else {
        button(r, label, mouse);
    }
}

/// The blue shine around a button the keys go to.
fn ring(r: Rect) {
    KIT.with(|k| {
        if let Some(t) = &k.borrow().button {
            let h = t.height() / 7.0;
            skin(t, Rect::new(0.0, 6.0 * h, t.width(), h), Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), [7.0; 4], true);
        }
    });
}

/// A push button in the look of row `row` of its pictures.
fn key_cap(r: Rect, label: &str, size: f32, face: Face, row: f32) {
    let on = row != 3.0;
    crate::hold::control(r);
    KIT.with(|k| {
        if let Some(t) = &k.borrow().button {
            let h = t.height() / 7.0;
            skin(t, Rect::new(0.0, row * h, t.width(), h), Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), [7.0; 4], true);
        }
    });
    let x = middle(label, size, face, r.x, r.w);
    // (the line's middle in the button's; larger letters stand lower in theirs)
    let low = if size > 14.0 { 2.0 } else { 0.0 };
    let y = r.y + ((r.h + 7.0) * 0.5).floor() + low + if row == 2.0 { 1.0 } else { 0.0 };
    dropped(label, x, y, size, face, if on { Color::from_rgba(26, 26, 26, 255) } else { Color::from_rgba(90, 90, 90, 255) }, WHITE);
}

/// The theme's check box with its label; `r` = where a click counts, the box 16 px at its left.
pub fn check(tex: &mut UiTex, r: Rect, label: &str, on: bool, mouse: Vec2) {
    crate::monkey::spot(r);
    if let Some(t) = tex.tga("checkradio.tga") {
        let (w, h) = (t.width() / 4.0, t.height() / 5.0);
        let row = if focus::held(r) {
            2.0 * h
        } else if r.contains(mouse) {
            h
        } else {
            0.0
        };
        let (x, y) = ((r.x + 4.0).round(), (r.y + (r.h - h) * 0.5).round());
        // the box, the shine around it when the keys go to it, the tick
        let parts = [Some((0.0, row)), focus::add(r, Kind::Button).then_some((0.0, 4.0 * h)), on.then_some((w, row))];
        for (from, row) in parts.into_iter().flatten() {
            draw_texture_ex(&t, x, y, WHITE, DrawTextureParams { source: Some(Rect::new(from, row, w, h)), ..Default::default() });
        }
    }
    let (x, y) = (r.x + 30.0, (r.y + r.h * 0.5 + 4.0).round());
    soft(label, x, y, Face::Normal, WHITE, SHADE);
}

/// The vertical scroll bar, 16 px wide (8 in a drop-down list, with pictures of its own), of `all`
/// rows with `seen` in sight from `at`; grey when they all fit. Returns the new first row after what
/// the mouse does with the bar and the wheel over the rows in `area`: three a notch.
pub fn scroll(tex: &mut UiTex, r: Rect, area: Rect, all: usize, seen: usize, at: usize, mouse: Vec2) -> usize {
    let end = if r.w < 16.0 { 8.0 } else { 17.0 };
    rolled(tex, Bar { r, end, all, seen, line: 1, page: seen.max(1) }, 3.min(seen.saturating_sub(2)).max(1), area, at, mouse)
}

/// A panel in `r` that rolls by pixels what is `all` high in it, `at` of it gone: the
/// arrows go 5 % of its height, the track 90, a notch of the wheel 15. The bar stands there
/// `always` or when there is more than fits. Returns what is gone now and the room beside the bar.
pub fn rolling(tex: &mut UiTex, r: Rect, all: f32, always: bool, at: usize, mouse: Vec2) -> (usize, Rect) {
    let (all, seen) = (all.ceil() as usize, r.h as usize);
    if all <= seen && !always {
        return (0, r);
    }
    let part = |p: usize| (seen * p / 100).max(1);
    let view = Rect::new(r.x, r.y, r.w - 16.0, r.h);
    let bar = Bar { r: Rect::new(view.x + view.w, r.y, 16.0, r.h), end: 17.0, all, seen, line: part(5), page: part(90) };
    (rolled(tex, bar, part(15), r, at, mouse), view)
}

/// Draws `bar`, `at` the first row, and moves it: `notch` rows by one of the wheel, with the mouse on
/// `area` or, as in the original, with the keys going there.
fn rolled(tex: &mut UiTex, bar: Bar, notch: usize, area: Rect, at: usize, mouse: Vec2) -> usize {
    let r = bar.r;
    let most = bar.all.saturating_sub(bar.seen);
    let mut at = at.min(most);
    let live = most > 0;
    let thin = r.w < 16.0;
    let (up, down, grip_at) = (bar.arrow(true), bar.arrow(false), bar.grip(at));
    let held = bar.held();
    let caught = |b: Rect| match held {
        Some(Part::Grip(..)) => b == grip_at,
        Some(Part::Arrow(first, _)) => b == bar.arrow(first) && b.contains(mouse),
        _ => false,
    };
    let cell = |c: f32, row: f32, w: f32, h: f32| Rect::new(c * w, row * h, w, h);
    let state = |b: Rect| {
        if !live {
            3.0
        } else if caught(b) {
            2.0
        } else if b.contains(mouse) && held.is_none() {
            1.0
        } else {
            0.0
        }
    };
    if thin {
        draw_rectangle(r.x, r.y, r.w, r.h, DARK);
        if let Some(t) = tex.tga("mscroll_track.tga") {
            draw_texture_ex(&t, r.x, r.y, DARK, DrawTextureParams { dest_size: Some(vec2(r.w, r.h)), ..Default::default() });
        }
        if let Some(t) = tex.tga("mscroll_arrow_v.tga") {
            let (w, h) = (t.width() / 4.0, t.height() / 2.0);
            for (b, row) in [(up, 0.0), (down, 1.0)] {
                draw_texture_ex(
                    &t,
                    b.x,
                    b.y - 1.0,
                    WHITE,
                    DrawTextureParams { source: Some(cell(state(b), row, w, h)), ..Default::default() },
                );
            }
        }
        if let Some(t) = tex.tga("mscroll_grip_v.tga") {
            nine(&t, cell(state(grip_at), 0.0, t.width() / 4.0, t.height()), grip_at, [3.0, 2.0, 3.0, 4.0], Fill::Stretch, WHITE);
        }
    } else {
        if let Some(t) = tex.tga("scrolltrack.tga") {
            let (w, h) = (t.width() / 2.0, t.height() / 3.0);
            nine(&t, cell(0.0, if live { 0.0 } else { 2.0 }, w, h), r, [0.0; 4], Fill::Stretch, WHITE);
        }
        if let Some(t) = tex.tga("scrollbtn_v.tga") {
            let (w, h) = (t.width() / 4.0, t.height() / 4.0);
            for (b, c, m) in [(up, 0.0, [2.0, 2.0, 2.0, 3.0]), (down, 1.0, [2.0, 3.0, 2.0, 2.0])] {
                nine(&t, cell(c, state(b), w, h), b, m, Fill::Stretch, WHITE);
                draw_texture_ex(
                    &t,
                    b.x,
                    b.y,
                    WHITE,
                    DrawTextureParams { source: Some(cell(c + 2.0, state(b), w, h)), ..Default::default() },
                );
            }
            if live {
                nine(&t, cell(0.0, state(grip_at), w, h), grip_at, [2.0; 4], Fill::Stretch, WHITE);
            }
        }
    }
    [up, down, r].into_iter().for_each(crate::monkey::spot);
    if live {
        let over = area.contains(mouse);
        if over {
            focus::list_under_mouse();
        }
        if if over { !crate::caught() } else { focus::on(area) && focus::has_wheel() } {
            at = (at as i32 - pace::wheel_steps(notch)).clamp(0, most as i32) as usize;
        }
        at = bar.mouse(at, mouse);
    }
    at
}

/// How a drop-down list stands: shut, with the mouse on it, let down, or grey.
#[derive(Clone, Copy, PartialEq)]
pub enum Combo {
    Shut,
    Over,
    Open,
    Off,
    /// Shut (or with the mouse on it), and the keys go to it.
    Focus {
        over: bool,
    },
}

/// Height of a drop-down list as one sees it; its pictures stand 3 px out all around (the control
/// is 31 px high, `GFC_Control_ComboBox_Size_Default`).
pub const COMBO: f32 = 25.0;

/// What the theme's lists, menus and windows are filled with.
pub const DARK: Color = Color::new(54.0 / 255.0, 54.0 / 255.0, 54.0 / 255.0, 216.0 / 255.0);
/// Text of what is chosen in a list.
pub const CHOSEN: Color = Color::new(254.0 / 255.0, 1.0, 178.0 / 255.0, 1.0);

/// A drop-down list with `label` chosen in it.
pub fn combo(tex: &mut UiTex, r: Rect, label: &str, how: Combo) {
    crate::monkey::spot(r);
    focus::add(r, if matches!(how, Combo::Off) { Kind::Off } else { focus::COMBO });
    let row = match how {
        Combo::Shut | Combo::Focus { over: false } => 0.0,
        Combo::Over | Combo::Focus { over: true } => 1.0,
        Combo::Open => 2.0,
        Combo::Off => 3.0,
    };
    let to = Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0);
    if let Some(t) = tex.tga("combobox.tga") {
        let h = t.height() / 4.0;
        nine(
            &t,
            Rect::new(0.0, row * h, t.width(), h),
            Rect::new(to.x, to.y, to.w - 36.0, to.h),
            [7.0, 7.0, 1.0, 7.0],
            Fill::Stretch,
            WHITE,
        );
    }
    if let Some(t) = tex.tga("combobox_btn.tga") {
        let (w, h) = (t.width() / 2.0, t.height() / 4.0);
        let x = to.x + to.w - w;
        nine(&t, Rect::new(0.0, row * h, w, h), Rect::new(x, to.y, w, to.h), [10.0, 7.0, 7.0, 7.0], Fill::Stretch, WHITE);
        draw_texture_ex(&t, x, to.y, WHITE, DrawTextureParams { source: Some(Rect::new(w, row * h, w, h)), ..Default::default() });
    }
    // the one the keys go to, as when it is let down: a blue shine around
    if matches!(how, Combo::Open | Combo::Focus { .. }) {
        KIT.with(|k| {
            if let Some(t) = &k.borrow().button {
                let h = t.height() / 7.0;
                skin(t, Rect::new(0.0, 6.0 * h, t.width(), h), to, [7.0; 4], true);
            }
        });
    }
    let ink = if how == Combo::Off { Color::from_rgba(90, 90, 90, 255) } else { Color::from_rgba(26, 26, 26, 255) };
    dropped(label, r.x + 7.0, r.y + 16.0, 14.0, Face::Bold, ink, WHITE);
}

/// Room over and under a [`combo`] at `r` on a screen `high` px high.
fn combo_room(r: Rect, high: f32) -> (f32, f32) {
    (r.y - 3.0, high - r.y - r.h - 3.0)
}

/// Rows in sight of the list of `all` that a [`combo`] at `r` lets down.
pub fn combo_seen(r: Rect, all: usize) -> usize {
    rows_seen(r, all, screen_height())
}

/// What fits in a quarter of the screen's height and in the larger room, over or under the box;
/// six at least.
pub fn rows_seen(r: Rect, all: usize, high: f32) -> usize {
    let (above, below) = combo_room(r, high);
    (((high * 0.25).floor().min(above.max(below)) / 20.0).max(6.0) as usize).min(all)
}

/// Where a [`combo`] at `r` lets its list down, with `n` rows in sight; up when there is more room.
pub fn combo_down(r: Rect, n: usize) -> Rect {
    let h = n as f32 * 20.0;
    let (above, below) = combo_room(r, screen_height());
    let y = if below < h && below < above { r.y - 3.0 - h - 16.0 } else { r.y + r.h + 3.0 };
    Rect::new(r.x - 3.0, y, r.w + 6.0, h + 16.0)
}

/// Row `k` of that list.
pub fn combo_row(r: Rect, n: usize, k: usize) -> Rect {
    Rect::new(r.x + 4.0, combo_down(r, n).y + 8.0 + k as f32 * 20.0, r.w - 8.0, 20.0)
}

/// The row of a list of `n` that the mouse is on.
pub fn combo_hit(r: Rect, n: usize, mouse: Vec2) -> Option<usize> {
    (0..n).find(|&k| combo_row(r, n, k).contains(mouse))
}

/// The list a [`combo`] at `r` lets down (`…ComboBox_Standard_PopupBoxTable_Style`): dark, the
/// `lit` row marked.
pub fn combo_list(tex: &mut UiTex, r: Rect, labels: &[&str], lit: Option<usize>) {
    menu_ground(tex, combo_down(r, labels.len()));
    crate::hold::control(combo_down(r, labels.len()));
    focus::busy();
    for (k, label) in labels.iter().enumerate() {
        let row = combo_row(r, labels.len(), k);
        crate::monkey::spot(row);
        if lit == Some(k) {
            bar(tex, row, 2);
        }
        dropped(label, row.x + 12.0, row.y + 14.0, 14.0, Face::Bold, if lit == Some(k) { CHOSEN } else { WHITE }, SHADE);
    }
}

/// The dark ground and the border of a menu that fills `to`.
pub fn menu_ground(tex: &mut UiTex, to: Rect) {
    draw_rectangle(to.x + 3.0, to.y + 5.0, to.w - 6.0, to.h - 12.0, DARK);
    if let Some(t) = tex.tga("win_bg.tga") {
        let h = t.height() / 2.0;
        for (from, y, tall) in [(0.0, to.y + 5.0, 3.0), (h - 1.0, to.y + to.h - 8.0, 1.0)] {
            draw_texture_ex(
                &t,
                to.x + 3.0,
                y,
                DARK,
                DrawTextureParams {
                    source: Some(Rect::new(0.0, from, t.width(), tall)),
                    dest_size: Some(vec2(to.w - 6.0, tall)),
                    ..Default::default()
                },
            );
        }
    }
    let whole = |t: &Texture2D| Rect::new(0.0, 0.0, t.width(), t.height());
    if let Some(t) = tex.tga("menu_bg.tga") {
        nine(&t, whole(&t), Rect::new(to.x + 3.0, to.y + 8.0, to.w - 6.0, to.h - 16.0), [0.0, 17.0, 0.0, 18.0], Fill::Stretch, DARK);
    }
    if let Some(t) = tex.tga("menu.tga") {
        nine(&t, whole(&t), to, [7.0, 8.0, 7.0, 8.0], Fill::None, WHITE);
    }
}

/// The light behind a chosen row (`selection.tga`): 0 chosen in the list the keys go to, 1 pale,
/// 2 in a menu, 3 chosen in another list.
pub fn bar(tex: &mut UiTex, r: Rect, cell: u8) {
    if let Some(t) = tex.tga("selection.tga") {
        let h = t.height() / 4.0;
        nine(&t, Rect::new(0.0, f32::from(cell) * h, t.width(), h), r, [3.0; 4], Fill::Stretch, WHITE);
    }
}

thread_local! {
    static ICONS: std::cell::RefCell<GoodIcons> = std::cell::RefCell::default();
}

/// Draw the icon of `good` (`szGTMLIcon`) in a `size` square at (x, y); false when there is none.
pub fn good_icon(good: &smr_game::world::Good, x: f32, y: f32, size: f32) -> bool {
    ICONS.with(|c| {
        let mut c = c.borrow_mut();
        let GoodIcons { found, read } = &mut *c;
        let t = read
            .entry(good.pictures.text.clone())
            .or_insert_with(|| {
                let (folder, assets) = found.as_ref()?;
                let img = assets.good_icon(folder, &good.pictures.text)?;
                let t = Texture2D::from_rgba8(img.width as u16, img.height as u16, &img.pixels);
                t.set_filter(FilterMode::Linear);
                Some(t)
            })
            .clone();
        match t {
            Some(t) => {
                draw_texture_ex(&t, x, y, WHITE, DrawTextureParams { dest_size: Some(vec2(size, size)), ..Default::default() });
                true
            }
            None => false,
        }
    })
}

#[test]
#[ignore = "needs the Mac game"]
fn holiday_goods_have_icons_and_car_sheets() {
    let install = smr_game::world::install_dir();
    if !smr_game::locate::mac_version(&install) {
        return;
    }
    let world = smr_game::world::World::load_scenario(&install, "Santa").unwrap();
    let assets = Assets::open(&install).unwrap();
    let folder = Folder::new(&install, "Resource/Railroad/GoodIcons");
    assert_eq!(world.goods.len(), 14);
    for good in &world.goods {
        let p = &good.pictures;
        // the Mac version has the holiday icons among the other pictures only
        assert!(assets.good_icon(&folder, &p.text).is_some(), "{}", p.text);
        for name in [&p.large, &p.small, &p.tiny] {
            assert!(picture(name, &assets.read(name).unwrap()).is_some(), "{name}");
        }
        for (sheet, [x, y, w, h]) in &p.cars {
            let img = picture(sheet, &assets.read(sheet).unwrap()).unwrap();
            assert!(*w > 0.0 && *h > 0.0 && x + w <= img.width as f32 && y + h <= img.height as f32, "{sheet} {x} {y} {w} {h}");
        }
    }
}

/// Lines of `s` as long as `fits` allows; `<BR/>` breaks one, and two spaces after a sentence stay two.
/// Like the original, a word goes to the next line also when only the space after it
/// has no room.
pub fn broken(s: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let s = &*tr(s);
    let mut out = Vec::new();
    for para in s.replace("<BR/>", "\n").replace('\t', " ").lines() {
        let (mut line, mut gap) = (String::new(), 0);
        let mut words = para.trim().split(' ').peekable();
        while let Some(word) = words.next() {
            gap += 1;
            if word.is_empty() {
                continue;
            }
            let next = if line.is_empty() { word.to_string() } else { format!("{line}{}{word}", " ".repeat(gap)) };
            if line.is_empty() || fits(&if words.peek().is_some() { format!("{next} ") } else { next.clone() }) {
                line = next;
            } else {
                out.push(std::mem::replace(&mut line, word.to_string()));
            }
            gap = 0;
        }
        out.push(line);
    }
    out.iter().for_each(|l| lang::done(l));
    out
}

/// The box a tab panel's sections stand in, open to the tabs on its top edge.
pub fn tab_page(tex: &mut UiTex, r: Rect) {
    if let Some(t) = tex.tga("tab_panel.tga") {
        let (w, h) = (t.width() / 2.0, t.height() / 4.0);
        nine(&t, Rect::new(0.0, 0.0, w, h), r, [8.0; 4], Fill::None, WHITE);
    }
}

/// A tab over a [`tab_page`]: light metal when its section is open, else grey.
pub fn tab(tex: &mut UiTex, r: Rect, label: &str, on: bool, mouse: Vec2) {
    crate::monkey::spot(r);
    let lit = focus::add(r, Kind::Tab(on)) || r.contains(mouse);
    if let Some(t) = tex.tga(if on { "bg.tga" } else { "bg_off.tga" }) {
        tile(&t, Rect::new(0.0, 0.0, t.width(), t.height()), Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 2.0), WHITE);
    }
    if let Some(t) = tex.tga("tabTB.tga") {
        let (w, h) = (t.width() / 6.0, t.height() / 7.0);
        let row = if on { 0.0 } else { 3.0 };
        for (k, fill) in [(row, Fill::None), (row + 1.0, Fill::Stretch)] {
            nine(&t, Rect::new(0.0, k * h, w, h), r, [6.0, 4.0, 6.0, 1.0], fill, WHITE);
        }
    }
    if lit {
        draw_rectangle(r.x + 3.0, r.y + 3.0, r.w - 6.0, r.h - 4.0, Color::new(1.0, 1.0, 1.0, 0.12));
    }
    let x = middle(label, 14.0, Face::Bold, r.x, r.w);
    let y = (r.y + r.h * 0.5 + 5.0).round();
    say(label, x + 1.0, y + 1.0, 14.0, Face::Bold, Color::new(1.0, 1.0, 1.0, if on || lit { 1.0 } else { 0.5 }));
    say(label, x, y, 14.0, Face::Bold, Color::from_rgba(26, 26, 26, 255));
}

/// A slider in `r` at `v` (0 to 1) of the way its grip runs along `track`.
pub fn slider(tex: &mut UiTex, r: Rect, track: Rect, v: f32, mouse: Vec2) {
    crate::monkey::spot(r);
    focus::add(r, Kind::Slider(track, v));
    let y = (r.y + r.h * 0.5).round();
    if let Some(t) = tex.tga("slider_h.tga") {
        let h = t.height() / 2.0;
        nine(&t, Rect::new(0.0, 0.0, t.width(), h), Rect::new(r.x, y - 4.0, r.w, h), [9.0, 2.0, 9.0, 3.0], Fill::Stretch, WHITE);
    }
    if let Some(t) = tex.tga("slider_grip_h.tga") {
        let (w, h) = (t.width() / 3.0, t.height() / 5.0);
        let row = if hold::slides(r) {
            2.0
        } else if hold::slider_grip(track, v).contains(mouse) {
            1.0
        } else {
            0.0
        };
        let x = (track.x + track.w * v - w * 0.5).round();
        draw_texture_ex(&t, x, y - 13.0, WHITE, DrawTextureParams { source: Some(Rect::new(0.0, row * h, w, h)), ..Default::default() });
    }
}
