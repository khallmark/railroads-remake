//! The slide-out panel beside the main one (train, place, the original
//! track), with the place's two further pages: the station upgrade and a new
//! industry in the city.

use crate::controls;
use crate::is_mouse_button_down;
use crate::options::Options;
use crate::reports::{self, S, skin};
use crate::tips::{self, Tip};
use crate::ui::{self, Face, Fill, UiTex};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::network::Serves;
use smr_game::players::{grouped, money, speed};
use smr_game::train::TrainState;

/// What the panel tells about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Subject {
    Train(usize),
    /// A city or an industry, by its producer.
    Place(usize),
    Station(usize),
    Track(usize),
}

/// Which page of a place is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    Main,
    Upgrade,
    Build,
}

/// What a click in the panel does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Report,
    Route,
    Engine,
    Scrap,
    Rename,
    Customize,
    Lock,
    Priority,
    /// Turn to another page of the place.
    Page(Page),
    /// Upgrade this station of yours.
    Upgrade(usize),
    /// Put this industry up for auction.
    Auction(usize),
    /// The report on this industry (its producer).
    Industry(usize),
    /// Build an industry of this type in this city.
    Build(usize, usize),
    SellTrack(usize),
}

enum Look {
    /// Column of `Int_Slideout_Buttons.tga`; held down when true.
    Tool(usize, bool),
    /// Column of `Int_IndustryButtons.tga`.
    Trade(usize),
    /// An industry's picture.
    Picture(String),
    Text(String),
    /// Drawn with the rest.
    Bare,
}

struct Button {
    r: Rect,
    act: Act,
    on: bool,
    look: Look,
    tip: Tip,
}

const SIZE: Vec2 = vec2(450.0, 183.0);

/// Priority shown and set by the panel: the original 0 High, 2 Normal, 4 Low; its place in
/// `Int_Priorities.tga` and what a click makes of it.
pub fn priority(p: u8) -> (&'static str, usize, u8) {
    match p {
        0 | 1 => ("High", 2, 4),
        2 => ("Normal", 1, 0),
        _ => ("Low", 0, 2),
    }
}

/// The panel on the screen.
fn rect() -> Rect {
    Rect::new(335.0, screen_height() - 4.0 - SIZE.y, SIZE.x, SIZE.y)
}

/// A place's city (its producer), when it has one or is one.
fn city_of(game: &Game, p: usize) -> Option<usize> {
    let n = game.world.cities.len();
    if p < n { Some(p) } else { game.world.industries.get(p - n).and_then(|i| i.city) }
}

/// The producer the panel tells about, and the station.
fn place_of(game: &Game, what: Subject) -> Option<(usize, Option<usize>)> {
    let n = game.world.cities.len();
    // yours there, if you have one, where a rival's is chosen as well
    let yours = |here| (0..game.net.stations.len()).find(|&s| game.net.stations[s].owner == 0 && game.net.stations[s].serves == here);
    match what {
        Subject::Station(s) => {
            let st = game.net.stations.get(s)?;
            let p = match st.serves {
                Serves::City(c) => c,
                Serves::Industry(i) => n + i,
            };
            Some((p, if st.owner == 0 { Some(s) } else { yours(st.serves) }))
        }
        Subject::Place(p) if p < game.producers.len() => {
            Some((p, yours(city_of(game, p).map_or(Serves::Industry(p.wrapping_sub(n)), Serves::City))))
        }
        _ => None,
    }
}

/// Industries in city `c`, in the order they were built.
fn industries_in(game: &Game, c: usize) -> Vec<usize> {
    (0..game.world.industries.len()).filter(|&i| game.world.industries[i].city == Some(c)).collect()
}

/// How many the city has room for.
fn lots(game: &Game, c: usize) -> usize {
    [1, 2, 3, 3][game.producers[c].level.min(3) as usize]
}

