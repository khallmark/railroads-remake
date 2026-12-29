//! The routing screen and the engine picker. The routing screen is the original's
//! down to its sizes, read off its own screens at 1920×1080: the ground seen from above on the
//! left with the stations to click and a callout for every stop, the engine, ten stops, the
//! priority and OK / Cancel on the right. "Change" opens the engines on sale.

use crate::reports::{At, INK, S, car, car_in, clean, clip, put, put_soft, skin, steps, swatch};
use crate::ui::{Face, Fill, nine, said, tile};
use crate::{BuyDialog, Models, money, options, tips, ui};
use macroquad::prelude::*;
use smr_game::economy::CAR_LOAD;
use smr_game::game::Game;
use smr_game::network::Serves;
use smr_game::players::{kilometers, speed};
use smr_game::train::{MAX_STOPS, engine_speed, engine_speed_with};

/// Half the side of the land in the picture of the ground: half way between the map's and the whole
/// terrain's.
pub fn shown(game: &Game) -> f32 {
    game.world.map_half() * 0.85 / 0.7
}

/// What a click on the routing screen hits.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RouteHit {
    /// A station on the map: the next stop.
    Station(usize),
    /// A stop's callout, and its row in the list.
    Stop(usize),
    Row(usize),
    Car(usize),
    Good(usize),
    Wait,
    Clear,
    Delete,
    /// Close the stop's panel.
    Close,
    /// Open or shut the list of priorities; pick one.
    Priority,
    Change,
    Ok,
    Cancel,
    /// Engine picker: previous / next engine, look for one, take it, leave.
    Previous,
    Next,
    Find,
    Select,
    Back,
    /// A place that takes the click and does nothing.
    Nothing,
}

/// The least the right side is given, however narrow the window.
const SIDE_MIN: f32 = 256.0;
const CLASSES: [(&str, u32); 5] =
    [("Mail", 0xff0800), ("Pass.", 0xff8c00), ("F.Freight", 0xfff700), ("Freight", 0x08ff00), ("B.Freight", 0x0010ff)];
/// The list of priorities, in the original's order.
const PRIORITIES: [(&str, u8); 3] = [("Low", 4), ("Normal", 2), ("High", 0)];

/// The map with its frame, a square as high as the window.
fn frame() -> Rect {
    let side = screen_height().min(screen_width() - SIDE_MIN).max(200.0);
    Rect::new(0.0, 0.0, side, side)
}

/// The right side: its left and right edge, and the height of a stop's row.
fn side() -> (f32, f32, f32) {
    let x = frame().w + 7.0;
    let row = ((screen_height() - 284.0) / MAX_STOPS as f32).floor().clamp(24.0, 50.0);
    (x, screen_width().max(x + 100.0), row)
}

fn row_rect(k: usize) -> Rect {
    let (x0, x1, h) = side();
    Rect::new(x0, 113.0 + k as f32 * h, x1 - x0, h)
}

/// The width of a car in a stop's row, twice its height: eight of them and the engine fill the row, but
/// not so large that its lower edge cuts them off, as on a wide screen of the original.
fn car_width(row: Rect) -> f32 {
    ((row.w - 10.0) / 9.0).min(2.0 * (row.h - 28.0)).max(16.0).floor()
}

/// The y of what stands under the stops.
fn below() -> f32 {
    row_rect(MAX_STOPS).y + 20.0
}

fn on_map(game: &Game, p: [f32; 3]) -> Vec2 {
    let r = frame();
    let f = |v: f32| ((v / shown(game) + 1.0) * 0.5).clamp(0.0, 1.0);
    vec2(r.x + f(p[0]) * r.w, r.y + f(-p[1]) * r.h)
}

pub fn station_at(game: &Game, s: usize) -> Vec2 {
    on_map(game, game.net.station_centre(s))
}

/// The radius of a station's dot: a picture of 32 px in a city and of 24 beside an industry
/// (of 1.1; 24 and 16 before).
fn dot(game: &Game, s: usize) -> f32 {
    if matches!(game.net.stations[s].serves, Serves::City(_)) { DOT } else { 12.0 }
}

fn dot_rect(game: &Game, s: usize) -> Rect {
    let (p, r) = (station_at(game, s), dot(game, s));
    Rect::new((p.x - r).round(), (p.y - r).round(), 2.0 * r, 2.0 * r)
}

/// The room around every dot, arrows and all.
const DOT: f32 = 16.0;

/// The arrows around a station that is not on the route yet, clockwise from the top: which of them
/// shows which of the goods it would take (the table of 1.1).
const ARROWS: [&[(usize, usize)]; 8] = [
    &[(0, 0), (2, 0), (4, 0), (6, 0)],
    &[(0, 0), (2, 1), (4, 0), (6, 1)],
    &[(0, 0), (3, 1), (5, 2)],
    &[(0, 0), (2, 1), (4, 2), (6, 3)],
    &[(0, 0), (2, 1), (3, 2), (6, 3), (5, 4)],
    &[(7, 0), (6, 1), (5, 2), (1, 3), (2, 4), (3, 5)],
    &[(7, 0), (6, 1), (5, 2), (1, 3), (2, 4), (3, 5), (4, 6)],
    // the original gives all eight the colour of the first
    &[(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0), (7, 0)],
];

/// The number in the file name of each arrow.
const ARROW_FILES: [u8; 8] = [1, 7, 4, 6, 2, 8, 3, 5];

/// Which stations can be the next stop: the whole route with it has to hold together,
/// platform by platform.
pub fn can_add(game: &Game, d: &BuyDialog) -> impl Fn(usize) -> bool {
    let reach = game.net.reach_after(&d.stops);
    move |s| d.stops.len() < MAX_STOPS && d.stops.last().is_none_or(|&l| l != s && game.net.reaches(&reach, s))
}

/// What the edited stop has to load and how much of it is left: the goods its
/// producers supply less the cars already asked for, then what the train brings from the stop
/// before. An engine for passengers and mail is offered nothing else.
fn goods_at(game: &Game, d: &BuyDialog) -> Vec<(usize, f32)> {
    let Some(&s) = d.stops.get(d.edit) else { return Vec::new() };
    let ps = game.station_producers(s);
    let light = game.world.engines.get(d.engine).is_some_and(|e| e.passengers_and_mail_only);
    let fits = |g: usize| !light || game.world.goods[g].class < 2;
    let count = |stop: usize, g: usize| d.plan[stop].cars.iter().filter(|&&c| c == g).count() as f32;
    let mut v: Vec<(usize, f32)> = (0..game.world.goods.len())
        .filter(|&g| fits(g) && ps.iter().any(|&p| game.producers[p].makes(g)))
        .map(|g| (g, (ps.iter().map(|&p| game.producers[p].available(g)).sum::<f32>() - count(d.edit, g)).max(0.0)))
        .collect();
    let n = d.stops.len();
    let before = (d.edit + n - 1) % n;
    if before != d.edit {
        for &g in &d.plan[before].cars {
            if fits(g) && v.iter().all(|x| x.0 != g) {
                v.push((g, count(before, g)));
            }
        }
    }
    v
}

