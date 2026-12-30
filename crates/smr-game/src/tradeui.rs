//! The railroads in the top right corner with their shares, and the auction window.

use crate::controls;
use crate::money;
use crate::pace::get_time;
use crate::{is_mouse_button_down, tips};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::stocks::SHARES;

use crate::reports::{self, S};
use crate::ui::{self, Face, Fill, UiTex};

/// What a click on these windows (or a railroad plate) lands on.
#[derive(Clone, Copy)]
pub enum TopButton {
    North,
    /// A railroad plate: shows or hides that railroad's shares under it.
    Plate(usize),
    Buy(usize),
    Sell(usize),
    Raise(i64),
    /// The camera goes to the industry sold (`IF_AUCTION_GOTO`).
    AuctionGoto,
    /// The window becomes an icon at the top left, or comes back (`IF_AUCTION_MINIMIZE`).
    AuctionSmall(bool),
    /// Elsewhere on a window: the click goes no further.
    Window,
}

pub type Buttons = Vec<(Rect, TopButton)>;

/// White or coloured on the picture behind, with the theme's shadow; `right` = where it ends.
fn shaded(s: &str, right: f32, base: f32, c: Color) {
    let x = (right - ui::said(s, S, Face::Bold)).round();
    ui::dropped(s, x, base, S, Face::Bold, c, ui::SHADE);
}

/// The railroads in the top right corner (a row): name, worth and a
/// button that opens the "Stocks" part: ten shares in their holders' colours, Sell and Buy over
/// their prices.
pub fn draw_plates(game: &Game, tex: &mut UiTex, open: &[bool], mouse: Vec2, out: &mut Buttons) -> f32 {
    let live: Vec<usize> = (0..game.players.len()).filter(|&p| !game.players[p].out).collect();
    let shown = |p: usize| open.get(p) == Some(&true) && p < game.companies.len();
    // as wide as the longest name or worth with its button, or the two trade buttons
    let wide = |p: usize| ui::said(&game.players[p].name, S, Face::Bold).max(ui::said(&money(game.net_worth(p)), S, Face::Bold));
    let trade = ui::push_width("Sell") + ui::push_width("Buy") - 15.0;
    let name = live.iter().map(|&p| wide(p)).fold(if live.iter().any(|&p| shown(p)) { trade } else { 0.0 }, f32::max) + 17.0;
    let right = screen_width() - 10.0;
    let left = right - name;
    // many railroads (ours) stand closer together
    let (row, line) = if live.len() > 6 { (36.0, 11.0) } else { (50.0, 18.0) };
    let height: f32 = live.iter().map(|&p| if shown(p) { row + 57.0 } else { row }).sum();
    let back = Rect::new(left - 31.0, 34.0, name + 41.0, height + 16.0);
    let mut rows = Vec::new();
    reports::skin(tex, "mainingame/Tint_box.tga", back, [33.0, 16.0, 0.0, 22.0], Fill::Stretch, WHITE);
    let mut y = 56.0;
    for (k, &p) in live.iter().enumerate() {
        let on = shown(p);
        let b = Rect::new(right - 16.0, y - 8.0, 16.0, 16.0);
        let over = b.contains(mouse);
        if let Some(t) = tex.tga("mainingame/Int_ExpandContract.tga") {
            let row = if !over {
                0.0
            } else if is_mouse_button_down(MouseButton::Left) {
                32.0
            } else {
                16.0
            };
            draw_texture_ex(
                &t,
                b.x,
                b.y,
                WHITE,
                DrawTextureParams { source: Some(Rect::new(if on { 16.0 } else { 0.0 }, row, 16.0, 16.0)), ..Default::default() },
            );
        }
        tips::over(b, mouse, tips::STOCKS);
        rows.push((b, TopButton::Plate(p)));
        shaded(&game.players[p].name, right - 16.0, y + 4.0, ui::owner_color(p));
        shaded(&money(game.net_worth(p)), right - 16.0, y + 20.0, WHITE);
        if on {
            stocks(game, p, right, y, mouse, &mut rows);
        }
        y += if on { row + 57.0 } else { row };
        if k + 1 < live.len()
            && let Some(t) = tex.tga("mainingame/Divider.tga")
        {
            ui::tile(&t, Rect::new(0.0, 0.0, t.width(), 2.0), Rect::new(left + 5.0, y - line, name - 10.0, 2.0), WHITE);
        }
    }
    rows.push((back, TopButton::Window));
    out.extend(rows);
    back.x
}