/// Types that can stand in a city.
fn city_types(game: &Game) -> Vec<usize> {
    let all = &game.world.industry_types;
    (0..all.len()).filter(|&t| all[t].in_city && all[t].cost >= 0 && game.world.industry_available(t)).collect()
}

/// The button in the socket (34 px) whose corner is at (`x`, `y`) of the panel.
fn socket(x: f32, y: f32) -> Rect {
    let o = rect();
    Rect::new(o.x + x + 4.0, o.y + y + 4.0, 27.0, 27.0)
}

/// The buttons of the panel, in their places.
fn buttons(game: &Game, what: Subject, page: Page, locked: bool) -> Vec<Button> {
    let o = rect();
    let tool = |k: usize, col: usize, act: Act, on: bool, tip: Tip| Button {
        r: socket(15.0, 26.0 + k as f32 * 34.0),
        act,
        on,
        look: Look::Tool(col, false),
        tip,
    };
    let mut out = Vec::new();
    match what {
        Subject::Train(i) => {
            let Some(t) = game.trains.get(i) else { return out };
            // a rival's train can only be looked at
            let mine = t.owner == 0;
            out.push(tool(0, 1, Act::Report, mine, tips::TRAIN_REPORT));
            out.push(tool(1, 2, Act::Route, mine, tips::TRAIN_ROUTE));
            out.push(tool(2, 3, Act::Engine, mine, tips::TRAIN_ENGINE));
            out.push(tool(3, 4, Act::Scrap, mine, tips::TRAIN_SCRAP));
            let side = |k: usize, col: usize, act: Act, on: bool, held: bool, tip: Tip| Button {
                r: socket(392.0, [50.0, 88.0, 125.0][k]),
                act,
                on,
                look: Look::Tool(col, held),
                tip,
            };
            out.push(side(0, 5, Act::Rename, t.title.is_some() && mine, false, tips::TRAIN_RENAME));
            out.push(side(1, 6, Act::Customize, mine, false, tips::TRAIN_CUSTOMIZE));
            out.push(side(2, 0, Act::Lock, mine, locked, tips::TRAIN_LOCK));
            let label = ui::said("Priority:", S, Face::Normal);
            out.push(Button {
                r: Rect::new(o.x + 64.0 + label, o.y + 146.0, 16.0, 16.0),
                act: Act::Priority,
                on: mine,
                look: Look::Bare,
                tip: tips::NOTHING,
            });
        }
        Subject::Track(p) => {
            let mine = game.net.pieces.get(p).is_some_and(|q| q.owner == 0);
            out.push(tool(0, 4, Act::SellTrack(p), mine, tips::sell_track(mine)));
        }
        Subject::Place(_) | Subject::Station(_) => {
            let Some((p, station)) = place_of(game, what) else { return out };
            let n = game.world.cities.len();
            let city = city_of(game, p);
            let mine = station.filter(|&s| game.net.stations[s].owner == 0);
            match page {
                Page::Main => {
                    let (can, tip) = match (mine, city) {
                        (Some(s), _) if matches!(game.net.stations[s].serves, Serves::Industry(_)) => (false, tips::DEPOT_ANNEX),
                        (Some(_), _) => (true, tips::DEPOT_UPGRADE),
                        (None, None) => (false, tips::DEPOT_INDUSTRY),
                        (None, Some(_)) => (false, tips::DEPOT_NONE),
                    };
                    out.push(tool(0, 3, Act::Page(Page::Upgrade), can, tip));
                    let Some(c) = city else { return out };
                    let here = industries_in(game, c);
                    // with the Train Table no industry can be had or looked into
                    let trades = !game.level().train_table;
                    for k in 0..3 {
                        let r = socket(223.0, 54.0 + k as f32 * 34.0);
                        let trade = |col: usize, act: Act, on: bool, tip: Tip| Button { r, act, on, look: Look::Trade(col), tip };
                        out.push(match here.get(k) {
                            Some(&i) if game.producers[n + i].holder == Some(0) => {
                                Button { r, act: Act::Industry(n + i), on: trades, look: Look::Tool(1, false), tip: tips::LOT_YOURS }
                            }
                            Some(&i) => trade(
                                1,
                                Act::Auction(i),
                                trades && game.producers[n + i].holder.is_none() && !game.auction_waits(i),
                                tips::LOT_AUCTION,
                            ),
                            None if k < lots(game, c) => trade(0, Act::Page(Page::Build), true, tips::LOT_FREE),
                            None => trade(0, Act::Page(Page::Build), false, tips::LOT_NONE),
                        });
                    }
                }
                Page::Upgrade => {
                    out.push(tool(0, 7, Act::Page(Page::Main), true, tips::PAGE_BACK));
                    if let Some(s) = mine {
                        let mut x = o.x + 64.0;
                        for (k, kind) in (2..=3).filter_map(|n| game.world.depots.sized(n)).enumerate() {
                            let on = game.net.stations[s].size as usize == k + 1;
                            let wide = ui::push_width(&kind.name);
                            let r = controls::tall(Rect::new(x + 3.0, o.y + 57.0, wide - 6.0, 18.0));
                            x += wide;
                            out.push(Button { r, act: Act::Upgrade(s), on, look: Look::Text(kind.name.clone()), tip: tips::PAGE_LEVEL });
                        }
                    }
                }
                Page::Build => {
                    out.push(tool(0, 7, Act::Page(Page::Main), true, tips::PAGE_BACK));
                    let Some(c) = city else { return out };
                    let here = industries_in(game, c);
                    let room = here.len() < lots(game, c);
                    for (k, ty) in city_types(game).into_iter().enumerate() {
                        let t = &game.world.industry_types[ty];
                        let twin = here.iter().any(|&i| game.world.industries[i].ty == ty);
                        // two in a column
                        let r = Rect::new(o.x + 67.0 + (k / 2) as f32 * 64.0, o.y + 57.0 + (k % 2) as f32 * 48.0, 58.0, 42.0);
                        let takes: Vec<&str> = t.recipes.iter().filter_map(|r| r.input.as_deref()).collect();
                        let makes: Vec<&str> = t.recipes.iter().filter_map(|r| r.output.as_deref()).collect();
                        let tip = if twin {
                            tips::industry_stands(&t.name)
                        } else {
                            tips::new_industry(&t.name, game.industry_cost(0, t.cost), &takes, &makes)
                        };
                        out.push(Button {
                            r,
                            act: Act::Build(c, ty),
                            on: room && !twin,
                            look: Look::Picture(t.icon.clone().unwrap_or_default()),
                            tip,
                        });
                    }
                }
            }
        }
    }
    out
}