/// The callout of a stop, wide enough for its name and cars.
fn callout_size(game: &Game, d: &BuyDialog, k: usize) -> Vec2 {
    let name = 35.0 + said(&game.station_label(d.stops[k]), 10.0, Face::Normal).ceil();
    vec2(name.max(18.0 + 32.0 * d.plan[k].cars.len().max(1) as f32), 45.0)
}

/// Where a box stands beside its dot: the corner, 0 up and left of it, 1 up right, 2 down left,
/// 3 down right, and how far it is moved out of the way of others.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    corner: usize,
    shift: f32,
}

impl Spot {
    /// The box of the size `s` a pixel from the dot `o`.
    fn beside(self, o: Rect, s: Vec2) -> Rect {
        let far = self.shift + 1.0;
        let x = if self.corner % 2 == 0 { o.x - far - s.x } else { o.x + o.w + far };
        let y = if self.corner < 2 { o.y - far - s.y } else { o.y + o.h + far };
        Rect::new(x, y, s.x, s.y)
    }

    /// The first corner of `order` in which such a box is on the map and touches nothing of `taken`.
    /// With none free, the corner from which the smallest step clears what is in the way is taken
    /// with that step, until the box is free.
    fn find(o: Rect, s: Vec2, order: [usize; 4], taken: &[Rect]) -> Option<Self> {
        let map = frame();
        enum Way {
            Free,
            Edge,
            Of(Rect),
        }
        let look = |at: Self| {
            let b = at.beside(o, s);
            if b.x < map.x || b.y < map.y || b.x + b.w > map.x + map.w || b.y + b.h > map.y + map.h {
                return Way::Edge;
            }
            let touches = |t: &&Rect| b.x <= t.x + t.w && t.x <= b.x + b.w && b.y <= t.y + t.h && t.y <= b.y + b.h;
            taken.iter().find(touches).map_or(Way::Free, |t| Way::Of(*t))
        };
        let mut way = [Way::Edge, Way::Edge, Way::Edge, Way::Edge];
        for corner in order {
            let at = Self { corner, shift: 0.0 };
            way[corner] = look(at);
            if let Way::Free = way[corner] {
                return Some(at);
            }
        }
        for _ in 0..1000 {
            let step = |c: usize| {
                let Way::Of(t) = way[c] else { return None };
                let x = if c % 2 == 0 { o.x - t.x } else { t.x + t.w - o.x - o.w };
                let y = if c < 2 { o.y - t.y } else { t.y + t.h - o.y - o.h };
                Some((x.min(y), c))
            };
            let (shift, corner) = (0..4).filter_map(step).min_by(|a, b| a.0.total_cmp(&b.0))?;
            let at = Self { corner, shift };
            way[corner] = look(at);
            if let Way::Free = way[corner] {
                return Some(at);
            }
        }
        None
    }
}

/// The stops at one station stand in one column: the stations of the route with their stops,
/// without the stop `but`.
fn columns(d: &BuyDialog, but: Option<usize>) -> Vec<(usize, Vec<usize>)> {
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    for (k, &s) in d.stops.iter().enumerate().filter(|x| Some(x.0) != but) {
        match out.iter_mut().find(|c| c.0 == s) {
            Some(c) => c.1.push(k),
            None => out.push((s, vec![k])),
        }
    }
    out
}

fn column_size(game: &Game, d: &BuyDialog, stops: &[usize]) -> Vec2 {
    stops.iter().map(|&k| callout_size(game, d, k)).fold(Vec2::ZERO, |a, b| vec2(a.x.max(b.x), a.y + b.y))
}

/// Finds every callout its place beside its dot, in the corner away from the other dots of the route
/// first. The original does so when the screen opens, a stop is added
/// or a panel is closed. The callout of the stop `open`, whose panel stands beside the dot,
/// keeps its place, and nothing makes room for the panel.
pub fn arrange(game: &Game, d: &mut BuyDialog, open: Option<usize>) {
    d.spots = arranged(game, d, open);
}

fn arranged(game: &Game, d: &BuyDialog, open: Option<usize>) -> Vec<Spot> {
    let mut spots = d.spots.clone();
    spots.resize(d.stops.len(), Spot { corner: 3, shift: 0.0 });
    let columns = columns(d, open);
    let dots: Vec<Rect> = columns.iter().map(|c| c.0).chain(open.map(|k| d.stops[k])).map(|s| dot_rect(game, s)).collect();
    let half = dots.len() / 2;
    let rank = |i: usize, f: fn(&Rect) -> f32| (0..dots.len()).filter(|&j| (f(&dots[j]), j) < (f(&dots[i]), i)).count();
    let own = (0..game.net.stations.len()).filter(|&s| game.net.stations[s].owner == 0);
    let mut taken: Vec<Rect> = own.map(|s| dot_rect(game, s)).collect();
    for (i, (_, stops)) in columns.iter().enumerate() {
        let (x, y) = (rank(i, |r| r.x), rank(i, |r| r.y));
        let flat = y.abs_diff(half) < x.abs_diff(half);
        let order = match (y < half, x < half, flat) {
            (true, false, true) => [1, 3, 0, 2],
            (true, false, false) => [1, 0, 3, 2],
            (true, true, true) => [0, 2, 1, 3],
            (true, true, false) => [0, 1, 2, 3],
            (false, false, true) => [3, 1, 2, 0],
            (false, false, false) => [3, 2, 1, 0],
            (false, true, true) => [2, 0, 3, 1],
            (false, true, false) => [2, 3, 0, 1],
        };
        let size = column_size(game, d, stops);
        let at = Spot::find(dots[i], size, order, &taken).unwrap_or(Spot { corner: order[0], shift: 0.0 });
        taken.push(at.beside(dots[i], size));
        for &k in stops {
            spots[k] = at;
        }
    }
    spots
}

/// The callout of a stop whose panel gives way to that of another stop, which stands beside the
/// list.
pub fn step_aside(game: &Game, d: &mut BuyDialog, k: usize) {
    let (o, size) = (dot_rect(game, d.stops[k]), callout_size(game, d, k));
    let mut spots = placed(game, d);
    spots[k] = Spot::find(o, size, PANEL_CORNERS, &[]).unwrap_or(spots[k]);
    d.spots = spots;
}

/// The corners a panel is tried in.
const PANEL_CORNERS: [usize; 4] = [2, 3, 0, 1];

fn placed(game: &Game, d: &BuyDialog) -> Vec<Spot> {
    if d.spots.len() == d.stops.len() { d.spots.clone() } else { arranged(game, d, None) }
}

/// `r` moved onto the map.
fn onto_map(r: Rect) -> Rect {
    let map = frame();
    Rect::new(r.x.min(map.x + map.w - r.w).max(map.x), r.y.min(map.y + map.h - r.h).max(map.y), r.w, r.h)
}

/// A stop's callout on the map.
struct Callout {
    stop: usize,
    r: Rect,
    /// The arrow to its station: the corner of its [`Spot`], on the callout next to the dot.
    arrow: Option<usize>,
}

