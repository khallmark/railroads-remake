//! The report screen: one page over the whole window, a strip of seven tabs, the
//! money and Close above it. Sizes are the original's, in pixels, whatever the window's size.

use crate::controls;
use crate::hold;
use crate::options::Options;
use crate::tips::{self, Tip};
use crate::ui::{self, Face, Fill, UiTex, nine, said, say, tile};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::players::{grouped, kilometers, money, money_exact};
use smr_game::stocks::SHARES;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Finance,
    Competition,
    Victory,
    Trains,
    Goods,
    Industries,
    Patents,
}

const TABS: [(Tab, &str); 7] = [
    (Tab::Finance, "Finance"),
    (Tab::Competition, "Competition"),
    (Tab::Victory, "Victory"),
    (Tab::Trains, "Trains"),
    (Tab::Goods, "Goods"),
    (Tab::Industries, "Industries"),
    (Tab::Patents, "Patents"),
];

/// What a click on the screen asks the game to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Buy(usize),
    Sell(usize),
    Route(usize),
    Scrap(usize),
    Customize(usize),
    Upgrade(usize),
    /// Leave the screen and follow this train.
    View(usize),
    /// Leave the screen and look at this producer.
    Industry(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Tab(Tab),
    Close,
    Player(usize),
    /// The next cards of the Competition page, or the ones before.
    Cards(bool),
    Sort(usize),
    Train(usize),
    Good(Option<usize>),
    Industry(usize),
    Patent(usize),
    Ask(Ask),
}

#[derive(Default)]
pub struct Reports {
    pub open: Option<Tab>,
    player: usize,
    /// The figure the list of trains goes by, and whether the smallest comes first.
    sort: (usize, bool),
    /// The trains (their `id`s) as they were last sorted.
    order: Vec<usize>,
    pub train: Option<usize>,
    /// The good whose page is shown; none = "Overview".
    pub good: Option<usize>,
    pub industry: Option<usize>,
    pub patent: Option<usize>,
    /// Pixels rolled away of the open page's list, and where the rest is seen.
    scroll: usize,
    room: Rect,
    /// The same of a table under it.
    low: usize,
    /// The first good in the key of the Goods chart.
    key: usize,
    /// The screen as the pages see it, 1024×768 at least, and what it is drawn at.
    size: Vec2,
    scale: f32,
    /// Last frame's clickable places.
    hits: Vec<(Rect, Hit)>,
}

pub const INK: Color = Color::new(26.0 / 255.0, 26.0 / 255.0, 26.0 / 255.0, 1.0);
pub const S: f32 = 14.0;

/// Where a text stands on its x.
#[derive(Clone, Copy, PartialEq)]
pub enum At {
    Left,
    Mid,
    Right,
}

/// Where `s` with its middle line at `y` begins.
fn place(s: &str, x: f32, y: f32, size: f32, face: Face, at: At) -> (f32, f32) {
    let w = said(s, size, face);
    let x = match at {
        At::Left => x,
        At::Mid if face.of_charts() => (x - w * 0.5).floor(),
        At::Mid => ui::middle(s, size, face, x, 0.0),
        At::Right => x - w,
    };
    (x.round(), (y + size * 0.3).round())
}

/// `s` with its middle line at `y`; the theme's dark letters stand on metal with a light shadow.
pub fn put(s: &str, x: f32, y: f32, size: f32, face: Face, color: Color, at: At) {
    let (x, y) = place(s, x, y, size, face, at);
    if color == INK && !face.of_charts() { ui::dropped(s, x, y, size, face, color, WHITE) } else { say(s, x, y, size, face, color) }
}

/// The same in the font with the wide shadow, light under dark letters.
pub fn put_soft(s: &str, x: f32, y: f32, face: Face, color: Color, at: At) {
    let (x, y) = place(s, x, y, S, face, at);
    ui::soft(s, x, y, face, color, if color == INK { WHITE } else { ui::SHADE });
}

/// The labels of the pages (`SF_CtrlTheme_Railroad_Control_ReportScreen_Label_Style`), all with a
/// light shadow: size, cut, whether it is the font with the wide one, which takes a pixel at both ends
/// of a text and makes its line 18 px high instead of 16. A line of the large one takes 25.
#[derive(Clone, Copy)]
struct Style(f32, Face, bool);
const SMALL: Style = Style(14.0, Face::Normal, false);
const ITALIC: Style = Style(14.0, Face::Italic, false);
const LIST: Style = Style(14.0, Face::Normal, true);
const MEDIUM: Style = Style(14.0, Face::Bold, true);
const LARGE: Style = Style(22.0, Face::Bold, false);
const TITLE: Style = Style(32.0, Face::Normal, false);

impl Style {
    fn wide(self, s: &str) -> f32 {
        said(s, self.0, self.1) + if self.2 { 2.0 } else { 0.0 }
    }
}

/// The colour a railroad's name has on the light pages: the original's four as they are, a light one
/// of the other rivals (ours) dark enough to be read.
fn written(p: usize) -> Color {
    let c = ui::owner_color(p);
    let light = 0.3 * c.r + 0.59 * c.g + 0.11 * c.b;
    let k = if p < 4 { 1.0 } else { (0.5 / light).min(1.0) };
    Color::new(c.r * k, c.g * k, c.b * k, 1.0)
}

/// `s` in the line that begins at `top`.
fn line(s: &str, x: f32, top: f32, style: Style, color: Color, at: At) {
    let Style(size, face, wide) = style;
    let edge = f32::from(wide);
    let x = match at {
        At::Left => x + edge,
        At::Mid => x.floor() - (said(s, size, face) * 0.5).floor(),
        At::Right => x - edge - said(s, size, face),
    };
    let y = top + (size * 0.892).floor() + edge;
    if wide { ui::soft(s, x, y, face, color, WHITE) } else { ui::dropped(s, x, y, size, face, color, WHITE) }
}

pub fn skin(tex: &mut UiTex, name: &str, to: Rect, margins: [f32; 4], fill: Fill, tint: Color) {
    if let Some(t) = tex.tga(name) {
        nine(&t, Rect::new(0.0, 0.0, t.width(), t.height()), to, margins, fill, tint);
    }
}

fn brushed(tex: &mut UiTex, r: Rect, [l, t, rr, b]: [f32; 4]) {
    if let Some(m) = tex.veil("brushedmetal.tga", false) {
        tile(&m, Rect::new(0.0, 0.0, m.width(), m.height()), Rect::new(r.x + l, r.y + t, r.w - l - rr, r.h - t - b), WHITE);
    }
}

fn shine(tex: &mut UiTex, r: Rect) {
    if let Some(t) = tex.veil("shine_v.tga", true) {
        draw_texture_ex(&t, r.x, r.y, WHITE, DrawTextureParams { dest_size: Some(vec2(r.w, r.h)), ..Default::default() });
    }
}

/// Panel_Bevel: the light riveted plate.
pub fn bevel(tex: &mut UiTex, r: Rect) {
    skin(tex, "panel_bevel.tga", r, [12.0, 11.0, 12.0, 11.0], Fill::Stretch, WHITE);
    brushed(tex, r, [3.0, 2.0, 3.0, 4.0]);
}

/// Panel_Dark: the grey column the lists stand in.
pub fn dark(tex: &mut UiTex, r: Rect) {
    skin(tex, "panel_dark.tga", r, [3.0; 4], Fill::Stretch, WHITE);
    brushed(tex, r, [2.0; 4]);
}

/// Panel_Button: a row of a list; 0 plain, 1 chosen, 2 lit.
fn entry(tex: &mut UiTex, r: Rect, state: usize) {
    if let Some(t) = tex.tga("panel_button.tga") {
        let h = t.height() / 3.0;
        nine(&t, Rect::new(0.0, state as f32 * h, t.width(), h), r, [if state == 0 { 3.0 } else { 2.0 }; 4], Fill::Stretch, WHITE);
    }
}

/// Panel_Huge: a frame with curved top right and bottom left corners; without the lower one it
/// is Panel_Huge_OneCurve, a report page's.
pub fn frame(tex: &mut UiTex, r: Rect, both: bool) {
    let mut part = |name: &str, x: f32, y: f32, w: f32, h: f32| {
        if let Some(t) = tex.tga(name) {
            draw_texture_ex(&t, x, y, WHITE, DrawTextureParams { dest_size: Some(vec2(w, h)), ..Default::default() });
        }
    };
    let (right, bottom) = (r.x + r.w, r.y + r.h);
    let (name, w, h) = if both { ("panel_huge_bl.tga", 423.0, 195.0) } else { ("panel_huge_nocurve_bl.tga", 70.0, 70.0) };
    part("panel_huge_t.tga", r.x + 70.0, r.y, r.w - 493.0, 78.0);
    part("panel_huge_l.tga", r.x, r.y + 78.0, 70.0, r.h - 78.0 - h);
    part("panel_huge_r.tga", right - 70.0, r.y + 203.0, 70.0, r.h - 273.0);
    part("panel_huge_b.tga", r.x + w, bottom - 70.0, r.w - 70.0 - w, 70.0);
    part("panel_huge_tl.tga", r.x, r.y, 70.0, 78.0);
    part("panel_huge_tr.tga", right - 423.0, r.y, 423.0, 203.0);
    part(name, r.x, bottom - h, w, h);
    part("panel_huge_br.tga", right - 70.0, bottom - 70.0, 70.0, 70.0);
}

/// Report_Competition_Dark_Background / Darker_Background.
fn plate(tex: &mut UiTex, r: Rect, darker: bool) {
    let (name, m) = if darker { ("report/competition/CS_darker_plate.tga", 12.0) } else { ("report/competition/CS_dark_plate.tga", 11.0) };
    skin(tex, name, r, [m; 4], Fill::Tile, WHITE);
}

/// Panel_Clean: a light plate without rivets.
pub fn clean(tex: &mut UiTex, r: Rect) {
    skin(tex, "panel_clean.tga", r, [9.0, 10.0, 9.0, 8.0], Fill::Stretch, WHITE);
    brushed(tex, r, [1.0; 4]);
}

/// A thin line from (x, y) on; it lies in the fourth row of its picture.
fn thin(tex: &mut UiTex, x: f32, y: f32, w: f32) {
    skin(tex, "report_separator_thin.tga", Rect::new(x, y - 3.0, w, 8.0), [0.0, 1.0, 0.0, 6.0], Fill::Stretch, WHITE);
}

/// A picture at its own size, cut to `r`.
fn picture(t: &Texture2D, r: Rect, tint: Color) {
    let (w, h) = (t.width().min(r.w), t.height().min(r.h));
    draw_texture_ex(
        t,
        r.x,
        r.y,
        tint,
        DrawTextureParams { source: Some(Rect::new(0.0, 0.0, w, h)), dest_size: Some(vec2(w, h)), ..Default::default() },
    );
}

fn icon(tex: &mut UiTex, name: &str, x: f32, y: f32) {
    if let Some(t) = tex.get(name) {
        draw_texture(&t, x, y, WHITE);
    }
}