/// The panel takes the mouse at `mouse`; the button there that works, if any.
pub fn hit(game: &Game, what: Subject, page: Page, mouse: Vec2) -> Option<Option<Act>> {
    rect().contains(mouse).then(|| buttons(game, what, page, false).into_iter().find(|b| b.on && b.r.contains(mouse)).map(|b| b.act))
}

/// White on grey, with the theme's shadow.
fn line(s: &str, x: f32, base: f32, face: Face, c: Color) -> f32 {
    ui::dropped(s, x, base, S, face, c, ui::SHADE);
    x + ui::said(s, S, face)
}

fn small(s: &str, x: f32, base: f32) {
    ui::dropped(s, x, base, 10.0, Face::Normal, WHITE, ui::SHADE);
}

fn group(tex: &mut UiTex, r: Rect) {
    skin(tex, "mainingame/Int_Main_Slidepanel.tga", r, [10.0; 4], Fill::Tile, WHITE);
}

/// `name`'s cell of a picture, whole.
fn picture(t: &Texture2D, cell: Rect, x: f32, y: f32) {
    draw_texture_ex(
        t,
        x.round(),
        y.round(),
        WHITE,
        DrawTextureParams { source: Some(cell), dest_size: Some(vec2(cell.w, cell.h)), ..Default::default() },
    );
}