/// The small callouts. The one of the open stop hides behind its panel, but not when the panel
/// stands beside the list.
fn callouts(game: &Game, d: &BuyDialog) -> Vec<Callout> {
    let spots = placed(game, d);
    let mut out = Vec::new();
    for (s, stops) in columns(d, (d.popup && !d.beside).then_some(d.edit)) {
        let spot = spots[stops[0]];
        let r = onto_map(spot.beside(dot_rect(game, s), column_size(game, d, &stops)));
        let (mut y, n) = (r.y, stops.len());
        for (i, k) in stops.into_iter().enumerate() {
            let z = callout_size(game, d, k);
            let near = if spot.corner < 2 { i + 1 == n } else { i == 0 };
            out.push(Callout { stop: k, r: Rect::new(r.x, y, z.x, z.y), arrow: near.then_some(spot.corner) });
            y += z.y;
        }
    }
    out
}

/// The open stop's panel: 334 wide with three goods in a row.
fn panel_size(game: &Game, d: &BuyDialog) -> Vec2 {
    let n = goods_at(game, d).len();
    let name = 63.0 + said(&game.station_label(d.stops[d.edit]), 22.0, Face::Normal).ceil();
    let wide = 118.0 + 72.0 * n.min(3) as f32;
    vec2(314f32.max(wide).max(name), 320.0)
}

/// Where the panel `c` shows the goods to add: two rows of three, more of them roll.
fn goods_room(c: Rect) -> Rect {
    Rect::new(c.x + 23.0, c.y + 124.0, c.w - 46.0, 122.0)
}

/// The button of the good number `i` there, with `gone` pixels rolled away.
fn good_place(c: Rect, i: usize, gone: usize) -> Rect {
    Rect::new(c.x + 66.0 + (i % 3) as f32 * 72.0, c.y + 127.0 + (i / 3) as f32 * 64.0 - gone as f32, 58.0, 50.0)
}

/// Pixels rolled away of the open stop's goods.
fn goods_gone(d: &BuyDialog) -> usize {
    let (stop, gone) = d.rolled.get();
    if stop == d.edit { gone } else { 0 }
}

/// Where it stands: beside its dot, or, opened from the list, at the edge of the map next to its
/// row.
fn panel_rect(game: &Game, d: &BuyDialog) -> Option<Rect> {
    let &s = d.stops.get(d.edit).filter(|_| d.popup)?;
    let (map, size) = (frame(), panel_size(game, d));
    if d.beside {
        let row = row_rect(d.edit);
        let y = if row.y + size.y > map.h { row.y + row.h - size.y } else { row.y };
        return Some(onto_map(Rect::new(map.x + map.w - size.x, y, size.x, size.y)));
    }
    let o = dot_rect(game, s);
    let at = Spot::find(o, size, PANEL_CORNERS, &[]).unwrap_or(Spot { corner: PANEL_CORNERS[0], shift: 0.0 });
    Some(onto_map(at.beside(o, size)))
}

/// The clickable places of the open stop's panel `c`.
fn panel_hits(game: &Game, d: &BuyDialog, c: Rect) -> Vec<(Rect, RouteHit)> {
    let low = c.y + c.h - 64.0;
    let mut v: Vec<(Rect, RouteHit)> = (0..d.plan[d.edit].cars.len())
        .map(|i| (Rect::new(c.x + 45.0 + i as f32 * 32.0, c.y + 56.0, 32.0, 16.0), RouteHit::Car(i)))
        .collect();
    let (room, gone) = (goods_room(c), goods_gone(d));
    v.extend(
        goods_at(game, d)
            .into_iter()
            .enumerate()
            .filter_map(|(i, (g, _))| Some((good_place(c, i, gone).intersect(room)?, RouteHit::Good(g)))),
    );
    let right = c.x + c.w - 16.0;
    v.push((ui::push_before(right, c.y + 75.0, "Clear"), RouteHit::Clear));
    v.push((Rect::new(c.x + 13.0, low, 34.0 + said(WAIT, S, Face::Normal), 30.0), RouteHit::Wait));
    v.push((Rect::new(c.x + 16.0, low + 33.0, ui::push_width("Delete") - 6.0, 18.0), RouteHit::Delete));
    v.push((ui::push_before(right, low + 33.0, "Close"), RouteHit::Close));
    v.push((c, RouteHit::Nothing));
    v
}

const WAIT: &str = "Wait Until Full";

fn combo_rect() -> Rect {
    let (x0, x1, _) = side();
    let x = (x0 + 8.0 + said(PRIORITY, S, Face::Normal)).round();
    Rect::new(x, below() + 3.0, x1 - 8.0 - x, 25.0)
}

const PRIORITY: &str = "Priority:";

fn route_hits(game: &Game, d: &BuyDialog) -> Vec<(Rect, RouteHit)> {
    if d.picking.is_some() {
        return picker_hits(game, d);
    }
    let mut v = Vec::new();
    let c = combo_rect();
    // the open panel lies over the other callouts
    if let Some(r) = panel_rect(game, d) {
        v.extend(panel_hits(game, d, r));
    }
    v.extend(callouts(game, d).into_iter().map(|b| (b.r, RouteHit::Stop(b.stop))));
    v.extend((0..game.net.stations.len()).filter(|&s| game.net.stations[s].owner == 0).map(|s| (dot_rect(game, s), RouteHit::Station(s))));
    let (_, x1, _) = side();
    v.push((ui::push_before(x1 - 18.0, 77.0, "Change"), RouteHit::Change));
    v.extend((0..d.stops.len()).map(|k| (row_rect(k), RouteHit::Row(k))));
    v.push((c, RouteHit::Priority));
    let y = below() + 120.0;
    let cancel = ui::push_before(x1 - 13.0, y, "Cancel");
    v.push((ui::push_before(cancel.x - 14.0, y, "OK"), RouteHit::Ok));
    v.push((cancel, RouteHit::Cancel));
    v
}

pub fn route_hit(game: &Game, d: &BuyDialog, mouse: Vec2) -> Option<RouteHit> {
    hit_at(game, d, mouse).map(|(_, h)| h)
}

fn hit_at(game: &Game, d: &BuyDialog, mouse: Vec2) -> Option<(Rect, RouteHit)> {
    route_hits(game, d).into_iter().find(|(r, _)| r.contains(mouse))
}

/// White letters with a dark shadow (the theme's Size2), middle line at `y`.
fn pale(s: &str, x: f32, y: f32, face: Face, at: At) {
    put_soft(s, x, y, face, WHITE, at);
}

/// Is stop `k` what the mouse points at? Its dot always counts, its row and callout only
/// while no panel is open.
fn lit(d: &BuyDialog, hover: Option<RouteHit>, k: usize) -> bool {
    match hover {
        Some(RouteHit::Station(s)) => d.stops[k] == s,
        Some(RouteHit::Row(j) | RouteHit::Stop(j)) => j == k && !d.popup,
        _ => false,
    }
}