/// The character on a field of its railroad's colour.
fn portrait(game: &Game, tex: &mut UiTex, p: usize, mood: usize, r: Rect) {
    draw_rectangle(r.x, r.y, r.w, r.h, ui::owner_color(p));
    let mut whole = |name: &str, src: Rect, x: f32| {
        if let Some(t) = tex.get(name) {
            let part = Rect::new(src.x, src.y, if src.w > 0.0 { src.w } else { t.width() }, if src.h > 0.0 { src.h } else { t.height() });
            draw_texture_ex(
                &t,
                r.x,
                r.y,
                WHITE,
                DrawTextureParams { source: Some(part), dest_size: Some(vec2(x, r.h)), ..Default::default() },
            );
        }
    };
    whole("CS_BaronBG.tga", Rect::default(), r.w);
    // four faces of 256×128: calm, glad, angry, sad
    let sheet = game.world.portraits.iter().find(|x| x.0 == game.players[p].name).or(game.world.portraits.first());
    if let Some((_, file, _)) = sheet {
        whole(file, Rect::new(mood as f32 * 256.0, 0.0, 256.0, 128.0), r.w);
    }
}

/// Lines of `s` no wider than `w`.
pub fn wrap(s: &str, w: f32, size: f32, face: Face) -> Vec<String> {
    ui::broken(s, |l| ui::typed_width(l, size, face) <= w)
}

/// Round steps for an axis from `lo` to `hi`, about `n` of them.
pub fn steps(lo: f32, hi: f32, n: f32) -> Vec<f32> {
    let raw = ((hi - lo) / n).max(1e-6);
    let base = 10f32.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * base).find(|s| *s >= raw * 0.999).unwrap_or(raw);
    let from = (lo / step).round() as i64;
    let to = (hi / step + 0.001).floor() as i64;
    (from..=to).map(|k| k as f32 * step).collect()
}

/// The outside of a round scale over `lo`…`hi` on `room` pixels and its step (1, 2 or 5), two marks
/// at least `least` apart: how ChartDirector draws the original's charts.
fn scale(lo: f32, hi: f32, room: f32, least: f32) -> [f32; 3] {
    let raw = (hi - lo).max(1e-3) / room * least;
    let base = 10f32.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * base).find(|s| *s >= raw * 0.999).unwrap_or(raw);
    [(lo / step + 0.001).floor() * step, (hi / step - 0.001).ceil() * step, step]
}

/// The same for prices: a tenth free above and below, and 0 once the prices reach nearly that far.
fn price_scale(v: &[f32], room: f32) -> [f32; 3] {
    let (mut lo, mut hi) = (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(f32::MIN, f32::max));
    if hi - lo < 1e-4 {
        (lo, hi) = (lo * 0.5, hi * 1.5);
    }
    let free = (hi - lo) * 0.1;
    lo = if hi - lo >= hi * 0.8 { 0.0 } else { lo - free };
    scale(lo, hi + free, room, 20.0)
}

const YEARS: f32 = 50.0;

fn figure(v: f32) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A letter of a chart: Arial of 8 and 10 points.
const TICK: f32 = 11.0;
const KEY: f32 = 13.0;

struct Chart {
    plot: Rect,
    x: [f32; 3],
    y: [f32; 3],
}

impl Chart {
    fn at(&self, x: f32, y: f32) -> Vec2 {
        let on = |v: f32, a: [f32; 3]| (v - a[0]) / (a[1] - a[0]).max(1e-6);
        vec2(self.plot.x + on(x, self.x) * self.plot.w, self.plot.y + self.plot.h * (1.0 - on(y, self.y)))
    }

    /// The ground with its grid, the two axes and what they count; `upright` = lines for the years too.
    fn axes(&self, ground: Color, edge: Color, grid: Color, upright: bool) {
        let p = self.plot;
        let marks = |a: [f32; 3]| (0..=((a[1] - a[0]) / a[2]).round() as i32).map(move |k| a[0] + k as f32 * a[2]);
        draw_rectangle(p.x, p.y, p.w, p.h, ground);
        let mut widest = 0.0f32;
        for v in marks(self.y) {
            let (y, s) = (self.at(0.0, v).y.round(), figure(v));
            draw_rectangle(p.x, y, p.w, 1.0, grid);
            draw_rectangle(p.x - 4.0, y, 4.0, 1.0, BLACK);
            put(&s, p.x - 6.0, y + 1.0, TICK, Face::Sans, BLACK, At::Right);
            widest = widest.max(said(&s, TICK, Face::Sans));
        }
        for v in marks(self.x) {
            let x = self.at(v, 0.0).x.round();
            if upright {
                draw_rectangle(x, p.y, 1.0, p.h, grid);
            }
            draw_rectangle(x, p.y + p.h, 1.0, 5.0, BLACK);
            put(&figure(v), x, p.y + p.h + 13.0, TICK, Face::Sans, BLACK, At::Mid);
        }
        draw_rectangle_lines(p.x, p.y, p.w, p.h, 2.0, edge);
        draw_rectangle(p.x - 1.0, p.y, 2.0, p.h, BLACK);
        draw_rectangle(p.x - 1.0, p.y + p.h - 1.0, p.w + 1.0, 2.0, BLACK);
        put("Years", p.x + p.w * 0.5 - 0.5, p.y + p.h + 29.0, TICK, Face::SansBold, BLACK, At::Mid);
        let half = (said("Price", TICK, Face::SansBold) * 0.5).round();
        ui::say_up("Price", p.x - 13.0 - widest, (p.y + p.h * 0.5).round() + 3.0 + half, TICK, Face::SansBold, BLACK);
    }

    fn line(&self, points: impl Iterator<Item = (f32, f32)>, width: f32, color: Color) {
        let mut last: Option<Vec2> = None;
        for (x, y) in points {
            let p = self.at(x, y);
            if let Some(q) = last.replace(p) {
                draw_line(q.x, q.y, p.x, p.y, width, color);
            }
        }
    }
}

/// `n` values spread evenly over `0..years`.
fn spread(v: &[f32], years: f32) -> impl Iterator<Item = (f32, f32)> + '_ {
    let step = years / v.len().saturating_sub(1).max(1) as f32;
    v.iter().enumerate().map(move |(k, &y)| (k as f32 * step, y))
}

/// A chart's frame at (x, y) round a picture of `w`×`h`, 12 px in; where the picture begins.
fn chart_frame(tex: &mut UiTex, x: f32, y: f32, w: f32, h: f32) -> Vec2 {
    skin(tex, "report/competition/CS_light_frame.tga", Rect::new(x, y, w + 24.0, h + 24.0), [59.0; 4], Fill::Tile, WHITE);
    vec2(x + 12.0, y + 12.0)
}

/// The shadow the frame throws on a chart.
fn chart_shade(tex: &mut UiTex, r: Rect) {
    skin(tex, "report_shadow_panel.tga", r, [7.0; 4], Fill::None, WHITE);
}

pub fn swatch(x: f32, y: f32, c: Color) {
    draw_rectangle(x, y - 5.0, 10.0, 10.0, c);
    draw_rectangle_lines(x, y - 5.0, 10.0, 10.0, 2.0, BLACK);
}

/// Move what stands at `tops`, from the top down, `step` apart between `from` and `to`; closer
/// together where there is no room for that.
fn apart(tops: &mut [f32], step: f32, from: f32, to: f32) {
    let step = step.min((to - from) / tops.len().saturating_sub(1).max(1) as f32);
    let mut free = from;
    for y in tops.iter_mut() {
        *y = y.max(free);
        free = *y + step;
    }
    free = to;
    for y in tops.iter_mut().rev() {
        *y = y.min(free);
        free = *y - step;
    }
}

/// The players' shares of a good (the original's pie: seen from 45°, begun at the bottom, the
/// first part pulled out, each with its name at the side) in a picture of 320×250 at `p`.
fn pie(p: Vec2, parts: &[(String, Color, u32)]) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    const R: f32 = 75.0;
    const DEEP: i32 = 15;
    put("Players", p.x + 160.0, p.y + 14.0, 19.0, Face::Sans, BLACK, At::Mid);
    let all = parts.iter().map(|q| q.2).sum::<u32>().max(1);
    let round = |a: f32| vec2(a.cos(), a.sin() * 0.7) * R;
    let mut from = FRAC_PI_2;
    let mut slices = Vec::new();
    for (k, q) in parts.iter().enumerate() {
        let turn = q.2 as f32 / all as f32 * TAU;
        let mid = from + turn * 0.5;
        let out = if k == 0 && parts.len() > 1 { round(mid) * 0.1 } else { Vec2::ZERO };
        slices.push((q, from, turn, mid, p + vec2(160.0, 125.0) + out));
        from += turn;
    }
    let edge = |s: &(&(String, Color, u32), f32, f32, f32, Vec2), k: usize, n: usize| s.4 + round(s.1 + s.2 * k as f32 / n as f32);
    for d in (0..=DEEP).rev() {
        for s in &slices {
            let c = s.0.1;
            let c = if d == 0 { c } else { Color::new(c.r * 0.6, c.g * 0.6, c.b * 0.6, 1.0) };
            let (n, down) = ((s.2 * 16.0).ceil().max(1.0) as usize, vec2(0.0, d as f32));
            for k in 0..n {
                draw_triangle(s.4 + down, edge(s, k, n) + down, edge(s, k + 1, n) + down, c);
                if d == 0 || d == DEEP {
                    let (a, b) = (edge(s, k, n) + down, edge(s, k + 1, n) + down);
                    draw_line(a.x, a.y, b.x, b.y, 1.0, BLACK);
                }
            }
            if d == 0 && slices.len() > 1 {
                for a in [edge(s, 0, n), edge(s, n, n)] {
                    draw_line(s.4.x, s.4.y, a.x, a.y, 1.0, BLACK);
                }
            }
        }
    }
    // the names, those of a side one under another
    for right in [false, true] {
        let mut side: Vec<_> = slices.iter().filter(|s| (s.3.cos() >= 0.0) == right).map(|s| (s, s.4 + round(s.3))).collect();
        side.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        let mut tops: Vec<f32> = side.iter().map(|s| s.1.y - 14.0).collect();
        apart(&mut tops, 30.0, p.y + 30.0, p.y + 220.0);
        for ((s, at), y) in side.into_iter().zip(tops) {
            let text = [format!("{} {}", s.0.0, s.0.2), format!("({:.1}%)", s.0.2 as f32 * 100.0 / all as f32)];
            let w = text.iter().map(|t| said(t, TICK, Face::Sans)).fold(0.0, f32::max) + 6.0;
            let x = if right { (at.x + 14.0).min(p.x + 318.0 - w) } else { (at.x - 14.0 - w).max(p.x + 2.0) };
            draw_line(at.x, at.y, if right { x } else { x + w }, y + 14.0, 1.0, BLACK);
            draw_rectangle(x, y, w, 28.0, Color::from_rgba(255, 255, 192, 255));
            draw_rectangle_lines(x, y, w, 28.0, 2.0, BLACK);
            for (k, t) in text.iter().enumerate() {
                put(t, x + w * 0.5, y + 8.0 + k as f32 * 12.0, TICK, Face::Sans, BLACK, At::Mid);
            }
        }
    }
}