/// The panel's metal, under the main one; closed, its end still shows beside that.
pub fn back(tex: &mut UiTex, open: bool) {
    let o = rect();
    const FILE: &str = "mainingame/Int_Main_Slide.tga";
    if open {
        skin(tex, FILE, o, [0.0, 0.0, 156.0, 0.0], Fill::Tile, WHITE);
    } else if let Some(t) = tex.tga(FILE) {
        picture(&t, Rect::new(t.width() - 100.0, 0.0, 100.0, t.height()), 275.0, o.y);
    }
}

/// The panel's title bar and frame of buttons; `icon` and `name` in the title, on the
/// owner's colour when there is one.
fn frame(tex: &mut UiTex, icon: &str, name: &str, plate: Option<Color>, c: Color) {
    let o = rect();
    skin(
        tex,
        "mainingame/Int_Slideout_TrunkFrame.tga",
        Rect::new(o.x + 6.0, o.y + 14.0, 53.0, o.h - 23.0),
        [0.0, 30.0, 0.0, 30.0],
        Fill::Tile,
        WHITE,
    );
    skin(
        tex,
        "mainingame/Int_Slideout_TitleBar.tga",
        Rect::new(o.x + 59.0, o.y + 20.0, 354.0, 25.0),
        [9.0, 0.0, 122.0, 0.0],
        Fill::Tile,
        WHITE,
    );
    let mut x = o.x + 69.0;
    let middle = o.y + 32.0;
    if let Some(color) = plate {
        x = o.x + 60.0;
        if let Some(t) = tex.shape("Int_Slideout_TitleBarTeamColor.tga") {
            draw_texture(&t, x, o.y + 21.0, color);
        }
        if let Some(t) = tex.get(icon) {
            picture(
                &t,
                Rect::new(0.0, 0.0, t.width(), t.height()),
                x + 27.0 - (t.width() * 0.5).floor(),
                middle - (t.height() * 0.5).floor(),
            );
        }
        x += 54.0;
    } else if let Some(t) = tex.get(icon) {
        picture(&t, Rect::new(0.0, 0.0, t.width(), t.height()), x, middle - (t.height() * 0.5).floor());
        x += t.width() + 3.0;
    }
    line(name, x, o.y + 36.0, Face::Bold, c);
}

fn draw_button(tex: &mut UiTex, b: &Button, mouse: Vec2) {
    let over = b.r.contains(mouse);
    let row = match () {
        _ if !b.on => 3.0,
        _ if over && is_mouse_button_down(MouseButton::Left) => 2.0,
        _ if over => 1.0,
        _ => 0.0,
    };
    let (sheet, col) = match &b.look {
        Look::Tool(c, held) => ("mainingame/Int_Slideout_Buttons.tga", (*c, if *held && row < 2.0 { 2.0 } else { row })),
        Look::Trade(c) => ("mainingame/Int_IndustryButtons.tga", (*c, row)),
        Look::Text(s) => return ui::button_if(b.r, s, b.on, mouse),
        Look::Picture(name) => {
            ui::button_if(b.r, "", b.on, mouse);
            if let Some(t) = tex.get(name) {
                draw_texture(&t, b.r.x + 13.0, b.r.y + 5.0, if b.on { WHITE } else { Color::new(1.0, 1.0, 1.0, 0.4) });
            }
            return;
        }
        Look::Bare => return,
    };
    if let Some(t) = tex.tga("mainingame/Int_Socket.tga") {
        picture(&t, Rect::new(0.0, 0.0, 34.0, 34.0), b.r.x - 4.0, b.r.y - 4.0);
    }
    if let Some(t) = tex.tga(sheet) {
        picture(&t, Rect::new(col.0 as f32 * 27.0, col.1 * 27.0, 27.0, 27.0), b.r.x, b.r.y);
    }
}