/// The line a train would follow round the stops, on the ground; None for a leg with no track.
fn legs(game: &Game, stops: &[usize]) -> Vec<Option<Vec<Vec2>>> {
    let n = stops.len();
    if n < 2 {
        return Vec::new();
    }
    (0..n)
        .map(|k| {
            let (a, b) = (stops[k], stops[(k + 1) % n]);
            if a == b {
                return Some(Vec::new());
            }
            let mut pts = Vec::new();
            for (p, forward) in game.net.route(a, b)? {
                let mut line = game.net.pieces[p].curve.polyline(24);
                if !forward {
                    line.reverse();
                }
                pts.extend(line.into_iter().map(|p| vec2(p[0], p[1])));
            }
            Some(pts)
        })
        .collect()
}

/// A picture of the interface at `k` of its size, its middle at `p`.
fn stamp(t: &Texture2D, p: Vec2, w: f32, h: f32) {
    draw_texture_ex(
        t,
        (p.x - w * 0.5).round(),
        (p.y - h * 0.5).round(),
        WHITE,
        DrawTextureParams { dest_size: Some(vec2(w, h)), ..Default::default() },
    );
}

fn draw_map(game: &Game, d: &BuyDialog, tex: &mut ui::UiTex, map: Option<&Texture2D>) {
    let r = frame();
    if let Some(t) = tex.tga("routing/mapbackground.tga") {
        tile(&t, Rect::new(0.0, 0.0, t.width(), t.height()), Rect::new(0.0, 0.0, frame().w, screen_height()), WHITE);
    }
    if let Some(t) = map {
        draw_texture_ex(
            t,
            r.x,
            r.y,
            WHITE,
            DrawTextureParams { dest_size: Some(vec2(r.w, r.h)), flip_y: !cfg!(target_vendor = "apple"), ..Default::default() },
        );
    }
    // the track is part of the picture of the ground; without one it is drawn here
    if map.is_none() {
        for piece in &game.net.pieces {
            let line: Vec<Vec2> = piece.curve.polyline(16).into_iter().map(|p| on_map(game, p)).collect();
            for w in line.windows(2) {
                draw_line(w[0].x, w[0].y, w[1].x, w[1].y, 2.0, Color::from_rgba(95, 95, 110, 255));
            }
        }
    }
    // what the route picks up and nobody on it takes
    let left = game.undelivered(&d.stops, &d.plan);
    let can_add = can_add(game, d);
    for s in (0..game.net.stations.len()).filter(|&s| game.net.stations[s].owner == 0) {
        let (p, at) = (station_at(game, s), dot_rect(game, s));
        let size = at.w;
        let (col, old) = if d.popup && d.stops.get(d.edit) == Some(&s) {
            (3, "depot_selected_foreground.tga")
        } else if d.stops.contains(&s) {
            (0, "depot_onroute_foreground.tga")
        } else if can_add(s) {
            (1, "depot_foreground.tga")
        } else {
            (2, "depot_inaccessible_foreground.tga")
        };
        let Some(t) = tex.tga(if size > 24.0 { "routing/CityDotLG_Atlas.tga" } else { "routing/CityDotSM_Atlas.tga" }) else {
            // without the files of 1.1
            for t in ["depot_background.tga", old].map(|name| tex.get(name)).into_iter().flatten() {
                stamp(&t, p, size * 0.75, size * 0.75);
            }
            continue;
        };
        let from = Rect::new(col as f32 * size, 0.0, size, size);
        draw_texture_ex(&t, at.x, at.y, WHITE, DrawTextureParams { source: Some(from), ..Default::default() });
        if col != 1 {
            continue;
        }
        let ps = game.station_producers(s);
        let wanted: Vec<usize> = left.iter().copied().filter(|&g| ps.iter().any(|&k| game.producers[k].accepts(g))).collect();
        for &(way, k) in wanted.len().checked_sub(1).and_then(|n| ARROWS.get(n)).copied().unwrap_or_default() {
            let [r, g, b] = game.world.goods[wanted[k]].color;
            for (kind, tint) in [("ol", WHITE), ("il", Color::from_rgba(r, g, b, 255))] {
                if let Some(t) = tex.get(&format!("res0{}_{kind}.tga", ARROW_FILES[way])) {
                    draw_texture(&t, (p.x - DOT).round(), (p.y - DOT).round(), tint);
                }
            }
        }
    }
    // the planned train runs round its route at the empty engine's speed
    let legs = legs(game, &d.stops);
    if let (false, Some(way), Some(e)) = (legs.is_empty(), legs.into_iter().collect::<Option<Vec<_>>>(), game.world.engines.get(d.engine)) {
        let way = way.concat();
        let long: f32 = way.windows(2).map(|w| w[0].distance(w[1])).sum();
        let mut left = (get_time() * 1000.0 * engine_speed(e, 0, 0.0) as f64 * 0.02 % long.max(1.0) as f64) as f32;
        for w in way.windows(2) {
            let len = w[0].distance(w[1]);
            if left <= len && len > 0.0 {
                let p = w[0].lerp(w[1], left / len);
                if let Some(t) = tex.get("TrainIcon.tga") {
                    stamp(&t, on_map(game, [p.x, p.y, 0.0]), 20.0, 10.0);
                }
                break;
            }
            left -= len;
        }
    }
}

fn engine_icon(tex: &mut ui::UiTex, x: f32, y: f32, w: f32) {
    if let Some(t) = tex.get("TrainIcon.tga") {
        draw_texture_ex(&t, x, y, WHITE, DrawTextureParams { dest_size: Some(vec2(w, w * 0.5)), ..Default::default() });
    }
}

/// The white arrow in the corner next to the station.
fn arrow(tex: &mut ui::UiTex, c: &Callout) {
    let Some(corner) = c.arrow else { return };
    let Some(t) = tex.get("INT_routing.tga") else { return };
    // a callout up and left of its dot points down and right
    let (k, x, y) = match corner {
        0 => (3.0, c.r.x + c.r.w - 14.0, c.r.y + c.r.h - 15.0),
        1 => (2.0, c.r.x, c.r.y + c.r.h - 15.0),
        2 => (1.0, c.r.x + c.r.w - 14.0, c.r.y),
        _ => (0.0, c.r.x, c.r.y),
    };
    draw_texture_ex(
        &t,
        x,
        y,
        WHITE,
        DrawTextureParams {
            source: Some(Rect::new(148.0 + 16.0 * k, 0.0, 14.0, 15.0)),
            dest_size: Some(vec2(14.0, 15.0)),
            ..Default::default()
        },
    );
}