/// The figures of train `i` by the list's three buttons: Money and Wait of the last year, Maint.
/// what it costs a year now.
fn train_figure(game: &Game, i: usize, k: usize) -> i64 {
    let stats = &game.trains[i].stats;
    match k {
        0 => stats.year_revenue() - stats.year_maint(),
        1 => game.train_upkeep(i),
        _ => stats.wait_pct() as i64,
    }
}

/// What the Patents report says of a patent that has come up.
enum Held {
    /// Whose it is and for how many months yet.
    By(usize, u32),
    /// Free after its years with this railroad.
    Once(usize),
    Free,
}

fn patent_state(game: &Game, k: usize) -> Option<Held> {
    // the winner's entry comes first, the others get theirs when its years run out
    if let Some(h) = game.events.held.iter().find(|h| h.patent == k) {
        return Some(if h.left < 1 { Held::Once(h.owner) } else { Held::By(h.owner, game.calendar.months(h.left as u32)) });
    }
    game.events.used.get(k).copied().unwrap_or(false).then_some(Held::Free)
}

/// The industries of yours that stand in a city: the report lists no others.
fn owned(game: &Game) -> Vec<usize> {
    (0..game.producers.len()).filter(|&p| game.producers[p].holder == Some(0) && game.producers[p].in_city).collect()
}

pub const SIZES: [&str; 3] = ["Small", "Medium", "Large"];

/// The owner's part of a delivery to an industry of this size, in percent.
fn owner_part(level: usize) -> u32 {
    5 + 15 * (level as u32 + 1)
}

/// A picture `w`×`h` of `t` in its riveted frame, a name plate on the frame's upper edge; the whole is 31 wider and 42 higher.
fn framed(tex: &mut UiTex, t: Option<Texture2D>, x: f32, y: f32, w: f32, h: f32, name: &str) {
    skin(tex, "report/competition/CS_light_frame.tga", Rect::new(x, y + 10.0, w + 31.0, h + 32.0), [59.0; 4], Fill::Tile, WHITE);
    if let Some(t) = t {
        picture(&t, Rect::new(x + 15.0, y + 26.0, w, h), WHITE);
    }
    clean(tex, Rect::new(x + 20.0, y, w - 9.0, 36.0));
    line(name, x + (w + 31.0) * 0.5, y + 5.0, LARGE, INK, At::Mid);
}

impl Reports {
    /// The tab's key or button: opens the screen on it, or closes the screen from it.
    pub fn toggle(&mut self, t: Tab) {
        let next = if self.open == Some(t) { None } else { Some(t) };
        self.show(next);
    }

    pub fn show(&mut self, t: Option<Tab>) {
        self.open = t;
        self.scroll = 0;
        self.sort_by((0, false));
        self.hits.clear();
    }

    fn sort_by(&mut self, sort: (usize, bool)) {
        self.sort = sort;
        self.order.clear();
    }

    /// Your trains in the list's order: sorted by a click on its buttons and whenever there are
    /// others, not while their figures change.
    fn sorted(&mut self, game: &Game) -> Vec<usize> {
        let mut mine: Vec<usize> = game.trains_in_order().into_iter().filter(|&i| game.trains[i].owner == 0).collect();
        let place = |order: &[usize], i: usize| order.iter().position(|&id| id == game.trains[i].id);
        if mine.len() != self.order.len() || mine.iter().any(|&i| place(&self.order, i).is_none()) {
            let (k, up) = self.sort;
            mine.sort_by_key(|&i| if up { train_figure(game, i, k) } else { -train_figure(game, i, k) });
            self.order = mine.iter().map(|&i| game.trains[i].id).collect();
        } else {
            mine.sort_by_key(|&i| place(&self.order, i));
        }
        mine
    }

    /// The Trains page on train `i`.
    pub fn show_train(&mut self, i: usize) {
        self.show(Some(Tab::Trains));
        self.train = Some(i);
    }

    /// The Industries page on producer `p`.
    pub fn show_industry(&mut self, p: usize) {
        self.show(Some(Tab::Industries));
        self.industry = Some(p);
    }

    /// The open page's entry `n`, counted in the game's own lists (scripted pictures).
    pub fn pick(&mut self, n: Option<usize>) {
        match self.open {
            Some(Tab::Finance) => self.player = n.unwrap_or(0),
            Some(Tab::Trains) => self.train = n,
            Some(Tab::Goods) => self.good = n,
            Some(Tab::Industries) => self.industry = n,
            Some(Tab::Patents) => self.patent = n,
            _ => {}
        }
    }

    /// A click; `Some` when it struck a button, not a row of a list or nothing.
    pub fn click(&mut self, m: Vec2) -> Option<Option<Ask>> {
        let m = m / self.scale;
        let hit = self.hits.iter().rev().find(|h| h.0.contains(m))?.1;
        let button = matches!(hit, Hit::Tab(_) | Hit::Close | Hit::Sort(_) | Hit::Cards(_));
        match hit {
            Hit::Tab(t) => self.show(Some(t)),
            Hit::Close => self.show(None),
            Hit::Player(p) => self.player = p,
            Hit::Cards(next) => self.scroll = if next { self.scroll + 1 } else { self.scroll.saturating_sub(1) },
            // the largest first, a second click turns them round
            Hit::Sort(k) => self.sort_by((k, self.sort == (k, false))),
            Hit::Train(i) => self.train = Some(i),
            Hit::Good(g) => self.good = g,
            Hit::Industry(p) => self.industry = Some(p),
            Hit::Patent(k) => self.patent = Some(k),
            Hit::Ask(a) => return Some(Some(a)),
        }
        button.then_some(None)
    }

    pub fn draw(&mut self, game: &Game, tex: &mut UiTex, opts: &Options, mouse: Vec2) {
        let Some(tab) = self.open else { return };
        self.hits.clear();
        // the pages are made for 1024×768 and more; a smaller window sees them smaller
        let k = (screen_width() / 1024.0).min(screen_height() / 768.0).min(1.0);
        (self.scale, self.size) = (k, vec2(screen_width(), screen_height()) / k);
        let Vec2 { x: w, y: h } = self.size;
        let mouse = mouse / k;
        let mine = self.sorted(game);
        self.train = self.train.filter(|i| mine.contains(i)).or(mine.first().copied());
        if k < 1.0 {
            set_camera(&Camera2D { target: vec2(w, h) * 0.5, zoom: vec2(2.0 / w, 2.0 / h), ..Default::default() });
        }
        // Panel_Frame over the window
        if let Some(t) = tex.tga("panel_tile01.tga") {
            tile(&t, Rect::new(0.0, 0.0, t.width(), t.height()), Rect::new(0.0, 0.0, w, h), WHITE);
        }
        skin(tex, "panel_frame.tga", Rect::new(0.0, 0.0, w, h), [48.0; 4], Fill::None, WHITE);
        shine(tex, Rect::new(0.0, 0.0, w, h));
        self.tabs(game, tex, tab, mouse);
        hold::page(k);
        match tab {
            Tab::Finance => self.finance(game, tex, mouse),
            Tab::Competition => self.competition(game, tex, opts, mouse),
            Tab::Victory => self.victory(game, tex, mouse),
            Tab::Trains => self.trains(game, tex, &mine, mouse),
            Tab::Goods => self.goods(game, tex, mouse),
            Tab::Industries => self.industries(game, tex, mouse),
            Tab::Patents => self.patents(game, tex, mouse),
        }
        hold::page(1.0);
        if k < 1.0 {
            set_default_camera();
        }
        for (r, _) in &self.hits {
            crate::monkey::spot(Rect::new(r.x * k, r.y * k, r.w * k, r.h * k));
        }
        if let Some(&(r, hit)) = self.hits.iter().rev().find(|h| h.0.contains(mouse)) {
            tips::over(Rect::new(r.x * k, r.y * k, r.w * k, r.h * k), mouse * k, Self::tip(hit));
        }
    }

    fn tip(hit: Hit) -> Tip {
        match hit {
            Hit::Tab(t) => tips::report(t as usize),
            Hit::Sort(k) => tips::SORT[k].clone(),
            Hit::Ask(Ask::Route(_)) => tips::REPORT_ROUTE,
            Hit::Ask(Ask::Scrap(_)) => tips::REPORT_SCRAP,
            Hit::Ask(Ask::Customize(_)) => tips::REPORT_CUSTOMIZE,
            Hit::Ask(Ask::Upgrade(_)) => tips::REPORT_UPGRADE,
            Hit::Ask(Ask::View(_)) => tips::REPORT_VIEW,
            Hit::Ask(Ask::Industry(_)) => tips::REPORT_INDUSTRY,
            _ => tips::NOTHING,
        }
    }

    /// A push button that asks for `hit`.
    fn push(&mut self, r: Rect, name: &str, hit: Hit, mouse: Vec2) {
        let r = controls::tall(r);
        ui::button(r, name, mouse);
        self.hits.push((r, hit));
    }

    /// The tab strip.
    fn tabs(&mut self, game: &Game, tex: &mut UiTex, open: Tab, mouse: Vec2) {
        let mut x = 13.0;
        let strip = tex.tga("button_tab.tga");
        for (t, name) in TABS {
            let r = Rect::new(x, 14.0, (LIST.wide(name) + 33.0).max(100.0), 30.0);
            let over = r.contains(mouse);
            // Default, Rollover, Press, Disable, then the same of the chosen one
            let row = if t == open {
                if over { 6.0 } else { 4.0 }
            } else if over {
                1.0
            } else {
                0.0
            };
            if let Some(s) = &strip {
                let h = s.height() / 8.0;
                nine(s, Rect::new(0.0, row * h, s.width(), h), r, [6.0, 6.0, 31.0, 5.0], Fill::Stretch, WHITE);
            }
            let (ink, shade) = if t == open { (INK, WHITE) } else { (WHITE, ui::SHADE) };
            let left = ui::middle(name, S, Face::Normal, r.x + 4.0, r.w - 33.0);
            ui::soft(name, left, 34.0, Face::Normal, ink, shade);
            self.hits.push((r, Hit::Tab(t)));
            x += r.w;
        }
        let close = ui::push_before(self.size.x - 16.0, 15.0, "Close");
        self.push(close, "Close", Hit::Close, mouse);
        //
        let text = if game.level().train_table { String::new() } else { money(game.players[0].cash) };
        ui::bright(&text, ui::middle(&text, S, Face::Bold, x, close.x - 3.0 - x), 32.0);
    }