pub fn draw(game: &Game, what: Subject, page: Page, locked: bool, tex: &mut UiTex, opts: &Options, mouse: Vec2) {
    match what {
        Subject::Train(i) => draw_train(game, i, tex, opts),
        Subject::Track(p) => draw_track(game, p, tex, opts),
        Subject::Place(_) | Subject::Station(_) => match page {
            Page::Main => draw_place(game, what, tex, mouse),
            Page::Upgrade => draw_upgrade(game, what, tex),
            Page::Build => draw_build(game, what, tex),
        },
    }
    for b in buttons(game, what, page, locked) {
        draw_button(tex, &b, mouse);
        tips::over(b.r, mouse, b.tip);
    }
}

/// A train's kind and age.
fn kind(game: &Game, i: usize) -> String {
    let t = &game.trains[i];
    let months = game.calendar.months(t.counter);
    let age = if months < 12 { format!("{months} months old") } else { format!("{} years old", months / 12) };
    format!("{}, {age}", t.engine.model_name())
}

/// What it does now.
fn doing(game: &Game, i: usize, opts: &Options) -> String {
    let t = &game.trains[i];
    let to = game.station_label(t.stations[1]);
    match t.state {
        TrainState::Running if t.serving.is_none() => format!("En route to {to} ({})", speed(t.speed, opts.metric)),
        _ if game.unloading(i) => format!("Unloading at {to}"),
        _ => format!("Loading at {to}"),
    }
}

/// The sum of the 60 revenue slots less the 60 of upkeep.
fn profit(game: &Game, i: usize) -> String {
    let s = &game.trains[i].stats;
    money(s.year_revenue() - s.year_maint())
}

/// What the tip of its row in the list over the minimap says (of 1.1).
pub fn listed(game: &Game, i: usize, opts: &Options) -> String {
    let t = &game.trains[i];
    format!(
        "{}\n{}\nProfit: {}\nMaintenance: {}\nWaiting: {}%\nPriority: {}",
        kind(game, i),
        doing(game, i, opts),
        profit(game, i),
        money(game.train_upkeep(i)),
        t.stats.wait_pct(),
        priority(t.priority).0
    )
}

fn draw_train(game: &Game, i: usize, tex: &mut UiTex, opts: &Options) {
    let o = rect();
    let t = &game.trains[i];
    //
    frame(
        tex,
        "Int_SelectTrainIcon.tga",
        &game.train_name(i),
        Some(ui::owner_color(t.owner)),
        if t.title.is_some() { ui::NAMED } else { WHITE },
    );
    group(tex, Rect::new(o.x + 59.0, o.y + 45.0, 328.0, 122.0));
    group(tex, Rect::new(o.x + 387.0, o.y + 45.0, 44.0, 122.0));
    let x = o.x + 64.0;
    let row = |k: usize| o.y + 62.0 + k as f32 * 16.0;
    line(&kind(game, i), x, row(0), Face::Normal, WHITE);
    // the engine and its cars, halved until they fit
    let all = t.cars.len() + 1;
    let mut w = 32.0;
    while (w + 1.0) * all as f32 > 318.0 {
        w *= 0.5;
    }
    let at = |k: usize| Rect::new(x + k as f32 * w, o.y + 66.0 + (16.0 - w * 0.5) * 0.5, w, w * 0.5);
    if let Some(p) = tex.get("TrainIcon.tga") {
        let b = at(0);
        draw_texture_ex(&p, b.x, b.y, WHITE, DrawTextureParams { dest_size: Some(vec2(b.w, b.h)), ..Default::default() });
    }
    for (k, car) in t.cars.iter().enumerate() {
        reports::car_in(game, tex, car.good, car.amount <= 0.0, at(k + 1));
    }
    if t.cars.is_empty() {
        line("No cars on train", x + w + 4.0, row(1), Face::Normal, Color::from_rgba(192, 192, 192, 255));
    }
    line(&doing(game, i, opts), x, row(2), Face::Italic, WHITE);
    line(&format!("Profit: {}", profit(game, i)), x, row(3), Face::Normal, WHITE);
    line(&format!("Maint: {}", money(game.train_upkeep(i))), x, row(4), Face::Normal, WHITE);
    line(&format!("Waiting: {}%", t.stats.wait_pct()), x, row(5), Face::Normal, WHITE);
    let (name, icon, _) = priority(t.priority);
    let after = line("Priority:", x, row(6), Face::Normal, WHITE);
    if let Some(p) = tex.tga("mainingame/Int_Priorities.tga") {
        picture(&p, Rect::new(icon as f32 * 16.0, 0.0, 16.0, 16.0), after, row(6) - 12.0);
    }
    line(name, after + 16.0, row(6), Face::Normal, WHITE);
}