/// A stop's small callout: number, station and cars, brighter when it is pointed at.
fn draw_callout(game: &Game, d: &BuyDialog, tex: &mut ui::UiTex, c: &Callout, bright: bool) {
    if let Some(t) = tex.tga("routing/stops/routecallout_full.tga") {
        let h = t.height() / 2.0;
        nine(&t, Rect::new(0.0, if bright { 0.0 } else { h }, t.width(), h), c.r, [25.0, 24.0, 11.0, 11.0], Fill::Tiles, WHITE);
    }
    let n = (c.stop + 1).to_string();
    ui::dropped(&n, ui::middle(&n, S, Face::Bold, c.r.x + 7.0, 15.0), c.r.y + 17.0, S, Face::Bold, INK, WHITE);
    ui::dropped(&game.station_label(d.stops[c.stop]), c.r.x + 27.0, c.r.y + 15.0, 10.0, Face::Normal, INK, WHITE);
    let cars = &d.plan[c.stop].cars;
    if cars.is_empty() {
        engine_icon(tex, c.r.x + 9.0, c.r.y + 23.0, 32.0);
    }
    for (i, &g) in cars.iter().enumerate() {
        car(game, tex, g, c.r.x + 9.0 + i as f32 * 32.0, c.r.y + 23.0);
    }
    arrow(tex, c);
}

/// The open stop's panel.
fn draw_stop(game: &Game, d: &BuyDialog, tex: &mut ui::UiTex, metric: bool, c: Rect, mouse: Vec2) {
    if let Some(t) = tex.tga("routing/stops/routecallout_fullLG.tga") {
        let h = t.height() / 2.0;
        nine(&t, Rect::new(0.0, 0.0, t.width(), h), c, [48.0, 47.0, 11.0, 11.0], Fill::Tiles, WHITE);
    }
    let n = (d.edit + 1).to_string();
    ui::dropped(&n, ui::middle(&n, 32.0, Face::Normal, c.x + 8.0, 36.0), c.y + 36.0, 32.0, Face::Normal, INK, WHITE);
    ui::dropped(&game.station_label(d.stops[d.edit]), c.x + 54.0, c.y + 33.0, 22.0, Face::Normal, INK, WHITE);
    engine_icon(tex, c.x + 13.0, c.y + 56.0, 32.0);
    let cars = &d.plan[d.edit].cars;
    for i in 0..8 {
        let x = c.x + 45.0 + i as f32 * 32.0;
        match cars.get(i) {
            Some(&g) => car(game, tex, g, x, c.y + 56.0),
            None => {
                if let Some(t) = tex.get("emptyslot.dds") {
                    draw_texture_ex(
                        &t,
                        x,
                        c.y + 56.0,
                        WHITE,
                        DrawTextureParams { dest_size: Some(vec2(32.0, 16.0)), ..Default::default() },
                    );
                }
            }
        }
    }
    // the speed with every car full, on the flat: a new engine is as in the shop,
    // one that stays has its age and its owner's patents
    if let Some(e) = game.world.engines.get(d.engine) {
        let load = cars.iter().map(|&g| CAR_LOAD[(game.world.goods[g].class as usize).min(4)]).sum();
        let stays = d.train.and_then(|i| game.trains.get(i)).filter(|t| t.engine.name == e.name);
        let (age, power) = stays.map_or((0, 1.0), |t| (t.counter, game.patent_mod(t.owner, smr_game::events::LOCO_POWER)));
        let text = format!("Max speed: {}", speed(engine_speed_with(e, age, load, 0.0, power), metric));
        ui::bright(&text, c.x + 14.0, c.y + 88.0);
    }
    clean(tex, Rect::new(c.x + 13.0, c.y + 96.0, c.w - 26.0, c.h - 160.0));
    let mid = |s: &str| ui::middle(s, S, Face::Normal, c.x, c.w);
    let head = "Add Cars to Train";
    ui::dropped(head, mid(head), c.y + 120.0, S, Face::Normal, INK, WHITE);
    let goods = goods_at(game, d);
    if goods.is_empty() {
        let none = "No goods supplied here";
        ui::soft(none, mid(none), c.y + 137.0, Face::Normal, INK, WHITE);
    }
    let high = (goods.len().div_ceil(3) * 64) as f32 - 8.0;
    let (gone, room) = ui::rolling(tex, goods_room(c), high, false, goods_gone(d), mouse);
    d.rolled.set((d.edit, gone));
    clip(Some(room));
    let on = if room.contains(mouse) { mouse } else { Vec2::NEG_ONE };
    for (i, &(g, left)) in goods.iter().enumerate() {
        let r = good_place(c, i, gone);
        if !r.overlaps(&room) {
            continue;
        }
        ui::button_if(r, "", true, on);
        car_in(game, tex, g, left <= 0.0, Rect::new(r.x + 13.0, r.y + 5.0, 32.0, 16.0));
        let n = format!("{left:.2}");
        ui::dropped(&n, ui::middle(&n, S, Face::Normal, r.x, r.w), r.y + 41.0, S, Face::Normal, INK, WHITE);
    }
    clip(None);
    for (r, h) in panel_hits(game, d, c) {
        match h {
            RouteHit::Clear => ui::button_if(r, "Clear", !cars.is_empty(), mouse),
            RouteHit::Delete => ui::button(r, "Delete", mouse),
            RouteHit::Close => ui::button(r, "Close", mouse),
            RouteHit::Wait => ui::check(tex, r, WAIT, d.plan[d.edit].wait_full, mouse),
            _ => {}
        }
    }
}

/// The station under the mouse, at the lower right corner of its dot:
/// its name, the goods it supplies with how much waits, takes and turns into others.
fn draw_place_info(game: &Game, tex: &mut ui::UiTex, mouse: Vec2) {
    const TEXT: f32 = 16.0;
    let Some(s) =
        (0..game.net.stations.len()).find(|&s| game.net.stations[s].owner == 0 && station_at(game, s).distance(mouse) < dot(game, s))
    else {
        return;
    };
    let g = crate::slide::goods_among(game, &game.station_producers(s));
    let name = game.station_label(s);
    // the original says so of a station the route cannot go on to as well
    let head = "Click to add depot to route";
    let waits: Vec<(usize, String)> = g.supplies.iter().map(|&(k, n)| (k, format!("{n:.2}"))).collect();
    let arrow = ui::caps_width("->", TEXT) + 4.0;
    let rows = [
        ("Supplies", waits.iter().map(|w| ui::caps_width(&w.1, TEXT) + 38.0).sum::<f32>()),
        ("Demands", g.demands.len() as f32 * 34.0),
        ("Converts", g.converts.len() as f32 * (arrow + 70.0)),
    ];
    let wide = rows.iter().map(|r| r.1).fold(ui::caps_width(head, 12.0).max(ui::caps_width(&name, TEXT) + 36.0), f32::max);
    // (a place of a player's map may trade in more goods than there is room for)
    let wide = wide.min(screen_width() - 60.0);
    let (w, h) = ((wide + 28.0).ceil(), 74.0 + rows.iter().filter(|r| r.1 > 0.0).count() as f32 * 34.0);
    let (at, half) = (station_at(game, s), dot(game, s));
    let beside = |at: f32, size: f32, end: f32| if at + half + size > end && at - half >= size { at - half - size } else { at + half };
    let b =
        Rect::new(beside(at.x, w, screen_width()).round().clamp(0.0, screen_width() - w), beside(at.y, h, screen_height()).round(), w, h);
    skin(tex, "routing/route_MouseOver_boxBLK.tga", b, [12.0, 33.0, 12.0, 12.0], Fill::Stretch, WHITE);
    let x = b.x + 14.0;
    ui::caps(head, x, b.y + 23.0, 12.0, WHITE);
    // a good of its own, or the city's sign
    match g.supplies[..] {
        [(only, _)] if g.demands.is_empty() && g.converts.is_empty() => {
            ui::good_icon(&game.world.goods[only], x, b.y + 30.0, 32.0);
        }
        _ => {
            if let Some(t) = tex.tga("GoodIcons/icon_city_32.tga") {
                draw_texture(&t, x, b.y + 30.0, WHITE);
            }
        }
    }
    ui::caps(&name, x + 36.0, b.y + 44.0, TEXT, WHITE);
    let mut y = b.y + 62.0;
    clip(Some(b));
    for (label, _) in rows.iter().filter(|r| r.1 > 0.0) {
        ui::caps(label, x, y + 12.0, 12.0, WHITE);
        let mut x = x;
        let word = |t: &str, x: &mut f32| {
            ui::caps(t, *x, y + 28.0, TEXT, WHITE);
            *x += ui::caps_width(t, TEXT) + 2.0;
        };
        match *label {
            "Supplies" => {
                for (k, n) in &waits {
                    word(n, &mut x);
                    car(game, tex, *k, x, y + 15.0);
                    x += 36.0;
                }
            }
            "Demands" => {
                for (i, &k) in g.demands.iter().enumerate() {
                    car(game, tex, k, x + i as f32 * 34.0, y + 15.0);
                }
            }
            _ => {
                for &(from, to) in &g.converts {
                    car(game, tex, from, x, y + 15.0);
                    x += 34.0;
                    word("->", &mut x);
                    car(game, tex, to, x, y + 15.0);
                    x += 38.0;
                }
            }
        }
        y += 34.0;
    }
    clip(None);
}