fn stocks(game: &Game, p: usize, right: f32, y: f32, mouse: Vec2, out: &mut Buttons) {
    let left = right - 130.0;
    let label = "Stocks";
    ui::say(label, ui::middle(label, 10.0, Face::Normal, left - 3.0, 133.0), y + 32.0, 10.0, Face::Normal, WHITE);
    let shares = game.holders(p).map(ui::owner_color).chain(std::iter::repeat(Color::from_rgba(192, 192, 192, 255))).take(SHARES as usize);
    let mut x = left + 1.0;
    for (k, c) in shares.enumerate() {
        // ten of them in 128 px: the spare pixels go to the first ones
        let w = if k == 0 {
            11.0
        } else if k < 7 {
            10.0
        } else {
            9.0
        };
        draw_rectangle(x, y + 35.0, w, 2.0, c);
        x += w + 3.0;
    }
    let buy = ui::push_before(right - 3.0, y + 44.0, "Buy");
    let wide = ui::push_width("Sell") - 6.0;
    let sell = Rect::new(left.min(buy.x - 6.0 - wide), buy.y, wide, buy.h);
    let [can_sell, can_buy] = game.trade_open(p);
    ui::button_if(sell, "Sell", can_sell, mouse);
    ui::button_if(buy, "Buy", can_buy, mouse);
    for (b, v) in [(sell, game.companies[p].sell_price()), (buy, game.share_cost(p))] {
        let s = money(v);
        ui::text_shadow(&s, ui::middle(&s, S, Face::Bold, b.x, b.w), y + 77.0, S, WHITE);
    }
    if can_buy {
        out.push((buy, TopButton::Buy(p)));
    }
    if can_sell {
        out.push((sell, TopButton::Sell(p)));
    }
    let whose = (p != game.actor).then_some(game.players[p].name.as_str());
    tips::over(buy, mouse, tips::stock(true, whose));
    tips::over(sell, mouse, tips::stock(false, whose));
}

/// The auction's icon at the top left while its window is away, with what is sold and the time left.
pub fn draw_auction_icon(game: &Game, tex: &mut UiTex, mouse: Vec2, y: f32, out: &mut Buttons) {
    let Some(a) = &game.auction else { return };
    let r = Rect::new(16.0, y, 32.0, 32.0);
    // column 8 of the alert icons; the second row is the lit one
    if let Some(t) = tex.tga("mainingame/alerts/Int_Alert_Icons.tga") {
        let row = if r.contains(mouse) { 32.0 } else { 0.0 };
        draw_texture_ex(
            &t,
            r.x,
            r.y,
            WHITE,
            DrawTextureParams { source: Some(Rect::new(8.0 * 32.0, row, 32.0, 32.0)), ..Default::default() },
        );
    }
    let what = match a.patent {
        Some(k) => format!("{} Patent", game.world.patents[k].name),
        None => game.producers[game.world.cities.len() + a.industry].name.clone(),
    };
    // to the nearest second here, cut off in the window
    ui::text_shadow(format!("Auction: {what} ({} sec)", (a.ticks as f32 * 0.25).round_ties_even()), r.x + 38.0, r.y + 14.0, S, WHITE);
    let (bid, by) = if a.led { ("Current Bid: ", ui::owner_color(a.leader)) } else { ("Asking Price: ", WHITE) };
    ui::text_shadow(bid.to_string(), r.x + 38.0, r.y + 32.0, S, WHITE);
    let who = if a.led { format!("{} {}", money(a.bid), game.players[a.leader].name) } else { money(a.bid) };
    ui::text_shadow(who, r.x + 38.0 + ui::measure(bid, S), r.y + 32.0, S, by);
    out.push((r, TopButton::AuctionSmall(false)));
}

/// Where the auction's window stands: at the right edge until it is moved.
pub fn auction_at() -> Rect {
    let r = Rect::new(screen_width() - 316.0, (screen_height() - 520.0).clamp(0.0, 475.0), 310.0, 514.0);
    crate::hold::moved(crate::windows::AUCTION, r)
}

