//! What the map says about its places: the names of the cities, what the place pointed at gives
//! and takes, and the pointers to those it trades with.

use crate::project;
use crate::toolui::city;
use crate::ui::{Face, UiTex, said, say};
use macroquad::prelude::*;
use smr_game::game::{Deal, Game, Partner};
use smr_game::players::{grouped, kilometers, meters};
use smr_game::producers::Owner;

/// A line of icons: their 32 px stand on the line of the 22 px figures.
const ICONS: f32 = 38.0;
/// Height of a line of detail text.
const LINE: f32 = 12.0;
/// How many pointers may stand at the edge of the screen, the place itself among them.
const AT_EDGE: usize = 4;
/// A pointer: its icon with room for an arrow on every side.
const ICON: f32 = 64.0;
const ROOM: f32 = 20.0;
const POINTER: f32 = ICON + 2.0 * ROOM;
/// How long a place is pointed at before the pointers show, in seconds.
pub const PATIENCE: f64 = 1.5;

/// The camera as the pointers need it.
pub struct Eye<'a> {
    pub matrix: &'a Mat4,
    pub at: Vec3,
    pub ahead: Vec3,
}

impl Eye<'_> {
    /// `p` on the screen, if it is there.
    fn sees(&self, p: Vec3) -> Option<Vec2> {
        project(self.matrix, p).filter(|s| s.x >= 0.0 && s.y >= 0.0 && s.x <= screen_width() && s.y <= screen_height())
    }
}

/// How high the place lies, or how much higher than the one chosen before.
fn altitude(game: &Game, p: usize, chosen: Option<usize>) -> String {
    let z = |p: usize| game.seen_at(p)[2] as i64;
    let size = |d: i64| if game.metric { format!("{} meters", grouped(meters(d))) } else { format!("{} ft.", grouped(d)) };
    let Some(o) = chosen.filter(|&o| o != p) else { return format!("Altitude: {}", size(z(p))) };
    let name = &game.producers[o].name;
    match z(p) - z(o) {
        0 => format!("Same altitude as {name}"),
        d if d > 0 => format!("{} uphill from {name}", size(d)),
        d => format!("{} downhill from {name}", size(-d)),
    }
}

/// Pieces of a line of icons.
enum Bit {
    Good(usize),
    Text(String),
}

impl Bit {
    fn width(&self, figures: f32) -> f32 {
        match self {
            Bit::Good(_) => 32.0,
            Bit::Text(t) => said(t, figures, Face::City),
        }
    }
}

enum Row {
    Text(String),
    Icons(Vec<Bit>, f32),
}

/// Icons and figures centred on `x`, their line starting at `y`.
fn bits(game: &Game, tex: &mut UiTex, line: &[Bit], x: f32, y: f32, figures: f32) {
    let wide = |b: &Bit| b.width(figures);
    let mut x = (x - line.iter().map(wide).sum::<f32>() * 0.5).round();
    for b in line {
        match b {
            Bit::Good(g) => {
                if let Some(t) = tex.get(&game.world.goods[*g].pictures.small) {
                    draw_texture(&t, x, y, WHITE);
                }
            }
            Bit::Text(t) => {
                say(t, x + 1.0, y + 33.0, figures, Face::City, Color::new(0.0, 0.0, 0.0, 0.8));
                say(t, x, y + 32.0, figures, Face::City, WHITE);
            }
        }
        x += wide(b);
    }
}