/// The clicked track: owner, length in miles, grade at its middle, the speed its
/// curve allows.
fn draw_track(game: &Game, p: usize, tex: &mut UiTex, opts: &Options) {
    let o = rect();
    let Some(piece) = game.net.pieces.get(p) else { return };
    let color = ui::owner_color(piece.owner);
    frame(tex, "Int_SelectTrackIcon.tga", "Track", Some(color), WHITE);
    group(tex, Rect::new(o.x + 59.0, o.y + 49.0, 376.0, 119.0));
    let x = o.x + 64.0;
    let row = |k: usize| o.y + 66.0 + k as f32 * 16.0;
    let after = line("Owner: ", x, row(0), Face::Normal, WHITE);
    line(&game.players[piece.owner].name, after, row(0), Face::Normal, color);
    let (long, unit) = if opts.metric { (piece.miles() * 1.609_344, "kilometers") } else { (piece.miles(), "miles") };
    let long = if long <= 10.0 { format!("{long:.2}") } else { grouped(long as i64) };
    line(&format!("Length: {long} {unit}"), x, row(1), Face::Normal, WHITE);
    let pitch = smr_game::structures::pitch(&piece.curve, piece.curve.derivative(0.5)[2]).to_degrees();
    line(&format!("Grade: {}", crate::grade_word(pitch, false)), x, row(2), Face::Normal, WHITE);
    line(&format!("Max Speed: {}", speed(smr_game::network::max_speed(&piece.curve), opts.metric)), x, row(3), Face::Normal, WHITE);
}

/// Goods of a place: what it makes with how much waits, what it takes, what it
/// turns into what; a city's with those of its industries. In the order of the goods.
pub struct Goods {
    pub supplies: Vec<(usize, f32)>,
    pub demands: Vec<usize>,
    pub converts: Vec<(usize, usize)>,
}

fn goods_of(game: &Game, p: usize) -> Goods {
    let n = game.world.cities.len();
    let mut all = vec![p];
    if p < n {
        all.extend(industries_in(game, p).into_iter().map(|i| n + i));
    }
    goods_among(game, &all)
}

/// The same of those producers.
pub fn goods_among(game: &Game, all: &[usize]) -> Goods {
    let mut g = Goods { supplies: Vec::new(), demands: Vec::new(), converts: Vec::new() };
    for r in all.iter().flat_map(|&p| &game.producers[p].recipes) {
        if let Some(out) = r.output {
            match g.supplies.iter_mut().find(|s| s.0 == out) {
                Some(s) => s.1 += r.stock_out,
                None => g.supplies.push((out, r.stock_out)),
            }
        }
        if let Some(i) = r.input.filter(|i| !g.demands.contains(i)) {
            g.demands.push(i);
        }
        if let Some(pair) = r.input.zip(r.output).filter(|x| !g.converts.contains(x)) {
            g.converts.push(pair);
        }
    }
    g.supplies.sort_by_key(|s| s.0);
    g.demands.sort();
    g.converts.sort();
    g
}