/// The auction window at the right edge: the lot's picture, over it for
/// three seconds whoever has just bid and the clock, then the lot, the bid and the buttons.
/// `last` = the bid seen before and when its face goes.
pub fn draw_auction(game: &Game, tex: &mut UiTex, mouse: Vec2, last: &mut (i64, f64), out: &mut Buttons) {
    let Some(a) = &game.auction else { return };
    let (title, name, about, picture) = match a.patent {
        Some(k) => {
            let p = &game.world.patents[k];
            ("Patent Auction", format!("{} Patent", p.name), p.brief.as_str(), &p.image)
        }
        None => {
            let kind = &game.world.industry_types[game.world.industries[a.industry].ty];
            ("Industry Auction", game.producers[game.world.cities.len() + a.industry].name.clone(), "", &kind.auction)
        }
    };
    let r = auction_at();
    ui::window(r, title);
    // the game has the keys until something in it is clicked
    crate::focus::shy();
    // the rest was laid out in a frame 3 px wider all around
    let r = Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0);
    let small = Rect::new(r.x + 267.0, r.y + 8.0, 24.0, 18.0);
    ui::button_if(small, "-", true, mouse);
    tips::over(small, mouse, tips::MINIMIZE);
    // the picture, 256 px, in its frame
    reports::skin(
        tex,
        "auction/Auc_WinInner.tga",
        Rect::new(r.x + 22.0, r.y + 53.0, 272.0, 274.0),
        [8.0, 9.0, 8.0, 9.0],
        Fill::Tile,
        WHITE,
    );
    let pic = Rect::new(r.x + 30.0, r.y + 62.0, 256.0, 256.0);
    let fit = || DrawTextureParams { dest_size: Some(vec2(pic.w, pic.h)), ..Default::default() };
    if let Some(t) = picture.as_ref().and_then(|p| tex.get(p)) {
        draw_texture_ex(&t, pic.x, pic.y, WHITE, fit());
    }
    if a.led && a.bid != last.0 {
        *last = (a.bid, if last.0 > 0 && last.0 < a.bid { get_time() + 3.0 } else { 0.0 });
    }
    if get_time() < last.1 {
        draw_rectangle(pic.x, pic.y, pic.w, pic.h, ui::owner_color(a.leader));
        let who = &game.players[a.leader].name;
        let file = game.world.portraits.iter().find(|x| &x.0 == who).or(game.world.portraits.first()).map(|x| x.2.clone());
        if let Some(t) = file.and_then(|f| tex.get(&f)) {
            draw_texture_ex(&t, pic.x, pic.y, WHITE, fit());
        }
    }
    if let Some(t) = tex.get("win_clock.tga") {
        draw_texture(&t, pic.x + 182.0, pic.y + 182.0, WHITE);
    }
    let left = (a.ticks / 4).to_string();
    ui::dropped(&left, ui::middle(&left, 32.0, Face::Normal, pic.x + 214.0, 0.0), pic.y + 224.0, 32.0, Face::Normal, BLACK, ui::SHADE);
    let centred = |s: &str, base: f32, size: f32, face: Face, soft: bool, c: Color| {
        let x = ui::middle(s, size, face, r.x, r.w);
        if soft { ui::soft(s, x, r.y + base, face, c, ui::SHADE) } else { ui::dropped(s, x, r.y + base, size, face, c, ui::SHADE) }
    };
    let lines = reports::wrap(&name, 272.0, S, Face::Bold);
    for (k, l) in lines.iter().enumerate() {
        centred(l, 351.0 + 16.0 * (k as f32 - (lines.len() as f32 - 1.0) * 0.5), S, Face::Bold, true, WHITE);
    }
    for (k, l) in reports::wrap(about, 272.0, S, Face::Normal).iter().enumerate() {
        centred(l, 379.0 + 16.0 * k as f32, S, Face::Normal, false, WHITE);
    }
    centred(if a.led { "Current Bid" } else { "Asking Price" }, 415.0, S, Face::Normal, true, WHITE);
    centred(&money(a.bid), 446.0, 32.0, Face::Normal, false, WHITE);
    if a.led {
        centred(&game.players[a.leader].name, 467.0, S, Face::Normal, true, ui::owner_color(a.leader));
    } else {
        centred("No bid yet", 467.0, S, Face::Normal, true, WHITE);
    }
    // the buttons in a row in the middle; the last looks at the industry. Until someone bids there
    // is one, for the asking price (since 1.1)
    let steps = if a.led {
        [10_000, 50_000].map(|v| (v, format!("+{}", money(v)), tips::bid(v))).to_vec()
    } else {
        vec![(10_000, "Place Bid".to_string(), tips::PLACE_BID)]
    };
    let go = a.patent.is_none();
    let wide = steps.iter().map(|s| ui::push_width(&s.1)).sum::<f32>() + if go { 27.0 } else { 0.0 };
    let mut x = (r.x + (r.w - wide) * 0.5).round();
    let mut mine = vec![(small, TopButton::AuctionSmall(true))];
    for (v, label, tip) in steps {
        let w = ui::push_width(&label);
        let b = controls::tall(Rect::new(x + 3.0, r.y + 479.0, w - 6.0, 18.0));
        ui::button_if(b, &label, true, mouse);
        tips::over(b, mouse, tip);
        mine.push((b, TopButton::Raise(v)));
        x += w;
    }
    if go {
        let b = Rect::new(x, r.y + 474.0, 27.0, 27.0);
        crate::monkey::spot(b);
        if let Some(t) = tex.tga("mainingame/Int_MinimapButtons.tga") {
            let (w, h) = (t.width() / 14.0, t.height() / 4.0);
            let row = if !b.contains(mouse) {
                0.0
            } else if is_mouse_button_down(MouseButton::Left) {
                2.0
            } else {
                1.0
            };
            draw_texture_ex(
                &t,
                b.x + (27.0 - w) * 0.5,
                b.y + (27.0 - h) * 0.5,
                WHITE,
                DrawTextureParams { source: Some(Rect::new(2.0 * w, row * h, w, h)), ..Default::default() },
            );
        }
        tips::over(b, mouse, tips::GO_TO_INDUSTRY);
        mine.push((b, TopButton::AuctionGoto));
    }
    mine.push((r, TopButton::Window));
    // it lies over the railroads' plates
    out.splice(0..0, mine);
}