/// The closest free rectangle either sits at the preferred point or touches
/// an obstacle. Sweep those rows, sliding left or right past blocked intervals.
fn place(site: Vec2, size: Vec2, screen: Vec2, occupied: &[Rect], sites: &[Rect]) -> Option<Rect> {
    let limit = (screen - size).floor();
    if limit.min_element() < 0.0 {
        return None;
    }
    let preferred = vec2(site.x - size.x * 0.5, site.y + 8.).round().clamp(Vec2::ZERO, limit);
    let rect = |x, y| Rect::new(x, y, size.x, size.y);
    let first = rect(preferred.x, preferred.y);
    if !occupied.iter().chain(sites).any(|r| r.overlaps(&first)) {
        return Some(first);
    }
    let mut blocked: Vec<_> = occupied.iter().chain(sites).collect();
    blocked.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let mut best = None;
    let mut score = f32::INFINITY;
    let rows = blocked.iter().flat_map(|r| [(r.y - size.y - 1.).floor(), r.bottom().ceil() + 1.]);
    for y in [preferred.y, (site.y - size.y - 8.).round(), 0., limit.y].into_iter().chain(rows) {
        if y < 0. || y > limit.y {
            continue;
        }
        let dy = (site.y - site.y.clamp(y, y + size.y)).abs();
        if dy * dy > score {
            continue;
        }
        let mut left = 0.0_f32;
        let mut consider = |lo: f32, hi: f32| {
            if lo > hi {
                return;
            }
            let x = preferred.x.clamp(lo, hi);
            let dx = site.x - site.x.clamp(x, x + size.x);
            // Prefer a centred name when both positions are near the site.
            let cost = dx * dx + dy * dy + 0.08 * (x - preferred.x).powi(2);
            if cost < score {
                score = cost;
                best = Some(rect(x, y));
            }
        };
        for r in &blocked {
            if r.bottom() < y || r.y > y + size.y {
                continue;
            }
            consider(left, limit.x.min((r.x - size.x - 1.).floor()));
            left = left.max(r.right().ceil() + 1.);
            if left > limit.x {
                break;
            }
        }
        consider(left, limit.x);
    }
    best
}

/// Pan a name with its ground point. Fade the whole marker before it
/// touches a control, instead of sliding the name along the control's edge.
fn anchored(site: Vec2, size: Vec2, screen: Vec2, panels: &[Rect]) -> (Rect, f32) {
    let rect = Rect::new(site.x - size.x * 0.5, site.y + 8., size.x, size.y);
    let top = site.y - 3.;
    let edge = rect.x.min(screen.x - rect.right()).min(top).min(screen.y - rect.bottom());
    let gap = panels.iter().filter(|p| p.w > 0. && p.h > 0.).fold(edge, |gap, p| {
        let dx = (p.x - rect.right()).max(rect.x - p.right());
        let dy = (p.y - rect.bottom()).max(top - p.bottom());
        gap.min(dx.max(dy))
    });
    (rect, (gap / 16.).clamp(0., 1.))
}