    /// A page: the dark fields its columns stand in, as wide as `columns` and the
    /// last one to the end, the strip of picture over them, the curved frame and the
    /// title's plate.
    fn page(&self, tex: &mut UiTex, strip: Strip, title: &str, columns: &[f32]) {
        let Vec2 { x: w, y: h } = self.size;
        let mut x = 16.0;
        for c in columns.iter().copied().chain([w]) {
            let c = c.min(w - 16.0 - x);
            dark(tex, Rect::new(x, 140.0, c, h - 160.0));
            x += c;
        }
        // the coloured field at the foot for a train's buttons
        if self.open == Some(Tab::Trains) {
            skin(
                tex,
                "panel_color.tga",
                Rect::new(298.0, h - 110.0, w - 314.0, 90.0),
                [0.0; 4],
                Fill::Stretch,
                Color::from_rgba(239, 129, 0, 255),
            );
        }
        let head = Rect::new(16.0, 71.0, w - 32.0, 69.0);
        match strip {
            Strip::Tiled(name) => {
                if let Some(t) = tex.get(name) {
                    tile(&t, Rect::new(0.0, 0.0, t.width(), head.h), head, WHITE);
                }
            }
            // once, its last columns drawn out to the end
            Strip::Once(name) => {
                if let Some(t) = tex.get(name) {
                    let wide = t.width().min(head.w);
                    picture(&t, head, WHITE);
                    draw_texture_ex(
                        &t,
                        head.x + wide,
                        head.y,
                        WHITE,
                        DrawTextureParams {
                            source: Some(Rect::new(t.width() - 17.0, 0.0, 16.0, head.h)),
                            dest_size: Some(vec2(head.w - wide, head.h)),
                            ..Default::default()
                        },
                    );
                }
            }
        }
        frame(tex, Rect::new(8.0, 44.0, w - 16.0, h - 56.0), false);
        let plate = [300.0, 622.0, 102.0].map(|c| (c * w / 1024.0).trunc()).iter().sum::<f32>() - 402.0;
        skin(tex, "panel_title.tga", Rect::new(308.0, 77.0, plate, 59.0), [5.0, 0.0, 168.0, 0.0], Fill::Stretch, WHITE);
        line(title, 316.0, 88.0, TITLE, INK, At::Left);
    }

    /// Rolls a list of `rows`, each `high`, in `r` and keeps what is drawn next inside
    /// it: the rows in sight, and where each stands beside the scroll bar.
    fn rolled(&mut self, tex: &mut UiTex, r: Rect, high: f32, rows: usize, mouse: Vec2) -> Vec<(usize, Rect)> {
        let (at, room) = ui::rolling(tex, r, rows as f32 * high, false, self.scroll, mouse);
        (self.scroll, self.room) = (at, room);
        self.clip(Some(room));
        let place = |k: usize| (k, Rect::new(room.x, room.y + k as f32 * high - at as f32, room.w, high));
        (0..rows).map(place).filter(|(_, b)| b.y < room.y + room.h && b.y + b.h > room.y).collect()
    }

    /// The row in `b` takes a click where it is in sight. Is the mouse on it?
    fn row(&mut self, b: Rect, hit: Hit, mouse: Vec2) -> bool {
        let Some(b) = b.intersect(self.room) else { return false };
        self.hits.push((b, hit));
        b.contains(mouse)
    }

    /// The list column of a page, the row `chosen` marked.
    fn list(&mut self, tex: &mut UiTex, rows: &[(String, Color, Hit)], chosen: Option<usize>, mouse: Vec2) {
        const H: f32 = 35.0;
        let r = Rect::new(28.0, 140.0, 200.0, self.size.y - 160.0);
        for (k, b) in self.rolled(tex, r, H, rows.len(), mouse) {
            let (name, color, hit) = &rows[k];
            let over = self.row(b, *hit, mouse);
            entry(
                tex,
                b,
                if chosen == Some(k) {
                    1
                } else if over {
                    2
                } else {
                    0
                },
            );
            line(name, b.x + 8.0, b.y + 8.0, LIST, *color, At::Left);
        }
        self.clip(None);
    }

    fn finance(&mut self, game: &Game, tex: &mut UiTex, mouse: Vec2) {
        let Vec2 { x: w, y: h } = self.size;
        self.page(tex, Strip::Tiled("int_finance_headerback.dds"), "Finances", &[212.0]);
        let live: Vec<usize> = (0..game.players.len()).filter(|&p| !game.players[p].out).collect();
        if !live.contains(&self.player) {
            self.player = 0;
        }
        // more railroads than the original has (ours) get smaller faces, the names beside them
        let cards = Rect::new(28.0, 140.0, 200.0, h - 160.0);
        let tall = (cards.h / live.len() as f32).floor().min(145.0);
        for (k, b) in self.rolled(tex, cards, tall, live.len(), mouse) {
            let p = live[k];
            let over = self.row(b, Hit::Player(p), mouse);
            entry(
                tex,
                b,
                if p == self.player {
                    1
                } else if over {
                    2
                } else {
                    0
                },
            );
            let name = &game.players[p].name;
            if tall >= 145.0 {
                portrait(game, tex, p, 0, Rect::new(b.x + 8.0, b.y + 14.0, b.w - 17.0, 92.0));
                line(name, b.x + 8.0, b.y + 114.0, LIST, INK, At::Left);
            } else {
                let face = ((tall - 12.0) * 2.0).min(90.0);
                portrait(game, tex, p, 0, Rect::new(b.x + 7.0, b.y + 6.0, face, face * 0.5));
                for (i, part) in wrap(name, 178.0 - face, SMALL.0, Face::Normal).iter().take(2).enumerate() {
                    line(part, b.x + face + 13.0, b.y + 7.0 + i as f32 * 16.0, SMALL, INK, At::Left);
                }
            }
        }
        self.clip(None);
        bevel(tex, Rect::new(228.0, 140.0, w - 256.0, 46.0));
        line(&game.players[self.player].name, 244.0, 150.0, LARGE, INK, At::Left);
        // the table in its frame
        skin(tex, "report/competition/CS_light_frame.tga", Rect::new(228.0, 186.0, w - 256.0, h - 214.0), [59.0; 4], Fill::Tile, WHITE);
        let mut t = Rect::new(240.0, 198.0, w - 280.0, h - 238.0);
        // (a player's map may have 32 goods: what does not fit goes by)
        let over = ((277.0 + game.world.available_goods().count() as f32 * 16.0 - t.h) / 16.0).ceil().max(0.0) as usize;
        if over > 0 {
            let seen = (t.h / 16.0) as usize;
            self.scroll = ui::scroll(tex, Rect::new(t.x + t.w - 16.0, t.y, 16.0, t.h), t, seen + over, seen, self.scroll, mouse);
            t.w -= 16.0;
        } else {
            self.scroll = 0;
        }
        const NAMES: f32 = 200.0;
        let col = (t.w - NAMES) / 4.0;
        draw_rectangle(t.x, t.y, t.w, t.h, Color::from_rgba(254, 254, 254, 255));
        for k in [0.0, 2.0] {
            draw_rectangle(t.x + NAMES + k * col, t.y, col, t.h, Color::from_rgba(245, 249, 245, 255));
        }
        let now = game.calendar.year;
        let books = &game.players[self.player];
        let get = |line: &str| books.accounts(line, game.calendar.first_year(), now);
        // 4 px stay free at the right of column `gap`: below the revenues version 1.1 leaves them at
        // the third one, not at the last
        let row = |label: &str, v: [String; 4], gap: usize, y: &mut f32, style: Style| {
            line(label, t.x + NAMES, *y, style, INK, At::Right);
            for (k, v) in v.iter().enumerate() {
                let end = if k == gap { 4.0 } else { 0.0 };
                line(v, (t.x + NAMES + (k + 1) as f32 * col - end).floor(), *y, style, INK, At::Right);
            }
            *y += if style.0 == LARGE.0 { 25.0 } else { 16.0 };
        };
        let bar = |tex: &mut UiTex, y: &mut f32| {
            skin(
                tex,
                "report_separator.tga",
                Rect::new(t.x, *y, t.w, 9.0),
                [5.0, 4.0, 5.0, 4.0],
                Fill::Stretch,
                Color::from_rgba(245, 249, 245, 255),
            );
            *y += 9.0;
        };
        self.clip(Some(t));
        let mut y = t.y + 4.0 - self.scroll as f32 * 16.0;
        let year = |k: u32| now.saturating_sub(k).to_string();
        row("Revenues:", ["This Year".into(), year(1), year(2), "Lifetime".into()], 3, &mut y, LARGE);
        // what the goods brought, then the railroad's own industries
        let mut profit = [0i64; 4];
        let goods = game.world.available_goods().map(|g| (&*game.world.goods[g].name, &*game.world.goods[g].name));
        for (name, l) in goods.chain([("Industries", "Industry shares")]) {
            let v = get(l);
            (0..4).for_each(|k| profit[k] += v[k]);
            row(&format!("{name}:"), v.map(money), 3, &mut y, SMALL);
        }
        bar(tex, &mut y);
        row("Total:", profit.map(money), 3, &mut y, LARGE);
        bar(tex, &mut y);
        row("Expenses:", Default::default(), 2, &mut y, LARGE);
        let mut sum = [0i64; 4];
        for l in ["Stations", "Trains", "Tracks", "Industries", "Train Maintenance", "Train Rerouting"] {
            let v = get(l);
            (0..4).for_each(|k| sum[k] += v[k]);
            row(&format!("{l}:"), v.map(money), 2, &mut y, SMALL);
        }
        bar(tex, &mut y);
        row("Total:", sum.map(money), 2, &mut y, LARGE);
        bar(tex, &mut y);
        (0..4).for_each(|k| profit[k] += sum[k]);
        row("Total Profit:", profit.map(money), 2, &mut y, LARGE);
        self.clip(None);
    }

    fn competition(&mut self, game: &Game, tex: &mut UiTex, opts: &Options, mouse: Vec2) {
        let w = self.size.x;
        // one's own railroad first; a bought one stays, sad and grey
        let mut live: Vec<usize> = (0..game.players.len().min(game.companies.len())).collect();
        let mut ranked = live.clone();
        live.sort_by_key(|&p| p != game.actor);
        ranked.sort_by_key(|&p| -game.net_worth(p));
        // four at a time; the wheel and two buttons go through more of them (ours)
        const FIT: usize = 4;
        let (count, more) = (live.len(), live.len().saturating_sub(FIT));
        let steps = if crate::focus::has_wheel() { crate::pace::wheel_steps(1) } else { 0 };
        self.scroll = (self.scroll as i32 - steps).clamp(0, more as i32) as usize;
        let from = self.scroll;
        live = live.into_iter().skip(from).take(FIT).collect();
        plate(tex, Rect::new(8.0, 44.0, w - 16.0, 720.0), false);
        // the cards; two stand in the middle
        const CARD: f32 = 248.0;
        let cards = live.len() as f32 * CARD;
        let left = if live.len() == 2 { ((w - 16.0 - cards) * 0.5).floor() } else { 0.0 };
        for (k, &p) in live.iter().enumerate() {
            let place = (count > 1).then(|| ranked.iter().position(|&q| q == p).unwrap_or(9));
            self.card(game, tex, p, place, 16.0 + left + k as f32 * CARD, mouse);
        }
        for (b, l, on, next) in [
            (Rect::new(8.0, 200.0, 18.0, 56.0), "<", from > 0, false),
            (Rect::new(10.0 + cards, 200.0, 18.0, 56.0), ">", from < more, true),
        ] {
            if on {
                ui::button(b, l, mouse);
                self.hits.push((b, Hit::Cards(next)));
            }
        }
        // the prices of a share and the figures
        plate(tex, Rect::new(16.0, 413.0, w - 32.0, 343.0), false);
        let x = 8.0 + ((w - 984.0) * 0.5).floor();
        Self::shares(game, tex, &live, x);
        let r = Rect::new(x + 488.0, 424.0, 480.0, 321.0);
        bevel(tex, r);
        for (b, pair) in live.chunks(2).enumerate() {
            Self::figures(game, tex, opts, pair, r.x + 11.0, r.y + 11.0 + b as f32 * 150.0);
        }
    }