/// The right side of the screen: engine, stops, priority, what to do next.
fn draw_side(game: &Game, d: &BuyDialog, tex: &mut ui::UiTex, hover: Option<RouteHit>, mouse: Vec2) {
    let (x0, x1, _) = side();
    let (w, sh) = (x1 - x0, screen_height());
    skin(
        tex,
        "routing/gutterbackground.tga",
        Rect::new(frame().w, 0.0, screen_width() - frame().w, sh),
        [20.0, 17.0, 17.0, 16.0],
        Fill::Tiles,
        WHITE,
    );
    // two empty lines under all, the cost and the profit once
    draw_rectangle(frame().w, sh - 80.0, screen_width() - frame().w, 40.0, Color::from_rgba(43, 43, 25, 64));
    let e = &game.world.engines[d.engine];
    if let Some(t) = e.icon.as_deref().and_then(|n| tex.get(n)) {
        let at = Rect::new(x0 + (w * 0.5).floor() - 127.0, 13.0, 256.0, 90.0);
        clip(Some(Rect::new(x0 + 2.0, at.y, w - 4.0, at.h)));
        draw_texture_ex(
            &t,
            at.x,
            at.y,
            WHITE,
            DrawTextureParams {
                source: Some(Rect::new(0.0, 0.0, t.width(), t.width() * at.h / at.w)),
                dest_size: Some(vec2(at.w, at.h)),
                ..Default::default()
            },
        );
        clip(None);
    }
    skin(tex, "routing/enginebackground.tga", Rect::new(x0, 13.0, w, 100.0), [7.0, 10.0, 10.0, 10.0], Fill::Rim, WHITE);
    let price = money(game.train_price(e));
    ui::bright(&price, (x1 - 17.0 - said(&price, S, Face::Bold)).round(), 69.0);
    skin(tex, "routing/enginepanel.tga", Rect::new(x0, 0.0, w, 27.0), [21.0, 0.0, 21.0, 0.0], Fill::Tiles, WHITE);
    let name = e.model_name();
    ui::soft(&name, ui::middle(&name, S, Face::Bold, x0 + 20.0, w - 40.0), 13.0, Face::Bold, INK, WHITE);
    for k in 0..MAX_STOPS {
        let b = row_rect(k);
        let here = k < d.stops.len();
        let look = if k == d.edit && here && d.popup {
            "routing/routelistentrybackgroundselected.tga"
        } else if here && lit(d, hover, k) {
            "routing/routelistentrybackgroundhighlight.tga"
        } else {
            "routing/routelistentrybackground.tga"
        };
        skin(tex, look, b, [14.0, 11.0, 11.0, 10.0], Fill::Stretch, WHITE);
        let Some(&s) = d.stops.get(k) else {
            ui::soft(&format!("{}.", k + 1), b.x + 11.0, b.y + 19.0, Face::Bold, INK, WHITE);
            continue;
        };
        ui::bright(&format!("{}. {}", k + 1, game.station_label(s)), b.x + 11.0, b.y + 19.0);
        let unit = car_width(b);
        clip(Some(Rect::new(b.x, b.y, b.w, b.h - 2.0)));
        engine_icon(tex, b.x + 10.0, b.y + 24.0, unit);
        for (i, &g) in d.plan[k].cars.iter().enumerate() {
            car_in(game, tex, g, false, Rect::new(b.x + 10.0 + unit * (1.0 + i as f32), b.y + 24.0, unit, (unit * 0.5).floor()));
        }
        clip(None);
    }
    let y = below();
    let c = combo_rect();
    ui::dropped(PRIORITY, x0 + 5.0, y + 19.0, S, Face::Normal, INK, WHITE);
    skin(tex, "routing/feedback.tga", Rect::new(x0, y + 31.0, w, 76.0), [11.0, 8.0, 11.0, 9.0], Fill::Stretch, WHITE);
    let (text, fine) = feedback(game, d, mouse);
    let face = if fine { Face::Normal } else { Face::Italic };
    let lines = crate::reports::wrap(&text, w - 16.0, S, face);
    for (i, l) in lines.iter().enumerate() {
        ui::dropped(l, x0 + 8.0, y + 73.0 + i as f32 * 16.0 - ((lines.len() - 1) * 8) as f32, S, face, INK, WHITE);
    }
    ui::thin_frame(tex, Rect::new(x0, y + 107.0, w, 44.0));
    ui::combo(tex, c, PRIORITIES[priority_row(d)].0, d.listing.state(c, mouse));
}

/// This frame's click and keys for the list of priorities; true: they were its own.
pub fn choose_priority(d: &mut BuyDialog, mouse: Vec2) -> bool {
    let was_down = d.listing.holds(combo_rect(), PRIORITIES.len(), mouse);
    if let Some(k) = d.listing.update(combo_rect(), PRIORITIES.len(), priority_row(d), mouse) {
        d.priority = PRIORITIES[k].1;
    }
    was_down
}

/// The row of the train's priority in their list.
fn priority_row(d: &BuyDialog) -> usize {
    PRIORITIES.iter().position(|p| p.1 == d.priority).unwrap_or(if d.priority < 2 { 2 } else { 0 })
}