/// Where the icons of a place's goods stand, with their tips; the labels, and with the size of their
/// letters the counts before the icons. (What the place converts the original keeps hidden.)
fn good_cells(game: &Game, p: usize) -> (Vec<(Rect, usize, Tip)>, Vec<(f32, f32, String, Option<f32>)>) {
    let o = rect();
    let g = goods_of(game, p);
    let (mut cells, mut words) = (Vec::new(), Vec::new());
    let left = o.x + 64.0;
    // the rows end with their part of the panel; an industry outside the cities has all of it
    // (one of a player's map may trade in a dozen goods)
    let end = o.x + if p < game.world.cities.len() { 220.0 } else { o.w - 14.0 };
    let mut y = o.y + 74.0;
    let name = |k: usize| game.world.goods[k].name.as_str();
    if !g.supplies.is_empty() {
        words.push((left, y + 12.0, "Supplies".to_string(), None));
        let all: Vec<(usize, String)> = g.supplies.iter().map(|&(k, n)| (k, format!("{}", n.round() as i64))).collect();
        let wide = |size: f32| all.iter().map(|(_, n)| ui::caps_width(n, size).ceil() + 16.0).sum::<f32>();
        let size = if wide(16.0) > 149.0 { 12.0 } else { 16.0 };
        let mut x = left;
        for (k, count) in all {
            let w = ui::caps_width(&count, size).ceil();
            if x + w + 16.0 > end {
                break;
            }
            words.push((x, y + 24.0 + (size * 0.3).round(), count, Some(size)));
            cells.push((Rect::new(x + w, y + 16.0, 16.0, 16.0), k, tips::supplies(name(k))));
            x += w + 16.0;
        }
        y += 33.0;
    }
    if !g.demands.is_empty() {
        words.push((left, y + 12.0, "Demands".to_string(), None));
        for (i, &k) in g.demands.iter().take(((end - left) / 16.0) as usize).enumerate() {
            cells.push((Rect::new(left + i as f32 * 16.0, y + 16.0, 16.0, 16.0), k, tips::demands(name(k))));
        }
    }
    (cells, words)
}

const CITY_ICONS: [&str; 4] =
    ["Int_SelectCityIconSM.tga", "Int_SelectCityIconMED.tga", "Int_SelectCityIconLG.tga", "Int_SelectCityIconXL.tga"];
const INDUSTRY_ICONS: [&str; 3] = ["Int_SelectIndIconSM.tga", "Int_SelectIndIconMED.tga", "Int_SelectIndIconLG.tga"];

fn icon_of(game: &Game, p: usize) -> &'static str {
    let level = game.producers[p].level as usize;
    if p < game.world.cities.len() { CITY_ICONS[level.min(3)] } else { INDUSTRY_ICONS[level.min(2)] }
}