    /// The prices of the shares: one for every two years gone, and today's.
    fn shares(game: &Game, tex: &mut UiTex, live: &[usize], x: f32) {
        skin(tex, "report/competition/CS_light_frame.tga", Rect::new(x, 424.0, 480.0, 321.0), [59.0; 4], Fill::Tile, WHITE);
        let o = vec2(x + 22.0, 444.0);
        let prices: Vec<Vec<f32>> =
            live.iter().map(|&p| game.companies[p].past.iter().copied().chain([game.companies[p].price]).collect()).collect();
        let years = prices.iter().map(Vec::len).max().unwrap_or(1) as f32 + 2.0;
        let c = Chart {
            plot: Rect::new(o.x + 40.0, o.y + 60.0, 365.0, 181.0),
            x: scale(0.0, years, 365.0, YEARS),
            y: price_scale(&prices.concat(), 181.0),
        };
        c.axes(Color::from_rgba(254, 254, 254, 255), Color::from_rgba(128, 128, 128, 255), Color::from_rgba(192, 192, 192, 255), false);
        for (&p, v) in live.iter().zip(&prices).rev() {
            c.line(spread(v, years), 1.0, ui::owner_color(p));
        }
        // the names, three to a row
        let names: Vec<&str> = live.iter().map(|&p| game.players[p].name.as_str()).collect();
        let mut at = vec![10.0];
        for k in 0..names.len().min(3) {
            let wide = names.iter().skip(k).step_by(3).map(|n| said(n, KEY, Face::Sans)).fold(0.0, f32::max);
            at.push(at[k] + 15.0 + wide + 30.0);
        }
        let b = Rect::new(
            (o.x + (445.0 - at[at.len() - 1] + 20.0) * 0.5).round(),
            o.y + 2.0,
            at[at.len() - 1] - 20.0,
            names.len().div_ceil(3) as f32 * 17.0 + 17.0,
        );
        draw_rectangle_lines(b.x, b.y, b.w, b.h, 2.0, BLACK);
        for (k, name) in names.iter().enumerate() {
            let (x, y) = (b.x + at[k % 3], b.y + 17.0 + (k / 3) as f32 * 17.0);
            swatch(x, y, ui::owner_color(live[k]));
            put(name, x + 15.0, y, KEY, Face::Sans, BLACK, At::Left);
        }
    }

    /// The table of one or two railroads from (x, y).
    fn figures(game: &Game, tex: &mut UiTex, opts: &Options, who: &[usize], x: f32, y: f32) {
        const WIDE: f32 = 458.0;
        let right = |k: usize| x + (WIDE * (k + 2) as f32 / (who.len() + 1) as f32).ceil();
        line("Railroad", x, y, MEDIUM, INK, At::Left);
        for (k, &p) in who.iter().enumerate() {
            line(&game.players[p].name, right(k), y, LIST, written(p), At::Right);
        }
        thin(tex, x, y + 18.0, WIDE);
        let rows = ["Cash", "Net Worth", "Ann. Profits", "Track", "# of Trains", "Stock"];
        for (i, name) in rows.iter().enumerate() {
            let y = y + 24.0 + i as f32 * 18.0;
            line(name, x, y, MEDIUM, INK, At::Left);
            for (k, &p) in who.iter().enumerate() {
                let pl = &game.players[p];
                let co = &game.companies[p];
                let [income, upkeep] = pl.year();
                let v = match i {
                    0 => money(pl.cash),
                    1 => money(game.net_worth(p)),
                    2 => money(income - upkeep),
                    3 => {
                        // 60 to a mile here, 400 everywhere else
                        let miles = game.net.pieces.iter().filter(|x| x.owner == p).map(|x| x.curve.length).sum::<f32>() as i64 / 60;
                        if opts.metric { format!("{} km", grouped(kilometers(miles))) } else { format!("{} mi.", grouped(miles)) }
                    }
                    4 => game.trains.iter().filter(|t| t.owner == p).count().to_string(),
                    // the shares it holds of itself
                    _ => format!("{} ({}/{SHARES})", money_exact(if pl.out { 0.0 } else { co.price }), co.held[p]),
                };
                line(&v, right(k), y, LIST, INK, At::Right);
            }
        }
    }

    /// A railroad's card: its owner, what it is known for, its shares.
    fn card(&mut self, game: &Game, tex: &mut UiTex, p: usize, place: Option<usize>, x: f32, mouse: Vec2) {
        bevel(tex, Rect::new(x, 52.0, 240.0, 353.0));
        let face = Rect::new(x + 9.0, 61.0, 222.0, 113.0);
        // the first is glad, the second angry, the last sad
        let out = game.players[p].out;
        let mood = match place {
            _ if out => 3,
            None => 0,
            Some(0) => 1,
            Some(k) if k + 1 == game.players.len() => 3,
            Some(1) => 2,
            _ => 0,
        };
        portrait(game, tex, p, mood, face);
        skin(tex, "report/CS_Baron_Outline.tga", face, [4.0; 4], Fill::None, WHITE);
        for (i, l) in wrap(&game.players[p].name, 100.0, S, Face::Bold).iter().enumerate() {
            let (x, y) = (x + 226.0 - MEDIUM.wide(l), 90.0 + i as f32 * 18.0);
            ui::soft(l, x, y, Face::Bold, if out { GRAY } else { WHITE }, ui::SHADE);
        }
        if let Some(k) = place.filter(|&k| k < 3 && !out) {
            icon(tex, &format!("CS_Ribbon_{}.tga", k + 1), x + 181.0, 112.0);
        }
        // the goods that are the largest part of all it has delivered,
        // with nothing in the line of one it never brought; the first title is for the one who
        // brings the most of it, of all
        let own = |g: usize| game.players[p].delivered.get(g).copied().unwrap_or(0);
        let goods = 0..game.world.goods.len();
        let all = goods.clone().map(own).sum::<u32>().max(1);
        let mut known: Vec<(u32, usize)> = goods.map(|g| (own(g) * 100 / all, g)).collect();
        known.sort_by_key(|k| std::cmp::Reverse(k.0));
        for (k, &(part, g)) in known.iter().take(3).enumerate().filter(|n| own(n.1.1) > 0) {
            let first = game.leaders(g).first().is_some_and(|l| l.0 == p && l.1 > 0);
            let y = 174.0 + k as f32 * 32.0;
            line(&game.world.goods[g].titles[!first as usize], x + 120.0, y, SMALL, INK, At::Mid);
            line(&format!("{part}% of deliveries"), x + 120.0, y + 16.0, ITALIC, INK, At::Mid);
        }
        self.stocks(game, tex, p, vec2(x + 9.0, 271.0), mouse);
    }

    /// The "Stocks" box: ten certificates in their holders' colours, Sell and Buy.
    fn stocks(&mut self, game: &Game, tex: &mut UiTex, p: usize, at: Vec2, mouse: Vec2) {
        plate(tex, Rect::new(at.x, at.y, 222.0, 125.0), true);
        let light = |s: &str, x: f32, y: f32| ui::bright(s, ui::middle(s, S, Face::Bold, x, 0.0), y);
        light("Stocks", at.x + 109.0, at.y + 26.0);
        let mut holders = game.holders(p);
        for k in 0..SHARES as usize {
            let (x, y) = (at.x + 9.0 + k as f32 * 20.0, at.y + 35.0);
            icon(tex, "stock_certificate_background.tga", x - 1.0, y - 1.0);
            if let Some(h) = holders.next()
                && let Some(t) = tex.get("stock_certificate.tga")
            {
                // the picture's paper is clear: the holder's colour shows through it
                draw_rectangle(x, y, 16.0, 32.0, ui::owner_color(h));
                draw_texture(&t, x, y, WHITE);
            }
        }
        let [sell, buy] = if game.players[p].out {
            ["Sell", "Buy"].map(String::from)
        } else {
            [game.companies[p].sell_price(), game.share_cost(p)].map(money)
        };
        let y = at.y + 92.0;
        let sold = controls::tall(Rect::new(at.x + 11.0, y + 3.0, ui::push_width(&sell) - 6.0, 18.0));
        let wide = ui::push_width(&buy) - 6.0;
        let bought = controls::tall(Rect::new(at.x + 205.0 - wide, y + 3.0, wide, 18.0));
        light("Sell", sold.x + sold.w * 0.5 - 1.0, at.y + 84.0);
        light("Buy", bought.x + bought.w * 0.5 + 1.0, at.y + 84.0);
        let [can_sell, can_buy] = game.trade_open(p);
        for (r, name, on, ask) in [(sold, &sell, can_sell, Ask::Sell(p)), (bought, &buy, can_buy, Ask::Buy(p))] {
            ui::button_if(r, name, on, mouse);
            if on {
                self.hits.push((r, Hit::Ask(ask)));
            }
        }
    }