/// The names of the cities, and all about the place pointed at or chosen.
pub fn names(game: &Game, tex: &mut UiTex, eye: &Eye, pointed: Option<usize>, chosen: Option<usize>, panels: &[Rect]) {
    let city_of = |p: usize| match game.producers[p].owner {
        Owner::Industry(i) => game.world.industries[i].city,
        _ => None,
    };
    let offer = game.events.mayor.as_ref();
    let mut sites = Vec::new();

    let mut visible = Vec::new();
    for p in 0..game.producers.len() {
        let is_city = matches!(game.producers[p].owner, Owner::City(_));
        if city_of(p).is_some() {
            continue;
        }
        let mine = |q: &usize| *q == p || city_of(*q) == Some(p) && is_city;
        let about = pointed.filter(mine).or(chosen.filter(mine));
        if !is_city && about.is_none() {
            continue;
        }
        let Some(site) = eye.sees(Vec3::from(game.seen_at(p))) else { continue };
        sites.push(Rect::new(site.x - 4., site.y - 4., 8., 8.));
        let mission = offer.filter(|m| mine(&m.target));
        visible.push((p, site, about, mission));
    }
    visible.sort_by_key(|&(_, _, about, mission)| (about.is_none(), about != pointed, mission.is_none()));
    let screen = vec2(screen_width(), screen_height());
    // Use smaller type on compact views when many names share the screen.
    let base = if visible.len() > 15 { (screen.y / 48.).round().clamp(16., 22.) } else { 22. };
    let mut occupied = panels.to_vec();
    let mut layout = Vec::new();
    // Retry the whole layout at a smaller size if it cannot fit. Details
    // yield to names on very small screens.
    for (font, show_details) in [(base, true), (base.min(14.), true), (12., true), (12., false), (10., false), (8., false)] {
        occupied.truncate(panels.len());
        layout.clear();
        let mut fit = true;
        for &(p, site, about, mission) in &visible {
            let name = &game.producers[p].name;
            let color = if mission.is_some() && about.is_none() { YELLOW } else { WHITE };
            let rows = about.filter(|_| show_details).map(|a| details(game, p, a, chosen, mission)).unwrap_or_default();
            let name_height = font + 2.;
            let mut size = vec2(said(name, font, Face::City), name_height);
            for row in &rows {
                let (w, h) = match row {
                    Row::Text(t) => (said(t, 12., Face::City), LINE),
                    Row::Icons(bits, f) => (bits.iter().map(|b| b.width(*f)).sum(), ICONS),
                };
                size.x = size.x.max(w);
                size.y += h;
            }
            // Include the shadow and a gutter around the entire block.
            size += vec2(10., 6.);
            let mut color = color;
            let rect = if cfg!(target_os = "ios") && rows.is_empty() {
                let (rect, alpha) = anchored(site, size, screen, &occupied);
                if alpha <= 0. {
                    continue;
                }
                color.a *= alpha;
                rect
            } else if let Some(rect) = place(site, size, screen, &occupied, &sites) {
                rect
            } else {
                fit = false;
                break;
            };
            occupied.push(rect);
            layout.push((site, rect, name, font, color, rows));
        }
        if fit {
            break;
        }
    }
    // Draw leaders behind the type. The dot marks the actual ground point,
    // including when another name or a HUD panel pushed the text aside.
    for &(site, rect, _, _, color, _) in &layout {
        let end = site.clamp(vec2(rect.x, rect.y), vec2(rect.right(), rect.bottom()));
        draw_line(site.x, site.y, end.x, end.y, 3., Color::new(0., 0., 0., 0.65 * color.a));
        draw_line(site.x, site.y, end.x, end.y, 1., color);
        draw_circle(site.x, site.y, 3., Color::new(0., 0., 0., color.a));
        draw_circle(site.x, site.y, 2., color);
    }
    for (_, rect, name, font, color, rows) in layout {
        let x = rect.x + rect.w * 0.5;
        let mut y = rect.y + 3.;
        city(name, x, y + (font * 0.77).round(), font, color);
        y += font + 2.;
        for row in rows {
            match row {
                Row::Text(t) => {
                    city(&t, x, y + 9., 12., WHITE);
                    y += LINE;
                }
                Row::Icons(row, f) => {
                    bits(game, tex, &row, x, y, f);
                    y += ICONS;
                }
            }
        }
    }
}

fn details(game: &Game, p: usize, about: usize, chosen: Option<usize>, mission: Option<&smr_game::events::Mayor>) -> Vec<Row> {
    let mut rows = vec![Row::Text(altitude(game, p, chosen))];
    let trade = Trade::of(game, &game.with_works(p));
    if !trade.gives.is_empty() {
        rows.push(Row::Text("Supply".into()));
        let mut row = Vec::new();
        for (k, &(g, n)) in trade.gives.iter().enumerate() {
            if k > 0 {
                row.push(Bit::Text(" ".into()));
            }
            row.extend([Bit::Good(g), Bit::Text(n.to_string())]);
        }
        rows.push(Row::Icons(row, 22.));
    }
    let takes = |goods: &[usize]| goods.iter().map(|&g| Bit::Good(g)).collect::<Vec<_>>();
    if !trade.takes.is_empty() {
        rows.push(Row::Text("Demand".into()));
        rows.push(Row::Icons(takes(&trade.takes), 22.));
    }
    // an industry of the city pointed at tells of itself
    let own = (about != p).then(|| Trade::of(game, &[about]));
    let turns = own.as_ref().map_or(&trade.turns, |o| &o.turns);
    let row = match &own {
        Some(o) if o.turns.is_empty() => {
            if !o.takes.is_empty() {
                rows.push(Row::Text(format!("{} Demands", game.producers[about].name)));
            }
            takes(&o.takes)
        }
        _ => {
            if !turns.is_empty() {
                rows.push(Row::Text(own.as_ref().map_or("Processes".to_string(), |_| format!("{} Processes", game.producers[about].name))));
            }
            let mut row = Vec::new();
            for (k, &(from, to)) in turns.iter().enumerate() {
                if k > 0 {
                    row.push(Bit::Text(", ".into()));
                }
                row.extend([Bit::Good(from), Bit::Text("->".into()), Bit::Good(to)]);
            }
            row
        }
    };
    if !row.is_empty() {
        rows.push(Row::Icons(row, 22.));
    }
    if let Some(m) = mission {
        rows.push(Row::Text("Mission".into()));
        let left = (m.carloads as f32 - m.brought.first().copied().unwrap_or(0.0)).max(1.0).round();
        rows.push(Row::Icons(vec![Bit::Text("Deliver ".into()), Bit::Good(m.good), Bit::Text(format!("{left}"))], 12.));
    }
    rows
}