/// The minimap has north (+Y) at the top. Bearings increase clockwise from there.
fn bearing(yaw: f32) -> f32 {
    (std::f32::consts::FRAC_PI_2 - yaw).rem_euclid(std::f32::consts::TAU)
}

pub fn compass(right: f32, yaw: f32, mouse: Vec2, out: &mut Buttons) {
    let c = vec2((right - 48.0).floor(), 90.0);
    let rect = Rect::new(c.x - 39.0, c.y - 39.0, 78.0, 78.0);
    let brass = Color::from_rgba(213, 171, 95, 255);
    let ivory = Color::from_rgba(255, 244, 207, 255);
    draw_circle(c.x, c.y + 2.0, 40.0, Color::from_rgba(28, 16, 8, 175));
    draw_circle(c.x, c.y, 39.0, if rect.contains(mouse) { ivory } else { brass });
    draw_circle(c.x, c.y, 36.5, Color::from_rgba(28, 38, 40, 250));
    for (i, label) in ["N", "E", "S", "W"].iter().enumerate() {
        let angle = i as f32 * std::f32::consts::FRAC_PI_2;
        let p = c + vec2(angle.sin(), -angle.cos()) * 28.0;
        ui::typed(
            label,
            p.x - ui::typed_width(label, 13.0, Face::Bold) * 0.5,
            p.y + 4.5,
            13.0,
            Face::Bold,
            if i == 0 { GOLD } else { ivory },
        );
    }
    let (x, y) = bearing(yaw).sin_cos();
    let tip = vec2(x, -y) * 21.0;
    let side = vec2(y, x) * 5.0;
    draw_triangle(c - side, c + side, c - tip, brass);
    draw_triangle(c - side, c + side, c + tip, Color::from_rgba(244, 75, 49, 255));
    draw_circle(c.x, c.y, 3.0, ivory);
    tips::over(rect, mouse, tips::says("Click to face north"));
    out.push((rect, TopButton::North));
}

#[test]
fn camera_bearings_follow_the_minimap() {
    for (yaw, heading) in [(90.0_f32, 0.0), (0.0, 90.0), (-90.0, 180.0), (180.0, 270.0), (720.0, 90.0)] {
        assert!((bearing(yaw.to_radians()).to_degrees() - heading).abs() < 0.001);
    }
}