    /// The eras (one the original, its goals) and the year on their rule.
    fn victory(&mut self, game: &Game, tex: &mut UiTex, mouse: Vec2) {
        let Vec2 { x: w, y: h } = self.size;
        self.page(tex, Strip::Once("int_victory_headerback.dds"), "Victory Conditions", &[]);
        let room = Rect::new(28.0, 140.0, w - 96.0, h - 168.0);
        let block_w = room.w - 144.0;
        // won or lost for good, or still open
        let end = |k: usize, j: usize| {
            let past = k < game.goals.era;
            let met = game.goals.met.get(k).and_then(|m| m.get(j)).copied().unwrap_or(false);
            if met || !past && game.goal_met(&game.world.eras[k].conditions[j].goal) { Some(true) } else { past.then_some(false) }
        };
        let goal_lines = |k: usize, j: usize| {
            let c = &game.world.eras[k].conditions[j];
            let mut v = wrap(&c.text, block_w - 306.0, S, Face::Normal);
            v.extend(game.goal_lines(&c.goal, end(k, j)));
            v
        };
        // the name, the coin and the years left beside the goals
        let heights: Vec<f32> = game
            .world
            .eras
            .iter()
            .enumerate()
            .map(|(k, e)| {
                24.0 + 40.0 + (0..e.conditions.len()).map(|j| goal_lines(k, j).len().max(2) as f32 * 16.0 + 16.0).sum::<f32>().max(124.0)
            })
            .collect();
        self.scroll = ui::rolling(tex, room, heights.iter().sum(), true, self.scroll, mouse).0;
        let rule = Rect::new(room.x, room.y + 1.0, 128.0, room.h - 1.0);
        if let Some(t) = tex.tga("panel_tile01.tga") {
            let r = Rect::new(rule.x + 9.0, rule.y + 9.0, rule.w - 17.0, rule.h - 18.0);
            tile(&t, Rect::new(0.0, 0.0, t.width(), t.height()), r, WHITE);
            shine(tex, r);
        }
        skin(tex, "panel_frame.tga", rule, [48.0; 4], Fill::None, WHITE);
        self.clip(Some(room));
        let mut y = room.y - self.scroll as f32;
        let now = game.calendar.year;
        let mut year_at = None;
        for (k, era) in game.world.eras.iter().enumerate() {
            let block = Rect::new(156.0, y, block_w, heights[k]);
            y += heights[k];
            if game.goals.era == k {
                let (from, to) = (era.begin.1 as f32, era.end.1 as f32);
                year_at = Some(block.y + ((now as f32 - from) * block.h / (to - from).max(1.0)).round());
                skin(tex, "panel_bevel_highlighted.tga", block, [12.0, 11.0, 12.0, 11.0], Fill::Stretch, WHITE);
            } else {
                bevel(tex, block);
            }
            let (x, top) = (block.x + 12.0, block.y + 12.0);
            entry(tex, Rect::new(x, top, 206.0, 40.0), 0);
            line(&era.name, x + 103.0, top + 11.0, MEDIUM, INK, At::Mid);
            let won = game.goals.won.get(k).copied();
            if let Some(t) = tex.get(if won == Some(true) { "report_coin_gold.tga" } else { "report_coin_default.tga" }) {
                draw_texture(&t, (x + 103.0 - t.width() * 0.5).floor(), top + 44.0, WHITE);
            }
            if won.is_none() {
                line(&format!("({} years remaining)", era.end.1.saturating_sub(now)), x + 103.0, top + 150.0, SMALL, INK, At::Mid);
            }
            line(&format!("Complete by {}", era.end.1), x + 214.0, top + 12.0, SMALL, INK, At::Left);
            let mut at = top + 40.0;
            for j in 0..era.conditions.len() {
                let mark = match end(k, j) {
                    Some(true) => "challenge_win.tga",
                    Some(false) => "challenge_loss.tga",
                    None => "challenge_undecided.tga",
                };
                if let Some(t) = tex.get(mark) {
                    draw_texture(&t, (x + 247.0 - t.width() * 0.5).floor(), at, WHITE);
                }
                let lines = goal_lines(k, j);
                for (i, l) in lines.iter().enumerate() {
                    line(l, x + 278.0, at + i as f32 * 16.0, SMALL, INK, At::Left);
                }
                at += lines.len().max(2) as f32 * 16.0 + 16.0;
            }
        }
        // the pointer's middle on the year, never above the first era
        if let Some(y) = year_at
            && let Some(t) = tex.get("report_datepointer.tga")
        {
            let y = (y - (t.height() * 0.5).floor()).max(room.y);
            draw_texture(&t, room.x, y, WHITE);
            line(&now.to_string(), room.x + 8.0, y + (t.height() * 0.5).floor() - 8.0, SMALL, INK, At::Left);
        }
        self.clip(None);
    }

    /// Keeps what is drawn next inside `r` of the page.
    fn clip(&self, r: Option<Rect>) {
        let k = self.scale;
        clip(r.map(|r| Rect::new(r.x * k, r.y * k, r.w * k, r.h * k)));
    }

    /// Your trains, the chosen one's route and figures.
    fn trains(&mut self, game: &Game, tex: &mut UiTex, mine: &[usize], mouse: Vec2) {
        let Vec2 { x: w, y: h } = self.size;
        let Some(i) = self.train else {
            self.page(tex, Strip::Once("int_trains_headerback.dds"), "Trains", &[282.0]);
            bevel(tex, Rect::new(298.0, 140.0, w - 326.0, h - 172.0));
            line("You don't own any trains!", 313.0, 155.0, MEDIUM, INK, At::Left);
            return;
        };
        let t = &game.trains[i];
        // over its page stands the engine's picture of the route screen
        self.page(tex, Strip::Once(t.engine.icon.as_deref().unwrap_or("int_trains_headerback.dds")), "", &[282.0]);
        // a name of its own is yellow (`<color=#FFFF0F>`)
        line(&game.train_name(i), 317.0, 85.0, MEDIUM, if t.title.is_some() { ui::NAMED } else { INK }, At::Left);
        let months = game.calendar.months(t.counter);
        let age = if months < 12 { format!("{months} months old") } else { format!("{} years old", months / 12) };
        line(&format!("{}, {age}", t.engine.model_name()), 316.0, 111.0, SMALL, INK, At::Left);
        // the three share the room their labels leave
        let sorts = ["Money", "Maint.", "Wait"].map(|n| (n, ui::push_width(n)));
        let spare = (237.0 - sorts.iter().map(|s| s.1).sum::<f32>()) / 3.0;
        let mut x = 39.0f32;
        for (k, (name, own)) in sorts.into_iter().enumerate() {
            self.push(Rect::new(x.round(), 151.0, (own + spare - 6.0).round(), 18.0), name, Hit::Sort(k), mouse);
            x += own + spare + 26.0 / 3.0;
        }
        let r = Rect::new(28.0, 180.0, 270.0, h - 200.0);
        for (k, b) in self.rolled(tex, r, 80.0, mine.len(), mouse) {
            let j = mine[k];
            let u = &game.trains[j];
            let over = self.row(b, Hit::Train(j), mouse);
            // made anew whenever the page opens, a list of one row does not mark it
            let marked = j == i && mine.len() > 1;
            entry(
                tex,
                b,
                if marked {
                    1
                } else if over {
                    2
                } else {
                    0
                },
            );
            line(&u.title.clone().unwrap_or_else(|| u.engine.model_name()), b.x + 8.0, b.y + 8.0, SMALL, INK, At::Left);
            for (n, c) in u.cars.iter().enumerate() {
                car(game, tex, c.good, b.x + 8.0 + n as f32 * 40.0, b.y + 32.0);
            }
            let v = train_figure(game, j, self.sort.0);
            let v = if self.sort.0 == 2 { format!("{v}%") } else { money(v) };
            line(&v, b.x + 8.0, b.y + 58.0, SMALL, INK, At::Left);
        }
        self.clip(None);
        // the train's buttons share the room left over
        let foot = h - 116.0;
        let names = [("Scrap", Ask::Scrap(i)), ("Customize", Ask::Customize(i)), ("Upgrade", Ask::Upgrade(i)), ("View", Ask::View(i))];
        let spare = (w - 350.0 - 24.0 - names.iter().map(|n| ui::push_width(n.0)).sum::<f32>()) / 4.0;
        let mut x = 310.0;
        for (k, (name, a)) in names.into_iter().enumerate() {
            let own = ui::push_width(name);
            let more = ((k + 1) as f32 * spare).ceil() - (k as f32 * spare).ceil();
            let r = if name == "View" { Rect::new(x + more, foot, own, 0.0) } else { Rect::new(x, foot, own + more, 0.0) };
            self.push(Rect::new(r.x + 3.0, foot + 38.0, r.w - 6.0, 18.0), name, Hit::Ask(a), mouse);
            x += own + more + 8.0;
        }
        // the route
        let half = ((w - 330.0) * 0.5).floor();
        let route = Rect::new(302.0, 144.0, half, foot - 144.0);
        bevel(tex, route);
        let x = route.x + 16.0;
        line("Route", x, 160.0, MEDIUM, INK, At::Left);
        let mut y = 186.0;
        let room = ((route.y + route.h - 56.0 - y) / 48.0).max(1.0) as usize;
        // what is longer than the box is cut at its rim
        self.clip(Some(Rect::new(route.x + 3.0, route.y + 3.0, route.w - 6.0, route.h - 6.0)));
        for (k, &s) in t.stops.iter().enumerate().take(room) {
            line(&format!("{}. {}", k + 1, game.station_label(s)), x, y, SMALL, INK, At::Left);
            if let Some(p) = tex.get("TrainIcon.tga") {
                draw_texture_ex(&p, x, y + 24.0, WHITE, DrawTextureParams { dest_size: Some(vec2(32.0, 16.0)), ..Default::default() });
            }
            let goods: Vec<usize> = t.plan.get(k).map(|p| p.cars.clone()).unwrap_or_else(|| t.cars.iter().map(|c| c.good).collect());
            for (n, g) in goods.into_iter().enumerate() {
                car(game, tex, g, x + 40.0 + n as f32 * 40.0, y + 24.0);
            }
            y += 48.0;
        }
        self.clip(None);
        self.push(Rect::new(x + 3.0, y + 9.0, half - 38.0, 18.0), "Edit Route", Hit::Ask(Ask::Route(i)), mouse);
        // money, time and an empty third
        let x = route.x + half;
        let third = (route.h / 3.0).ceil();
        for k in 0..3 {
            let top = 144.0 + k as f32 * third;
            bevel(tex, Rect::new(x, top, w - 28.0 - x, if k == 2 { foot - top } else { third }));
        }
        let (x, wide) = (x + 16.0, w - 60.0 - x);
        let s = &t.stats;
        let names = ["Revenue", "Maintenance", "Profit"];
        let sums = |head: &str, v: [i64; 3]| [head.to_string(), money(v[0]), money(v[1]), money(v[2])];
        let year = sums("Last 5 Years", [s.year_revenue(), -s.year_maint(), s.year_revenue() - s.year_maint()]);
        let life = sums("Lifetime", [s.life_revenue, -s.life_maint, s.life_revenue - s.life_maint]);
        // three columns as wide as what is in them and a third of the rest
        let widest = |v: &[String]| v.iter().enumerate().map(|(k, t)| if k == 0 { MEDIUM } else { SMALL }.wide(t)).fold(0.0, f32::max);
        let cols = [names.iter().map(|n| SMALL.wide(n)).fold(0.0, f32::max), widest(&year), widest(&life)];
        let more = (wide - cols.iter().sum::<f32>()) / 3.0;
        let ends = [x + cols[0] + more, x + cols[0] + cols[1] + 2.0 * more, x + wide].map(f32::ceil);
        thin(tex, x, 178.0, wide);
        for k in 0..4 {
            let (y, style) = if k == 0 { (160.0, MEDIUM) } else { (167.0 + k as f32 * 16.0, SMALL) };
            if k > 0 {
                line(names[k - 1], ends[0], y, SMALL, INK, At::Right);
            }
            line(&year[k], ends[1], y, style, INK, At::Right);
            line(&life[k], ends[2], y, style, INK, At::Right);
        }
        let top = 144.0 + third;
        line("Time Allocation", x + wide * 0.5, top + 16.0, MEDIUM, INK, At::Mid);
        thin(tex, x, top + 34.0, wide);
        let rows = [
            ("Attaching/detaching cars", s.attach_pct() as i64),
            ("Waiting", s.wait_pct() as i64),
            ("Moving/loading/unloading", s.moving_pct()),
        ];
        let end = rows.iter().map(|r| SMALL.wide(r.0)).fold(0.0, f32::max)
            - rows.iter().map(|r| SMALL.wide(&format!("{}%", r.1))).fold(0.0, f32::max);
        let end = x + ((wide + end) * 0.5).ceil();
        for (k, (name, v)) in rows.into_iter().enumerate() {
            let y = top + 39.0 + k as f32 * 16.0;
            line(name, end, y, SMALL, INK, At::Right);
            line(&format!("{v}%"), x + wide, y, SMALL, INK, At::Right);
        }
    }