/// What the box above OK says, and whether all is well.
fn feedback(game: &Game, d: &BuyDialog, mouse: Vec2) -> (String, bool) {
    let over =
        (0..game.net.stations.len()).find(|&s| game.net.stations[s].owner == 0 && station_at(game, s).distance(mouse) < dot(game, s));
    if over.is_some() && d.stops.last() == over.as_ref() {
        return ("This depot is already the last one in your stop list.".into(), false);
    }
    if d.stops.len() < 2 {
        return ("A route must have at least 2 stops.".into(), false);
    }
    let n = d.stops.len();
    if let Some(k) = (0..n).find(|&k| d.stops[k] != d.stops[(k + 1) % n] && game.net.route(d.stops[k], d.stops[(k + 1) % n]).is_none()) {
        return (format!("There is no track from stop {} to stop {}.", k + 1, (k + 1) % n + 1), false);
    }
    if d.plan.iter().all(|p| p.cars.is_empty()) {
        return ("No cars attached during the route.".into(), false);
    }
    ("Press OK to confirm route.".into(), true)
}

/// The routing screen, or the engine picker over it. `map`: the picture of the ground, and
/// whether its rows run upwards.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    game: &Game,
    d: &BuyDialog,
    mouse: Vec2,
    tex: &mut ui::UiTex,
    opts: &options::Options,
    map: Option<&Texture2D>,
    models: Option<&mut Models>,
) {
    if let Some(e) = d.picking {
        draw_picker(game, d, e, tex, opts, models, mouse);
        return;
    }
    let hit = hit_at(game, d, mouse);
    let hover = hit.map(|(_, h)| h);
    draw_map(game, d, tex, map);
    for b in &callouts(game, d) {
        draw_callout(game, d, tex, b, d.popup && b.stop == d.edit || lit(d, hover, b.stop));
    }
    skin(tex, "routing/mapwindow.tga", frame(), [96.0; 4], Fill::Rim, WHITE);
    if let Some(r) = panel_rect(game, d) {
        draw_stop(game, d, tex, opts.metric, r, mouse);
    }
    draw_side(game, d, tex, hover, mouse);
    for (r, h) in route_hits(game, d) {
        if h != RouteHit::Nothing {
            crate::monkey::spot(r);
        }
        match h {
            RouteHit::Change => ui::button(r, "Change", mouse),
            RouteHit::Ok => ui::button_if(r, "OK", d.stops.len() > 1, mouse),
            RouteHit::Cancel => ui::button(r, "Cancel", mouse),
            _ => {}
        }
    }
    let mut list = d.listing;
    list.draw(tex, combo_rect(), &PRIORITIES.map(|p| p.0), mouse);
    let name = |g: usize| game.world.goods[g].name.as_str();
    match hit {
        Some((r, RouteHit::Good(g))) => tips::over(r, mouse, tips::add_car(name(g))),
        Some((r, RouteHit::Car(i))) => tips::over(r, mouse, tips::remove_car(name(d.plan[d.edit].cars[i]))),
        Some((_, RouteHit::Station(_))) | None => draw_place_info(game, tex, mouse),
        _ => {}
    }
}

/// The engine picker's panel: from 500/768 down the window, 604/1024 by 250/768 of it.
fn stat_rect() -> Rect {
    let (w, h) = (screen_width(), screen_height());
    let tall = (h * 250.0 / 768.0).floor().max(230.0);
    Rect::new(0.0, (h * 500.0 / 768.0).floor().min(h - tall), (w * 604.0 / 1024.0).floor().max(560.0), tall)
}

/// Can engine `e` pull what the route's stops load? One for passengers and mail
/// can not take a train with freight.
pub fn can_pull(game: &Game, d: &BuyDialog, e: usize) -> bool {
    !game.world.engines[e].passengers_and_mail_only || d.plan.iter().flat_map(|p| &p.cars).all(|&g| game.world.goods[g].class < 2)
}

fn picker_hits(game: &Game, d: &BuyDialog) -> Vec<(Rect, RouteHit)> {
    let r = stat_rect();
    let sale = d.hall(game);
    let on = |on: bool, h: RouteHit| if on { h } else { RouteHit::Nothing };
    let cancel = ui::push_before(r.x + r.w - 24.0, r.y + r.h - 43.0, "Cancel");
    let select = ui::push_before(cancel.x - 6.0, cancel.y, "Select");
    let mut v = vec![
        (Rect::new(r.x + 24.0, r.y + 24.0, 58.0, 36.0), on(d.picking != sale.first().copied(), RouteHit::Previous)),
        (Rect::new(r.x + r.w - 82.0, r.y + 24.0, 58.0, 36.0), on(d.picking != sale.last().copied(), RouteHit::Next)),
        (select, on(d.picking.is_some_and(|e| can_pull(game, d, e)), RouteHit::Select)),
        (cancel, RouteHit::Back),
    ];
    // the list to find one in (ours)
    v.push((ui::push_before(select.x - 6.0, cancel.y, "List..."), RouteHit::Find));
    v
}

/// The top speed of engine `e` by the number of cars, a line for each class of goods it takes
/// (the axis ends one speed step above the fastest engine on sale).
fn speed_chart(game: &Game, e: &smr_game::world::Engine, metric: bool, at: Vec2) {
    let unit = if metric { "Maximum km/h" } else { "Max Mph" };
    let shown = |mph: i64| if metric { kilometers(mph) } else { mph };
    let fastest = game.engines_for_sale().iter().map(|&k| game.world.engines[k].max_speed).fold(0.0, f32::max);
    let top = shown(fastest as i64 + 1) as f32 * 10.0;
    let gray = |v: u8, a: u8| Color::from_rgba(v, v, v, a);
    draw_rectangle(at.x, at.y, 320.0, 140.0, gray(170, 85));
    let plot = Rect::new(at.x + 40.0, at.y + 12.0, 170.0, 90.0);
    draw_rectangle(plot.x, plot.y, plot.w, plot.h, gray(172, 255));
    let x = |n: f32| plot.x + plot.w * n / 8.0;
    let y = |v: f32| plot.y + plot.h * (1.0 - v / top);
    let sans = |s: &str, x: f32, y: f32, at: At| put(s, x, y, 11.0, Face::Sans, BLACK, at);
    for n in 0..=8 {
        draw_line(x(n as f32), plot.y, x(n as f32), plot.y + plot.h, 1.0, gray(192, 255));
        draw_line(x(n as f32), plot.y + plot.h, x(n as f32), plot.y + plot.h + 4.0, 1.0, BLACK);
        sans(&n.to_string(), x(n as f32), plot.y + plot.h + 12.0, At::Mid);
    }
    for v in steps(0.0, top, 3.0) {
        draw_line(plot.x, y(v), plot.x + plot.w, y(v), 1.0, gray(192, 255));
        draw_line(plot.x - 4.0, y(v), plot.x, y(v), 1.0, BLACK);
        sans(&format!("{v:.0}"), plot.x - 6.0, y(v), At::Right);
    }
    draw_rectangle_lines(plot.x, plot.y, plot.w, plot.h, 2.0, BLACK);
    let classes = if e.passengers_and_mail_only { &CLASSES[..2] } else { &CLASSES[..] };
    for (class, (_, color)) in classes.iter().enumerate().rev() {
        let v: [f32; 9] = std::array::from_fn(|n| shown(engine_speed(e, 0, n as f32 * CAR_LOAD[class]) as i64) as f32);
        // a smooth line through the nine speeds
        let at = |n: usize, t: f32| {
            let p = |i: isize| v[(n as isize + i).clamp(0, 8) as usize];
            let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
            0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t)
        };
        const CUTS: usize = 6;
        for i in 0..8 * CUTS {
            let point = |i: usize| {
                let (n, t) = ((i / CUTS).min(7), i as f32 / CUTS as f32);
                vec2(x(t), y(at(n, t - n as f32)))
            };
            let (a, b) = (point(i), point(i + 1));
            draw_line(a.x, a.y, b.x, b.y, 2.0, Color::from_hex(*color));
        }
    }
    put("# of cars", plot.x + plot.w * 0.5, at.y + 131.0, 11.0, Face::SansBold, BLACK, At::Mid);
    ui::say_up(unit, at.x + 14.0, (plot.y + plot.h * 0.5 + said(unit, 11.0, Face::SansBold) * 0.5).round(), 11.0, Face::SansBold, BLACK);
    let b = Rect::new(at.x + 216.0, at.y + 12.0, 71.0, 14.0 + 14.0 * classes.len() as f32);
    draw_rectangle(b.x, b.y, b.w, b.h, gray(172, 255));
    draw_rectangle_lines(b.x, b.y, b.w, b.h, 2.0, BLACK);
    for (i, (name, color)) in classes.iter().enumerate() {
        let y = b.y + 14.0 + i as f32 * 14.0;
        swatch(b.x + 7.0, y, Color::from_hex(*color));
        sans(name, b.x + 20.0, y, At::Left);
    }
}