const YELLOW: Color = Color::new(1.0, 1.0, 0.0, 1.0);

/// What places give (with the loads waiting), take, and turn into what.
struct Trade {
    gives: Vec<(usize, u32)>,
    takes: Vec<usize>,
    turns: Vec<(usize, usize)>,
}

impl Trade {
    fn of(game: &Game, places: &[usize]) -> Self {
        let recipes = || places.iter().flat_map(|&p| &game.producers[p].recipes);
        let goods = 0..game.world.goods.len();
        let mut turns = Vec::new();
        for r in recipes() {
            if let (Some(i), Some(o)) = (r.input, r.output)
                && !turns.contains(&(i, o))
            {
                turns.push((i, o));
            }
        }
        Self {
            gives: goods
                .clone()
                .map(|g| (g, recipes().filter(|r| r.output == Some(g)).map(|r| r.stock_out).sum::<f32>()))
                .filter(|x| x.1 > 0.0)
                .map(|(g, n)| (g, n as u32))
                .collect(),
            takes: goods.filter(|&g| recipes().any(|r| r.input == Some(g))).collect(),
            turns,
        }
    }
}

/// Cells of arrows.dds, from the one pointing up on round by the clock.
const ARROWS: [[f32; 4]; 8] = [
    [17.0, 21.0, 30.0, 19.0],
    [80.0, 87.0, 24.0, 25.0],
    [88.0, 18.0, 20.0, 29.0],
    [144.0, 80.0, 24.0, 25.0],
    [145.0, 26.0, 30.0, 18.0],
    [216.0, 80.0, 24.0, 25.0],
    [212.0, 17.0, 19.0, 28.0],
    [24.0, 88.0, 24.0, 25.0],
];

/// Which of the arrows points along `d`.
fn arrow(d: Vec2) -> usize {
    let (x, y) = (d.x.abs(), d.y.abs());
    if d.x == 0.0 || y > 2.0 * x {
        if d.y < 0.0 { 0 } else { 4 }
    } else if x > 2.0 * y {
        if d.x > 0.0 { 2 } else { 6 }
    } else if d.x > 0.0 {
        if d.y > 0.0 { 3 } else { 1 }
    } else if d.y < 0.0 {
        7
    } else {
        5
    }
}

fn boxed(p: Vec2) -> Rect {
    Rect::new(p.x, p.y, POINTER, POINTER)
}

/// To the edge of the screen, on the line from its middle.
fn to_edge(p: Vec2, w: f32, h: f32) -> Vec2 {
    let mid = vec2(w, h) * 0.5;
    let d = p - mid;
    if d.x == 0.0 {
        vec2(mid.x - POINTER * 0.5, if d.y < 0.0 { 0.0 } else { h - POINTER })
    } else if d.y == 0.0 {
        vec2(if d.x < 0.0 { 0.0 } else { w - POINTER }, mid.y - POINTER * 0.5)
    } else if d.x.abs() / d.y.abs() <= w / h {
        vec2(mid.x + d.x / d.y.abs() * mid.y, if d.y < 0.0 { 0.0 } else { h - POINTER })
    } else {
        vec2(if d.x < 0.0 { 0.0 } else { w - POINTER }, mid.y + d.y / d.x.abs() * mid.x)
    }
}