    fn goods(&mut self, game: &Game, tex: &mut UiTex, mouse: Vec2) {
        self.page(tex, Strip::Once("int_goods_headerback.dds"), "Goods", &[212.0]);
        self.good = self.good.filter(|&g| game.world.good_available(g));
        let mut rows = vec![("Overview".to_string(), INK, Hit::Good(None))];
        rows.extend(game.world.available_goods().map(|g| (game.world.goods[g].name.clone(), INK, Hit::Good(Some(g)))));
        let selected = rows.iter().position(|row| row.2 == Hit::Good(self.good));
        self.list(tex, &rows, selected, mouse);
        match self.good {
            Some(g) => self.good_page(game, tex, g),
            None => self.goods_overview(game, tex, mouse),
        }
    }

    /// The prices of all the goods and who ships them (chart).
    fn goods_overview(&mut self, game: &Game, tex: &mut UiTex, mouse: Vec2) {
        let Vec2 { x: w, y: h } = self.size;
        let o = chart_frame(tex, 228.0 + ((w - 256.0 - 624.0) * 0.5).floor(), 148.0, 600.0, 300.0);
        draw_rectangle(o.x, o.y, 600.0, 300.0, Color::from_rgba(238, 238, 238, 120));
        draw_rectangle_lines(o.x, o.y, 600.0, 300.0, 2.0, Color::from_rgba(204, 204, 204, 255));
        let shown: Vec<usize> = game.world.available_goods().collect();
        let color = |g: usize| {
            let c = game.world.goods[g].color;
            Color::from_rgba(c[0], c[1], c[2], 255)
        };
        // a price is noted at each New Year
        let prices: Vec<Vec<f32>> =
            shown.iter().map(|&g| game.events.prices.get(g).map(|v| v.iter().map(|&p| p as f32).collect()).unwrap_or_default()).collect();
        let years = prices.iter().map(Vec::len).max().unwrap_or(0) as f32;
        let top = prices.iter().flatten().copied().fold(0.0, f32::max);
        let widest = shown.iter().map(|&g| said(&game.world.goods[g].name, KEY, Face::Sans)).fold(0.0, f32::max);
        // (more goods than the original's maps have go by)
        const ROWS: usize = 14;
        let more = shown.len() > ROWS;
        let wide = 35.0 + widest.round() + if more { 16.0 } else { 0.0 };
        let key = Rect::new(o.x + 589.0 - wide, o.y + 40.0, wide, shown.len().min(ROWS) as f32 * 17.0 + 17.0);
        let c = Chart {
            plot: Rect::new(o.x + 60.0, o.y + 40.0, key.x - o.x - 70.0, 200.0),
            x: scale(0.0, years.max(1.0), key.x - o.x - 70.0, YEARS),
            y: if top > 0.0 { scale(0.0, top + 1000.0, 200.0, 20.0) } else { scale(0.0, 1000.0, 200.0, 20.0) },
        };
        c.axes(Color::from_rgba(254, 254, 254, 255), Color::from_rgba(160, 128, 64, 255), Color::from_rgba(204, 204, 204, 255), true);
        // the first good's line lies on top
        for (&g, v) in shown.iter().zip(&prices).rev() {
            let start = years - v.len() as f32;
            c.line(spread(v, years - start).map(|(x, y)| (x + start, y)), 3.0, color(g));
        }
        put("Goods", o.x + 300.0, o.y + 19.0, 29.0, Face::Sans, BLACK, At::Mid);
        draw_rectangle_lines(key.x, key.y, key.w, key.h, 2.0, BLACK);
        self.key = if more {
            let bar = Rect::new(key.x + key.w - 17.0, key.y + 1.0, 16.0, key.h - 2.0);
            ui::scroll(tex, bar, Rect::new(o.x, o.y, 600.0, 300.0), shown.len(), ROWS, self.key, mouse)
        } else {
            0
        };
        for (k, &g) in shown.iter().skip(self.key).take(ROWS).enumerate() {
            let y = key.y + 17.0 + k as f32 * 17.0;
            swatch(key.x + 10.0, y, color(g));
            put(&game.world.goods[g].name, key.x + 25.0, y, KEY, Face::Sans, BLACK, At::Left);
        }
        // today's prices and the leaders
        let r = Rect::new(236.0, 480.0, w - 272.0, h - 516.0);
        bevel(tex, r);
        let x = [220.0, 316.0].map(|c| r.x + 12.0 + (c * w / 1024.0).trunc());
        line("Price", x[0] + 4.0, 492.0, LARGE, INK, At::Left);
        line("Industry Leaders", x[1], 492.0, LARGE, INK, At::Left);
        thin(tex, r.x + 32.0, 517.0, r.w - 64.0);
        let room = ((r.y + r.h - 532.0) / 16.0) as usize;
        let fit = if shown.len() > room.max(14) { room } else { shown.len() };
        self.low = if shown.len() > fit {
            let bar = Rect::new(r.x + r.w - 22.0, 522.0, 16.0, r.y + r.h - 528.0);
            ui::scroll(tex, bar, r, shown.len(), fit, self.low, mouse)
        } else {
            0
        };
        let end = r.x + r.w - if shown.len() > fit { 26.0 } else { 10.0 };
        self.clip(Some(Rect::new(r.x + 8.0, r.y + 8.0, r.w - 16.0, r.h - 16.0)));
        for (k, &g) in shown.iter().skip(self.low).take(fit).enumerate() {
            let y = 524.0 + k as f32 * 16.0;
            line(&game.world.goods[g].name, x[0] - 4.0, y, SMALL, INK, At::Right);
            line(&money(game.car_price(g) as i64), x[0] + 4.0, y, SMALL, INK, At::Left);
            let mut x = x[1];
            for (p, part) in game.leaders(g) {
                let s = format!("{} {part}%", game.players[p].name);
                // (of ten rivals the smallest shares find no room)
                if game.players.len() > 4 && x + SMALL.wide(&s) > end {
                    break;
                }
                line(&s, x, y, SMALL, written(p), At::Left);
                x += SMALL.wide(&s) + 16.0;
            }
        }
        self.clip(None);
    }

    /// One good: its price, who ships it, and its prices year by year.
    fn good_page(&self, game: &Game, tex: &mut UiTex, g: usize) {
        let Vec2 { x: w, y: h } = self.size;
        let good = &game.world.goods[g];
        let low = h - 346.0;
        let r = Rect::new(232.0, 144.0, w - 612.0, low - 148.0);
        bevel(tex, r);
        // the picture and the name share the room left over, each in the middle of its part
        let named = LARGE.wide(&good.name);
        let first = 90.0 + ((r.w - 90.0 - named) * 0.5).ceil().max(0.0);
        if !good.pictures.large.is_empty() {
            icon(tex, &good.pictures.large, r.x + 18.0 + ((first - 26.0) * 0.5).floor() - 32.0, r.y + 8.0);
        }
        line(&good.name, r.x + (first + r.w) * 0.5, r.y + 27.0, LARGE, INK, At::Mid);
        thin(tex, r.x + 20.0, r.y + 80.0, r.w - 40.0);
        let mid = r.x + (r.w * 0.5).ceil();
        line("Price:", mid, r.y + 85.0, MEDIUM, INK, At::Right);
        line(&money(game.car_price(g) as i64), mid + 8.0, r.y + 85.0, MEDIUM, INK, At::Left);
        thin(tex, r.x + 20.0, r.y + 103.0, r.w - 40.0);
        let leaders = game.leaders(g);
        let tall = ((r.h - 118.0) / leaders.len().max(1) as f32).floor().min(18.0);
        for (k, (p, part)) in leaders.iter().enumerate() {
            let y = r.y + 110.0 + k as f32 * tall;
            line(&format!("{part}%"), mid - 4.0, y, MEDIUM, INK, At::Right);
            line(&game.players[*p].name, mid + 4.0, y, MEDIUM, written(*p), At::Left);
        }
        let o = chart_frame(tex, w - 376.0, 144.0, 320.0, 250.0);
        let parts: Vec<(String, Color, u32)> = (0..game.players.len())
            .map(|p| (game.players[p].name.clone(), ui::owner_color(p), game.players[p].delivered.get(g).copied().unwrap_or(0)))
            .filter(|p| p.2 > 0)
            .collect();
        pie(o, &parts);
        chart_shade(tex, Rect::new(o.x, o.y, 320.0, 250.0));
        // its price year by year between its own least and greatest
        let o = chart_frame(tex, 228.0 + ((w - 256.0 - 524.0) * 0.5).floor(), low, 500.0, 298.0);
        let prices: Vec<f32> = game.events.prices.get(g).map(|v| v.iter().map(|&p| p as f32).collect()).unwrap_or_default();
        let (from, to) = (
            prices.iter().copied().fold(good.min_price, f32::min) - 1000.0,
            prices.iter().copied().fold(good.max_price, f32::max) + 1000.0,
        );
        let c = Chart {
            plot: Rect::new(o.x + 55.0, o.y + 50.0, 420.0, 205.0),
            x: scale(0.0, prices.len().max(1) as f32, 420.0, YEARS),
            y: scale(from, to, 205.0, 20.0),
        };
        draw_rectangle(o.x, o.y, 500.0, 298.0, Color::from_rgba(204, 204, 204, 120));
        c.axes(Color::from_rgba(204, 204, 204, 255), Color::from_rgba(160, 128, 64, 255), Color::from_rgba(170, 170, 170, 255), true);
        for v in [good.max_price, good.min_price] {
            c.line([(0.0, v), (prices.len().max(1) as f32, v)].into_iter(), 1.0, BLACK);
        }
        c.line(prices.iter().enumerate().map(|(k, &v)| (k as f32, v)), 2.0, Color::from_rgba(204, 0, 0, 255));
        put("Price", o.x + 250.0, o.y + 19.0, 29.0, Face::Sans, BLACK, At::Mid);
        chart_shade(tex, Rect::new(o.x, o.y, 500.0, 298.0));
    }