fn draw_place(game: &Game, what: Subject, tex: &mut UiTex, mouse: Vec2) {
    let o = rect();
    let Some((p, _)) = place_of(game, what) else { return };
    let n = game.world.cities.len();
    let pr = &game.producers[p];
    let (name, c) = match what {
        Subject::Station(s) => {
            let st = &game.net.stations[s];
            let owner = st.owner;
            // (an annex by its kind: "Corn Fields Annex")
            let name = if matches!(st.serves, Serves::City(_)) { game.station_label(s) } else { st.name.clone() };
            (name, if owner == 0 { WHITE } else { ui::owner_color(owner) })
        }
        _ => (pr.name.clone(), WHITE),
    };
    frame(tex, icon_of(game, p), &name, None, c);
    group(tex, Rect::new(o.x + 59.0, o.y + 49.0, 159.0, 119.0));
    let kind = match p.checked_sub(n) {
        None => game.world.city_type(pr.level).map(|t| t.name.clone()).unwrap_or_default(),
        Some(i) => {
            format!("{} ({})", game.world.industry_types[game.world.industries[i].ty].name, reports::SIZES[pr.level.min(2) as usize])
        }
    };
    line(&kind, o.x + 64.0, o.y + 66.0, Face::Bold, WHITE);
    let (cells, words) = good_cells(game, p);
    for (x, y, s, count) in &words {
        match count {
            Some(size) => ui::caps(s, *x, *y, *size, WHITE),
            None => _ = line(s, *x, *y, Face::Normal, WHITE),
        }
    }
    for (r, k, tip) in cells {
        // (`BitmapTiny`)
        if let Some(t) = tex.get(&game.world.goods[k].pictures.tiny) {
            draw_texture(&t, r.x.round(), r.y.round(), WHITE);
        }
        tips::over(r, mouse, tip);
    }
    // the city's industries and its free lots
    let Some(c) = city_of(game, p) else { return };
    group(tex, Rect::new(o.x + 218.0, o.y + 49.0, 210.0, 119.0));
    let here = industries_in(game, c);
    let month = game.calendar.month;
    for k in 0..3 {
        let (x, y) = (o.x + 257.0, o.y + 54.0 + k as f32 * 34.0);
        let (title, about, color) = match here.get(k) {
            Some(&i) => {
                let pr = &game.producers[n + i];
                let yearly = money(pr.yearly(month));
                let about = match pr.holder {
                    None if !game.level().train_table && !game.auction_waits(i) => {
                        format!("Buy: {}, YRev: {yearly}", money(game.industry_value(i)))
                    }
                    _ => format!("Profit: {}, YRev: {yearly}", money(pr.share[2] - pr.price)),
                };
                (game.world.industry_types[game.world.industries[i].ty].name.clone(), about, pr.holder.map_or(WHITE, ui::owner_color))
            }
            None if k < lots(game, c) => ("Empty lot".into(), "Build a new industry here".into(), WHITE),
            None => ("City too small".into(), String::new(), Color::from_rgba(128, 128, 128, 255)),
        };
        line(&title, x, y + 12.0, Face::Bold, color);
        small(&about, x, y + 24.0);
    }
}

fn draw_upgrade(game: &Game, what: Subject, tex: &mut UiTex) {
    let o = rect();
    let Some((p, Some(s))) = place_of(game, what) else { return };
    frame(tex, icon_of(game, city_of(game, p).unwrap_or(p)), &game.station_label(s), None, WHITE);
    group(tex, Rect::new(o.x + 59.0, o.y + 49.0, 376.0, 30.0));
    group(tex, Rect::new(o.x + 59.0, o.y + 79.0, 376.0, 89.0));
    let x = o.x + 64.0;
    let row = |k: usize| o.y + 96.0 + k as f32 * 16.0;
    let size = game.net.stations[s].size;
    line(&format!("This stop is a {}.", game.net.stations[s].def.name), x, row(0), Face::Normal, WHITE);
    let Some(next) = game.world.depots.sized(size + 1) else {
        line("This depot is fully upgraded!", x, row(1), Face::Normal, WHITE);
        return;
    };
    let after = line(&format!("Upgrade to {}: ", next.name), x, row(1), Face::Normal, WHITE);
    line(&money(game.station_cost(0, next.build_cost)), after, row(1), Face::Italic, WHITE);
    let gains = if size == 1 {
        ["+50% car load/unload speed", "+25% passengers and mail revenue"]
    } else {
        ["+100% load/unload speed", "+50% passengers and mail revenue"]
    };
    for (k, g) in gains.into_iter().enumerate() {
        line(g, x, row(2 + k), Face::Normal, WHITE);
    }
}

fn draw_build(game: &Game, what: Subject, tex: &mut UiTex) {
    let o = rect();
    let Some(c) = place_of(game, what).and_then(|(p, _)| city_of(game, p)) else { return };
    frame(tex, icon_of(game, c), &format!("{} - Build Industry", game.world.cities[c].name), None, WHITE);
    group(tex, Rect::new(o.x + 59.0, o.y + 49.0, 376.0, 119.0));
}