/// Out from under the game's own panels, towards the middle.
fn out_from(p: Vec2, panels: &[Rect], w: f32, h: f32) -> Vec2 {
    let mid = vec2(w, h) * 0.5;
    let mut p = p;
    for r in panels {
        if !r.overlaps(&boxed(p)) {
            continue;
        }
        let r = Rect::new(r.x - mid.x, r.y - mid.y, r.w, r.h);
        let q = p - mid;
        // the corner farthest out leads
        let far = vec2(if q.x < 0.0 { q.x } else { q.x + POINTER }, if q.y <= 0.0 { q.y } else { q.y + POINTER });
        let x = r.x.abs().min((r.x + r.w).abs());
        let y = r.y.abs().min((r.y + r.h).abs());
        let at_side = far.y / far.x.abs() * x;
        let at_end = far.x / far.y.abs() * y;
        let mut to = far;
        if (r.x..=r.x + r.w).contains(&far.x) && (r.y..=r.y + r.h).contains(&at_side) {
            to.x = x.copysign(far.x);
        } else if (r.y..=r.y + r.h).contains(&far.y) && (r.x..=r.x + r.w).contains(&at_end) {
            to.y = y.copysign(far.y);
        }
        p += to - far;
    }
    p
}

/// The places `list` over the map, or an arrow to them from the edge of the screen: the good's
/// icon, the loads waiting there, who gives or takes it and how far it is from the middle of the
/// screen (`middle` = the ground there).
pub fn pointers(game: &Game, tex: &mut UiTex, eye: &Eye, list: &[Partner], panels: &[Rect], middle: Vec3) {
    let (w, h) = (screen_width(), screen_height());
    let right = eye.ahead.cross(Vec3::Z).normalize_or_zero();
    for (k, q) in list.iter().enumerate() {
        let at = Vec3::from(game.seen_at(q.place));
        let seen = eye.sees(at);
        let aim = seen.unwrap_or_else(|| {
            let d = (at - eye.at).normalize_or_zero();
            vec2(w * 0.5 * (1.0 + d.dot(right)), h * 0.5 * (1.0 - d.dot(eye.ahead)))
        });
        let aim = (aim - Vec2::splat(POINTER * 0.5)).round();
        let hidden = panels.iter().any(|r| r.overlaps(&boxed(aim)));
        let away = seen.is_none() || hidden;
        if if away { k >= AT_EDGE } else { q.deal == Deal::Itself } {
            continue;
        }
        let keep = |p: Vec2| p.min(vec2(w, h) - POINTER).max(Vec2::ZERO);
        let mut p = aim;
        if away {
            if seen.is_none() {
                p = to_edge(p, w, h);
            }
            p = keep(out_from(keep(p), panels, w, h)).round();
        }
        let way = away.then(|| arrow(if seen.is_none() { aim - vec2(w, h) * 0.5 } else { aim - p }));
        // the icon, with an arrow beside it
        match q.good {
            Some(g) => {
                if let Some(t) = tex.get(&game.world.goods[g].pictures.large) {
                    draw_texture(&t, p.x + ROOM, p.y + ROOM, WHITE);
                }
            }
            None => {
                if let Some(t) = tex.get("CargoIcons64.tga") {
                    draw_texture_ex(
                        &t,
                        p.x + ROOM,
                        p.y + ROOM,
                        WHITE,
                        DrawTextureParams { source: Some(Rect::new(192.0, 128.0, 63.0, 63.0)), ..Default::default() },
                    );
                }
            }
        }
        if let (Some(a), Some(t)) = (way, tex.get("arrows.dds")) {
            let [x, y, aw, ah] = ARROWS[a];
            let ax = [0.5, 1.0, 1.0, 1.0, 0.5, 0.0, 0.0, 0.0][a] * (POINTER - aw);
            let ay = [0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 0.5, 0.0][a] * (POINTER - ah);
            draw_texture_ex(
                &t,
                (p.x + ax).round(),
                (p.y + ay).round(),
                WHITE,
                DrawTextureParams { source: Some(Rect::new(x, y, aw, ah)), ..Default::default() },
            );
        }
        let place = &game.producers[q.place];
        let waiting = q.good.filter(|_| q.deal == Deal::Supplies).map(|g| place.available(g) as u32);
        let color = if waiting == Some(0) { Color::new(0.753, 0.753, 0.753, 1.0) } else { WHITE };
        if let Some(n) = waiting {
            let n = n.to_string();
            let half = said(&n, 22.0, Face::City) * 0.5;
            city(&n, p.x + ROOM + ICON - half, p.y + ROOM + ICON - 7.0, 22.0, color);
        }
        // from afar an industry in a city goes by the city's name
        let home = match place.owner {
            Owner::Industry(i) if away => game.world.industries[i].city,
            _ => None,
        };
        let mut lines = vec![home.map_or(&place.name, |c| &game.world.cities[c].name).clone()];
        if let Some(g) = q.good {
            let good = &game.world.goods[g].name;
            match q.deal {
                Deal::Itself => {}
                Deal::Demands => lines.push(format!("demands {good}")),
                Deal::Supplies => lines.push(format!("supplies {good}")),
            }
        }
        if away {
            let miles = (at.distance(middle) * 0.0025) as i64;
            lines.push(if game.metric {
                format!("{} kilometers", grouped(kilometers(miles)))
            } else {
                format!("{} miles", grouped(miles))
            });
        }
        let top = if matches!(way, Some(3..=5)) { p.y + ROOM - LINE * lines.len() as f32 } else { p.y + POINTER - ROOM };
        for (k, l) in lines.iter().enumerate() {
            city(l, p.x + POINTER * 0.5, top + LINE * k as f32 + 9.0, 12.0, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panning_past_the_toolbar_only_changes_opacity() {
        let bar = Rect::new(300., 42., 736., 50.);
        let screen = vec2(1300., 900.);
        let mut last = 1.;
        for y in (40..=140).rev() {
            let site = vec2(520. + y as f32 * 0.5, y as f32);
            let (name, alpha) = anchored(site, vec2(130., 30.), screen, &[bar]);
            assert_eq!(vec2(name.x + name.w / 2., name.y - 8.), site);
            assert!(alpha <= last);
            if y <= 95 {
                assert_eq!(alpha, 0.);
            }
            if y == 103 {
                assert_eq!(alpha, 0.5);
            }
            if y >= 111 {
                assert_eq!(alpha, 1.);
            }
            last = alpha;
        }
        let (near_edge, alpha) = anchored(vec2(12., 260.), vec2(130., 30.), screen, &[]);
        assert!(near_edge.x < 0.);
        assert_eq!(alpha, 0.);
    }

    #[test]
    fn names_follow_the_site_in_pixels_even_at_the_bottom() {
        let screen = vec2(2400., 1920.);
        for y in [50., 900., 1800.] {
            let r = place(vec2(500., y), vec2(110., 30.), screen, &[], &[]).unwrap();
            assert_eq!((r.x + r.w / 2., r.y - y), (500., 8.));
        }
    }

    #[test]
    fn crowded_sites_avoid_details_and_screen_edges() {
        let screen = vec2(800., 600.);
        let mut used = vec![Rect::new(0., 0., 200., 50.)];
        for (site, size) in [(vec2(110., 55.), vec2(200., 170.)), (vec2(175., 65.), vec2(130., 30.)), (vec2(790., 590.), vec2(140., 30.))] {
            used.push(Rect::new(site.x - 4., site.y - 4., 8., 8.));
            let r = place(site, size, screen, &used, &[]).unwrap();
            assert!(r.x >= 0. && r.y >= 0. && r.right() <= screen.x && r.bottom() <= screen.y);
            assert!(used.iter().all(|other| !r.overlaps(other)));
            used.push(r);
        }
        assert!(place(screen * 0.5, vec2(120., 30.), screen, &[Rect::new(0., 0., 800., 600.)], &[]).is_none());
    }

    #[test]
    fn maximum_zoom_cluster_keeps_all_names_and_anchors_clear() {
        let screen = vec2(1280., 720.);
        let sites: Vec<_> = (0..52).map(|n| Rect::new(130. + (n % 8) as f32 * 12., 390. + (n / 8) as f32 * 12., 8., 8.)).collect();
        let mut used = vec![Rect::new(0., 502., 375., 218.), Rect::new(746., 0., 534., 42.)];
        for site in &sites {
            let r = place(vec2(site.x + 4., site.y + 4.), vec2(132., 24.), screen, &used, &sites).unwrap();
            assert!(used.iter().chain(&sites).all(|other| !r.overlaps(other)));
            assert!(r.x >= 0. && r.y >= 0. && r.right() <= screen.x && r.bottom() <= screen.y);
            used.push(r);
        }
    }
}