    /// Your industries in cities (their texts).
    fn industries(&mut self, game: &Game, tex: &mut UiTex, mouse: Vec2) {
        let Vec2 { x: w, y: h } = self.size;
        self.page(tex, Strip::Once("int_industries_headerback.dds"), "Industries", &[212.0, 400.0]);
        let all = owned(game);
        self.industry = self.industry.filter(|p| all.contains(p)).or(all.first().copied());
        let Some(p) = self.industry else {
            line("You don't own any in-city industries!", 240.0, 152.0, MEDIUM, INK, At::Left);
            return;
        };
        let rows: Vec<_> = all.iter().map(|&i| (game.producers[i].name.clone(), INK, Hit::Industry(i))).collect();
        self.list(tex, &rows, all.iter().position(|&i| i == p), mouse);
        let pr = &game.producers[p];
        let smr_game::producers::Owner::Industry(n) = pr.owner else { return };
        let ty = &game.world.industry_types[game.world.industries[n].ty];
        let level = (pr.level as usize).min(2);
        let large = ty.picture.as_deref().and_then(|n| tex.get(n));
        framed(tex, large, 244.0, 160.0, 336.0, 474.0, &pr.name);
        self.push(Rect::new(407.0, 679.0, 58.0, 18.0), "View", Hit::Ask(Ask::Industry(p)), mouse);
        let (x, wide) = (636.0, w - 672.0);
        let end = x + wide - 16.0;
        // what it is
        bevel(tex, Rect::new(x, 148.0, wide, 124.0));
        let city = game.world.industries[n].city.map_or("", |c| game.world.cities[c].name.as_str());
        let named = |what: &str, v: &[String]| if v.is_empty() { String::new() } else { format!("{what}: {}", v.join(" and ")) };
        let about =
            [format!("{} ({})", pr.name, SIZES[level]), city.to_string(), named("Accepts", &ty.inputs), named("Produces", &ty.outputs)];
        // the lines share the plate's height, an empty one too
        let room = 92.0 - about.iter().filter(|s| !s.is_empty()).count() as f32 * 18.0;
        let mut y = 164.0;
        for (k, s) in about.iter().enumerate() {
            let high = if s.is_empty() { 0.0 } else { 18.0 } + ((room - k as f32) / 4.0).ceil();
            line(s, x + 16.0, y + (high * 0.5).floor() - 9.0, MEDIUM, INK, At::Left);
            y += high;
        }
        // what it has cost and brought
        bevel(tex, Rect::new(x, 276.0, wide, 144.0));
        let month = game.calendar.month;
        let years = pr.years_to_profit(month);
        let rows = [
            ("Purchase Price:", money(pr.price)),
            ("Revenue:", money(pr.share[2])),
            ("Profit:", money(pr.share[2] - pr.price)),
            ("Yearly Revenue:", money(pr.yearly(month))),
            ("Est. Years Until Profit:", years.clone()),
        ];
        for (k, (name, v)) in rows.iter().enumerate() {
            let y = 292.0 + k as f32 * 16.0;
            line(name, x + 16.0, y, SMALL, INK, At::Left);
            line(v, end, y, SMALL, INK, At::Right);
        }
        if years == "Never!" {
            line("No goods are being delivered.", x + 16.0, 379.0, MEDIUM, INK, At::Left);
        }
        // the sizes, its own with what it means; the ones above it stand at the plate's foot
        let r = Rect::new(x, 424.0, wide, h - 468.0);
        bevel(tex, r);
        let grow = if level == 2 {
            format!("{} is at its maximum size.", pr.name)
        } else {
            format!("Grow this {} by delivering goods to {city}. The following goods are needed: {}.", ty.name, ty.inputs.join(", "))
        };
        let grow = wrap(&grow, wide - 32.0, S, Face::Normal);
        let mut y = r.y + 16.0;
        for (k, size) in SIZES.iter().enumerate() {
            let text = if k == level { format!("{size} Industry") } else { format!("{size} Industry - {}%", owner_part(k)) };
            line(&text, x + 16.0, y, MEDIUM, INK, At::Left);
            y += 18.0;
            if k == level {
                let text = format!(
                    "Gives the owner of this industry {}% of any delivery payment for a good accepted by this industry.",
                    owner_part(k)
                );
                for l in wrap(&text, wide - 32.0, S, Face::Normal) {
                    line(&l, x + 16.0, y, SMALL, INK, At::Left);
                    y += 16.0;
                }
                y = y.max(r.y + r.h - 16.0 - grow.len() as f32 * 16.0 - (2 - k) as f32 * 18.0);
            }
        }
        for l in &grow {
            line(l, x + 16.0, y, SMALL, INK, At::Left);
            y += 16.0;
        }
    }

    /// The patents that have come up (texts).
    fn patents(&mut self, game: &Game, tex: &mut UiTex, mouse: Vec2) {
        let Vec2 { x: w, y: h } = self.size;
        let all: Vec<(usize, Held)> = (0..game.world.patents.len()).filter_map(|k| Some((k, patent_state(game, k)?))).collect();
        self.patent = self.patent.filter(|p| all.iter().any(|a| a.0 == *p)).or(all.first().map(|a| a.0));
        self.page(tex, Strip::Tiled("int_pat_headerback.dds"), "Patents", &[212.0, 400.0]);
        let Some(at) = self.patent.and_then(|k| all.iter().position(|a| a.0 == k)) else {
            bevel(tex, Rect::new(228.0, 140.0, w - 256.0, h - 172.0));
            line("No patents have become available yet.", 243.0, 155.0, MEDIUM, INK, At::Left);
            return;
        };
        let owner = |a: &Held| if let Held::By(p, _) = a { written(*p) } else { INK };
        let rows: Vec<_> = all.iter().map(|a| (game.world.patents[a.0].name.clone(), owner(&a.1), Hit::Patent(a.0))).collect();
        self.list(tex, &rows, Some(at).filter(|_| rows.len() > 1), mouse);
        let patent = &game.world.patents[all[at].0];
        let large = patent.large.as_deref().and_then(|n| tex.get(n));
        framed(tex, large, 240.0, 180.0, 344.0, 480.0, &patent.name);
        let (x, wide) = (636.0, w - 672.0);
        bevel(tex, Rect::new(x, 148.0, wide, 144.0));
        line(&patent.name, x + 16.0, 164.0, MEDIUM, INK, At::Left);
        // only the owner's name has the owner's colour
        let (owner, rest) = match all[at].1 {
            Held::By(p, _) => (Some(("Owner: ", p)), ""),
            Held::Once(p) => (Some(("Public domain (Originally owned by ", p)), ")"),
            Held::Free => (None, "Public domain"),
        };
        let mut at_x = x + 16.0;
        let mut part = |s: &str, color: Color| {
            line(s, at_x, 193.0, MEDIUM, color, At::Left);
            at_x += said(s, S, Face::Bold);
        };
        if let Some((before, p)) = owner {
            part(before, INK);
            part(&game.players[p].name, written(p));
        }
        part(rest, INK);
        if let Held::By(_, months) = all[at].1 {
            let left = if months < 12 { format!("{months} months") } else { format!("{} years", months / 12) };
            line(&format!("Public domain in {left}"), x + 16.0, 222.0, MEDIUM, INK, At::Left);
        }
        bevel(tex, Rect::new(x, 296.0, wide, h - 340.0));
        for (k, l) in wrap(&patent.about, wide - 32.0, S, Face::Normal).iter().enumerate() {
            line(l, x + 16.0, 312.0 + k as f32 * 16.0, SMALL, INK, At::Left);
        }
    }
}

/// The strip of picture above a page: repeated, or once and then drawn out.
enum Strip<'a> {
    Tiled(&'a str),
    Once(&'a str),
}

/// Keeps what is drawn next inside `r`, until told `None`.
pub fn clip(r: Option<Rect>) {
    let k = screen_dpi_scale();
    let r = r.map(|r| ((r.x * k) as i32, (r.y * k) as i32, (r.w * k) as i32, (r.h * k) as i32));
    unsafe { get_internal_gl() }.quad_gl.scissor(r);
}

/// A car of `good` seen from the side (`BitmapCar`).
pub fn car(game: &Game, tex: &mut UiTex, good: usize, x: f32, y: f32) {
    car_in(game, tex, good, false, Rect::new(x, y, 32.0, 16.0));
}

/// The same in a place of its own; an empty car has its own picture (`BitmapCarEmpty`).
pub fn car_in(game: &Game, tex: &mut UiTex, good: usize, empty: bool, to: Rect) {
    let Some(g) = game.world.goods.get(good) else { return };
    let (file, [x, y]) = &g.pictures.cars[usize::from(empty)];
    if let Some(t) = tex.get(file) {
        draw_texture_ex(
            &t,
            to.x,
            to.y,
            WHITE,
            DrawTextureParams { source: Some(Rect::new(*x, *y, 32.0, 16.0)), dest_size: Some(vec2(to.w, to.h)), ..Default::default() },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the original game"]
    fn trains_are_sorted_by_clicks() {
        use smr_game::world::{World, install_dir};
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.players[0].cash = 10_000_000;
        (0..3).for_each(|_| _ = g.buy_train(0, 1, &[0]).unwrap());
        let wait = |g: &mut Game, w: [u32; 3]| {
            (0..3).for_each(|i| g.trains[i].stats = smr_game::train::TrainStats { ticks: 100, wait: vec![w[i]], ..Default::default() })
        };
        wait(&mut g, [20, 60, 40]);
        let mut r = Reports {
            scale: 1.0,
            hits: (0..3).map(|k| (Rect::new(k as f32, 0.0, 1.0, 1.0), Hit::Sort(k))).collect(),
            ..Default::default()
        };
        let press = |r: &mut Reports, k: usize| _ = r.click(vec2(k as f32 + 0.5, 0.5));
        press(&mut r, 2);
        assert_eq!(r.sorted(&g), [1, 2, 0], "the longest wait first");
        press(&mut r, 2);
        assert_eq!(r.sorted(&g), [0, 2, 1], "turned round");
        wait(&mut g, [90, 60, 40]);
        assert_eq!(r.sorted(&g), [0, 2, 1], "the rows stay while the figures change");
        press(&mut r, 2);
        assert_eq!(r.sorted(&g), [0, 1, 2]);
        press(&mut r, 1);
        assert_eq!(r.sort, (1, false), "another button starts with the largest");
        assert_eq!(train_figure(&g, 0, 1), g.train_upkeep(0));
    }

    #[test]
    fn names_beside_a_pie_keep_to_its_picture() {
        // three small shares at the foot of the pie
        let mut tops = [163.0, 164.0, 169.0];
        apart(&mut tops, 30.0, 30.0, 220.0);
        assert_eq!(tops, [160.0, 190.0, 220.0]);
        let mut free = [40.0, 120.0];
        apart(&mut free, 30.0, 30.0, 220.0);
        assert_eq!(free, [40.0, 120.0], "those with room stay");
        let mut many = [200.0; 11];
        apart(&mut many, 30.0, 30.0, 220.0);
        assert!(many[0] > 29.9 && many[10] == 220.0 && many.windows(2).all(|w| w[1] - w[0] > 18.9));
    }
}