/// The engine picker: the roundhouse with every engine on sale, and a panel with
/// the figures of the one in front.
fn draw_picker(
    game: &Game,
    d: &BuyDialog,
    engine: usize,
    tex: &mut ui::UiTex,
    opts: &options::Options,
    models: Option<&mut Models>,
    mouse: Vec2,
) {
    let e = &game.world.engines[engine];
    let sale = d.hall(game);
    let k = sale.iter().position(|&x| x == engine).unwrap_or(0);
    let hall: Vec<_> = sale.iter().map(|&k| &game.world.engines[k]).collect();
    match models.and_then(|m| m.roundhouse(&hall, k, get_frame_time())) {
        Some(v) => draw_texture_ex(
            &v,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(screen_width(), screen_height())),
                flip_y: !cfg!(target_vendor = "apple"),
                ..Default::default()
            },
        ),
        None => draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::from_rgba(22, 20, 18, 255)),
    }
    let r = stat_rect();
    ui::plate(tex, r, true);
    let white = |s: &str, x: f32, y: f32, size: f32, face: Face| {
        ui::dropped(s, ui::middle(s, size, face, x, 0.0), (y + size * 0.3).round(), size, face, WHITE, ui::SHADE)
    };
    let mid = r.x + r.w * 0.5;
    white(&e.model_name(), mid, r.y + 33.0, 22.0, Face::Bold);
    white(&format!("{}, {}", e.manufacturer, e.year), mid, r.y + 54.0, 14.0, Face::Normal);
    // the figures lie half way between the title and the buttons
    let top = ((r.y + 29.0 + r.y + r.h) * 0.5 - 73.0).round();
    speed_chart(game, e, opts.metric, vec2(r.x + 21.0, top));
    // what the old engine brings when one is changed (version 1.1, there)
    let price = game.train_price(e);
    let mut rows = vec![("New Engine Cost:", money(price))];
    if let Some(old) = d.train.and_then(|i| game.trains.get(i)) {
        let back = game.trade_in(old);
        rows.extend([("Trade-in Value:", money(-back)), ("Adjusted Cost:", money(price - back))]);
    }
    rows.extend([
        ("Maintenance Cost:", money(game.upkeep_of(0, e))),
        ("Maximum Speed:", speed(e.max_speed * 10.0, opts.metric)),
        ("Preferred Cargo:", e.preferred_cargo().to_string()),
    ]);
    // ours: what it would do on the route that is planned
    if let Some((_, fit)) = d.fits.iter().flatten().find(|f| f.0 == engine) {
        let leaves = if can_pull(game, d, engine) { money((fit.leaves / 100.0).round() as i64 * 100) } else { "-".into() };
        rows.extend([("Loaded Speed:", speed(fit.speed, opts.metric)), ("Yearly Profit:", leaves)]);
    }
    let step = if rows.len() > 6 { 16.0 } else { 18.0 };
    // two columns side by side, each as wide as its longest text with the shadow
    let widest = rows.iter().fold([0.0f32; 2], |w, r| [w[0].max(said(r.0, 14.0, Face::Bold)), w[1].max(said(&r.1, 14.0, Face::Bold))]);
    let end = r.x + 353.0 + widest[0].ceil() + widest[1].ceil() + 2.0;
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = top + 9.0 + i as f32 * step;
        pale(label, r.x + 353.0, y, Face::Bold, At::Left);
        pale(value, end, y, Face::Bold, At::Right);
    }
    for (((b, h), label), tip) in picker_hits(game, d).into_iter().zip(["<", ">", "Select", "Cancel", "List..."]).zip(tips::HALL) {
        ui::button_if(b, label, h != RouteHit::Nothing, mouse);
        tips::over(b, mouse, tip);
    }
    // why it cannot be taken, or its place among those found (ours)
    let low = |s: &str| pale(s, r.x + 24.0, r.y + r.h - 34.0, Face::Bold, At::Left);
    if !can_pull(game, d, engine) {
        low("Carries only passengers and mail. This route has freight.");
    } else if !d.found.is_empty() {
        low(&format!("{} of {} in the list", k + 1, sale.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cars_of_a_stop_are_whole() {
        // the rows of windows 1024x768, 1280x900, 1600x900 and 2560x1369
        for (w, h) in [(249.0, 48.0), (373.0, 50.0), (693.0, 50.0), (1184.0, 50.0)] {
            let car = car_width(Rect::new(0.0, 0.0, w, h));
            assert!(24.0 + car * 0.5 <= h - 2.0 && 10.0 + 9.0 * car <= w, "{w}x{h}: {car}");
        }
    }

    #[test]
    fn six_goods_of_a_stop_are_seen_at_once() {
        let c = Rect::new(100.0, 50.0, 334.0, 320.0);
        let (room, inside) = (goods_room(c), |r: Rect| goods_room(c).intersect(r) == Some(r));
        assert!((0..6).all(|i| inside(good_place(c, i, 0))));
        // the seventh comes in sight when a row's height is rolled away
        assert!(!room.overlaps(&good_place(c, 6, 0)) && inside(good_place(c, 6, 64)) && !inside(good_place(c, 0, 64)));
    }
}
