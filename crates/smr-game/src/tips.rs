//! Tooltips: what the original says of its controls, and how it
//! shows that. While it draws, a window names the control under the pointer ([`over`]); the one
//! named last is shown when the frame is done ([`show`]), so it lies over everything and is not
//! in the picture behind a window that asks something.

use crate::pace::get_time;
use crate::reports::wrap;
use crate::ui::{self, Face, Fill, UiTex, act};
use crate::{is_mouse_button_down, is_mouse_button_pressed, keys, money};
use macroquad::prelude::*;
use smr_game::lang;
use smr_game::world::Difficulty;
use std::borrow::Cow;
use std::cell::RefCell;

type Text = Cow<'static, str>;

/// A yellow name with the key of its command (`KeyMap.xml`), and the rest in white; `<I>` at the
/// start of a line makes it slanted.
#[derive(Clone, PartialEq)]
pub struct Tip {
    name: Text,
    command: &'static str,
    text: Text,
    /// The name says what cannot be done, in red.
    refused: bool,
}

const fn named(name: &'static str, command: &'static str, text: &'static str) -> Tip {
    Tip { name: Cow::Borrowed(name), command, text: Cow::Borrowed(text), refused: false }
}

/// White text only.
pub const fn says(text: &'static str) -> Tip {
    named("", "", text)
}

/// For a control that has none.
pub const NOTHING: Tip = says("");

pub fn owned(text: &str) -> Tip {
    made(String::new(), text.to_owned())
}

fn made(name: String, text: impl Into<Text>) -> Tip {
    Tip { name: name.into(), command: "", text: text.into(), refused: false }
}

/// The main screen's button for `action` ([`ui::act`]); `speed`: 0 half, 1 normal, 2 fast.
pub fn button(action: usize, speed: usize, paused: bool) -> Tip {
    match action {
        act::BUY => named("Buy Train", "BuyTrain", "Purchases a new locomotive."),
        act::STATION => named("Build Depot", "BuildDepot", "Builds a new train station along track you own."),
        act::TRACK => named("Lay Track", "ToggleBuildTrackScreen", "Lays railroad track."),
        act::PARALLEL => named("Double-Track", "DoubleTrack", "Adds an additional track alongside your existing track."),
        act::CENTER => named("Reset Camera Position", "ResetCameraPosition", "Centers the camera to the original view angle."),
        act::LOG => {
            named("View Event Log", "ShowEventLog", "Displays the list of chat messages and events that have occurred during the game.")
        }
        act::CITY => named("Go To City", "JumpToCity", "Brings up a list of cities in this map that you can zoom to."),
        // ours, where the original has Chat; the name is that of its tool
        act::SIGNAL => named("Drop Signal", "", "Places a signal on track you own."),
        act::CYCLE => named(
            "Game Speed",
            "CycleGameSpeed",
            match speed {
                0 => "Currently set at half speed.  Click to set to normal speed.",
                1 => "Currently set at normal speed.  Click to set to double speed.",
                _ => "Currently set at double speed.  Click to set to half speed.",
            },
        ),
        act::PAUSE => named("Pause", "Pause", if paused { "Click to unpause the game." } else { "Click to pause the game." }),
        act::SAVE => named("Game Menu", "ToggleGameMenu", "Click for the Game Menu"),
        act::FINANCE => report(0),
        act::MARKET => report(1),
        act::GOALS => report(2),
        act::TRAINS => report(3),
        act::GOODS => report(4),
        act::INDUSTRIES => report(5),
        act::PATENTS => report(6),
        _ => NOTHING,
    }
}

/// The two lists over the minimap.
pub const TRAIN_LIST: Tip = says("Trains");
pub const GOODS_LIST: Tip = says("Goods");
/// Their rows, since 1.1.
pub const LISTED_GOOD: Tip = named("Left Click to Select This Good", "", "");

pub fn listed_train(about: String) -> Tip {
    made("Left Click to Select This Train".into(), about)
}

/// The buttons of the seven reports and their tabs, in their order.
pub fn report(k: usize) -> Tip {
    match k {
        0 => named("Finance Report", "ToggleFinancialReport", "Opens the financial report, which details your revenue and expenses."),
        1 => named(
            "Competition Report",
            "ToggleCompetitionReport",
            "Opens the competition report, which measures you against your competition.",
        ),
        2 => named(
            "Victory Screen",
            "ToggleVictoryReport",
            "Opens the victory screen, which lists scenario victory conditions and your current completion status.",
        ),
        3 => named(
            "Trains Report",
            "ToggleTrainsReport",
            "Opens the trains report, which enumerates each of your trains and details its profitability and efficiency.",
        ),
        4 => {
            named("Goods Report", "ToggleGoodsReport", "Opens the goods report, which details the value of goods and who is shipping them.")
        }
        5 => named(
            "Industries Report",
            "ToggleIndustriesReport",
            "Opens the industries report, which details the function and profitability of any industries you own.",
        ),
        _ => named(
            "Patents Report",
            "TogglePatentsReport",
            "Opens the patents report, which details the function and holder of any patents that have been auctioned off.",
        ),
    }
}

/// The heads of the trains' list: Money, Maint., Wait.
pub const SORT: [Tip; 3] =
    [says("Sort trains by revenue."), says("Sort trains by maintenance cost."), says("Sort trains by efficiency (% time waiting).")];
/// The buttons under a train in its report.
pub const REPORT_SCRAP: Tip = named("Scrap train", "", "Destroy this train and eliminate its route.");
pub const REPORT_CUSTOMIZE: Tip = named("Customize train", "", "Change train color, paint scheme, and logo.");
pub const REPORT_UPGRADE: Tip = named("Upgrade train", "", "Replace this train's engine with a different engine.");
pub const REPORT_VIEW: Tip = named("View train", "", "Exit this screen and view this train's current position.");
pub const REPORT_ROUTE: Tip = says("Edit this train's route.");
pub const REPORT_INDUSTRY: Tip = says("Exit and view the selected industry on the game map.");

/// The button by a railroad's name.
pub const STOCKS: Tip = says("Click to show the stock buy/sell display for this player.");

/// Buying (or selling) a tenth of the railroad of `whose`; None = your own.
pub fn stock(buy: bool, whose: Option<&str>) -> Tip {
    let name = format!("{} 10% of {} stock.", if buy { "Purchase" } else { "Sell" }, whose.unwrap_or("your own"));
    // (the original's words are not quite the same for the two)
    made(
        name,
        match (buy, whose) {
            (true, None) => "If 100% of your stock is owned by another player,\nyou will be bought out and your game will end.",
            (false, None) => "If 100% of your stock is owned by another opponent,\nyou will be bought out and your game will end.",
            (true, _) => "If 100% of a player's stock is owned by another player,\nthey will be bought out and their game will end.",
            (false, _) => "If 100% of a player's stock is owned by another player,\nthey will be bought out and their game will end",
        },
    )
}

/// The auction's window.
pub const MINIMIZE: Tip = named("Minimize Auction", "", "Minimizes auction window to an event icon on the upper left of the screen.");
pub const GO_TO_INDUSTRY: Tip = named("Go To Industry", "", "Center camera on the industry up for auction");

pub const PLACE_BID: Tip = named("Bid", "", "Places a bid on the item being auctioned.");

pub fn bid(more: i64) -> Tip {
    made(format!("Bid +{}", money(more)), format!("Increases the current high bid by {}", money(more)))
}

/// The slide-out panel of a train.
pub const TRAIN_REPORT: Tip = says("Get a report on this train's efficiency and profitability.");
pub const TRAIN_ROUTE: Tip = says("Modify this train's route or cargo consist.");
pub const TRAIN_ENGINE: Tip = says("Replace this train's engine with a different engine.");
pub const TRAIN_SCRAP: Tip = named("Scrap Train", "DeleteSelectedObject", "Destroy this train and eliminate its route.");
pub const TRAIN_RENAME: Tip = says("Rename this train.\n<I>Available only for record-holding 'special' trains");
pub const TRAIN_CUSTOMIZE: Tip = named("Customize Train", "CustomizeSelectedTrain", "Change train color, paint scheme, and logo.");
pub const TRAIN_LOCK: Tip = named("Lock Camera To Train", "LockCameraToTrain", "Locks the camera to this train.");

/// The slide-out panel of track, yours or not.
pub fn sell_track(mine: bool) -> Tip {
    if mine {
        named("Sell Track", "DeleteSelectedObject", "Remove this track and sell the scrap materials.")
    } else {
        says("Can't sell this track.")
    }
}

/// The slide-out panel of a place: its station, its lots and its goods.
pub const DEPOT_UPGRADE: Tip = says("Upgrade your station in this city.");
pub const DEPOT_NONE: Tip = says("Can't upgrade here!\nYou don't have a depot in this city.");
pub const DEPOT_INDUSTRY: Tip = says("Can't upgrade here!\nYou can't upgrade an outlying industry.");
pub const DEPOT_ANNEX: Tip = says("Can't upgrade here!\nYou can't upgrade an annex to an outlying industry.");
pub const LOT_FREE: Tip = says("Build a new industry in this lot.");
pub const LOT_NONE: Tip = says("Can't build a new industry here!\nThe city is too small. Deliver goods\nto this city to help it grow.");
pub const LOT_AUCTION: Tip = says("Start an auction for ownership of this industry.");
pub const LOT_YOURS: Tip = says("View a report on this industry's profitability.");
/// Its two further pages.
pub const PAGE_BACK: Tip = says("Return to the main city selection display");
pub const PAGE_LEVEL: Tip = says("Upgrade your current station to this level.");

pub fn supplies(good: &str) -> Tip {
    made(String::new(), format!("supplies {good}"))
}

pub fn demands(good: &str) -> Tip {
    made(String::new(), format!("demands {good}"))
}

/// A new industry for `cost`: the first good it turns into its first, or all it takes.
pub fn new_industry(name: &str, cost: i64, takes: &[&str], makes: &[&str]) -> Tip {
    let goods = match (takes, makes) {
        ([], _) => String::new(),
        ([a, ..], [b, ..]) => format!("{name} converts {a}->{b}"),
        _ => format!("{name} demands  {}", takes.join(", ")),
    };
    made(
        String::new(),
        format!(
            "Build a new {name} in this city for {}.\n{goods}\n\nOwning an industry provides additional revenue\nfor each delivery of a good that it accepts,\nincluding goods delivered by other players.",
            money(cost)
        ),
    )
}

/// One of the kind stands in the city.
pub fn industry_stands(name: &str) -> Tip {
    Tip { refused: true, ..made(format!("Can't build {name} here"), "Industry already exists.") }
}

/// The route screen: a good that can be loaded, and a car of the train there.
pub fn add_car(good: &str) -> Tip {
    made(String::new(), format!("Click to add a {good} car at this stop."))
}

pub fn remove_car(good: &str) -> Tip {
    made(String::new(), format!("Click to remove {good} car from this stop."))
}

/// The engine hall: "<", ">", Select, Cancel, Find... (ours).
pub const HALL: [Tip; 5] = [
    says("Previous Train"),
    says("Next Train"),
    says("Select this engine to purchase"),
    says("Cancel out of this screen and decline to purchase the engine"),
    says("Find an engine by name, year, speed, price or profit on this route"),
];

/// The scenario setup.
pub const PREVIOUS: Tip = says("Previous scenario");
pub const NEXT: Tip = says("Next scenario");
pub const START_YEAR: Tip = says("Determines the date you'd like this scenario to begin.");
pub const END_YEAR: Tip = says("Determines the date you'd like this scenario to end.");
pub const RIVALS: Tip = says("Number of AI Players:");
pub const RANDOM_LAND: Tip = says("If enabled, the terrain will be randomly generated.");
pub const RANDOM_CITIES: Tip = says("If enabled, the cities will be randomly distributed.");
pub const LAUNCH: Tip = says("Launch scenario.");
pub const TO_MAIN_MENU: Tip = says("Cancel and return to main menu.");
/// Easy and Medium (`Text.ini`, `ROUTINGDIFFICULTYDESC`).
pub const ROUTING: [Tip; 2] = [
    says(
        "Trains will keep moving.  If another train is blocking the way, the train with the highest priority will move unheeded.  The train with the lower priority will slow down and allow the other trains to pass through them.",
    ),
    says(
        "Trains will stop if there are any other trains blocking the way to their destination.  If they wait for too long, the trains will pass through each other.",
    ),
];

pub fn difficulty(d: &Difficulty) -> Tip {
    if d.train_table {
        return says("Train table mode.\nBuild your dream train layout with no restrictions!");
    }
    let part = |v: f32| (v * 100.0).round();
    let text = format!(
        "Starting cash: {}\nStarting shares of stock: {}\nTrack Cost: {}%\nTrain Cost: {}%\nTrain Maintenance: {}%\nDelivery Revenue: {}%",
        money(d.starting_cash),
        d.starting_stock,
        part(d.track_cost),
        part(d.train_cost),
        part(d.train_maint),
        part(d.delivery_earn)
    );
    made(String::new(), text)
}

/// The key a command is on.
fn key(command: &str) -> Option<String> {
    if command == "ToggleGameMenu" {
        return Some("Escape".into());
    }
    let &(_, _, id, ctrl, _) = keys::COMMANDS.iter().find(|c| c.0 == command)?;
    keys::bound(id, ctrl).filter(|c| c.key != KeyCode::Unknown).map(keys::shown)
}

/// The tip on the screen, or the one a click has sent away.
struct Shown {
    of: Rect,
    tip: Tip,
    /// Where the pointer came onto the control: the tip does not follow it.
    at: Vec2,
    /// Its last move, and when.
    mouse: Vec2,
    moved: f64,
    gone: bool,
}

thread_local! {
    static NAMED: RefCell<Option<(Rect, Tip)>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

/// The control at `r`, grey or not, has this tip.
pub fn over(r: Rect, mouse: Vec2, tip: Tip) {
    crate::monkey::spot(r);
    if r.contains(mouse) {
        NAMED.set(Some((r, tip)));
    }
}

/// A window lies over all that was named before.
pub fn none() {
    NAMED.set(None);
}

/// At the end of a frame. The tip comes at once; a click sends it away until the pointer has left
/// the control, and so do 100 seconds without a move.
pub fn show(mouse: Vec2, tex: &mut UiTex) {
    let Some((of, tip)) = NAMED.take() else { return SHOWN.set(None) };
    let held = [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
        .into_iter()
        .any(|b| is_mouse_button_down(b) || is_mouse_button_pressed(b));
    let now = get_time();
    // a control whose words change under the pointer is still the same one
    let same = |s: &Shown| s.of == of && (s.tip == tip || !tip.name.is_empty() && s.tip.name == tip.name);
    let (at, moved, gone) = match SHOWN.take().filter(same) {
        Some(s) => (s.at, if s.mouse == mouse { s.moved } else { now }, s.gone),
        // none comes while a button is held
        None if held => return,
        None => (mouse, now, false),
    };
    let gone = gone || held || now - moved > 100.0;
    if !gone {
        draw(&tip, at, tex);
    }
    SHOWN.set(Some(Shown { of, tip, at, mouse, moved, gone }));
}

fn draw(tip: &Tip, at: Vec2, tex: &mut UiTex) {
    const S: f32 = 14.0;
    let mut lines = Vec::new();
    let (name, text) = lang::both(&tip.name, &tip.text);
    if !name.is_empty() {
        let key = key(tip.command).map_or(String::new(), |k| format!(" ({k}) "));
        let color = if tip.refused { Color::from_rgba(255, 0, 0, 255) } else { Color::from_rgba(255, 255, 15, 255) };
        lines.push((format!("{name}{key}"), color, Face::Normal));
    }
    for l in text.split('\n').filter(|_| !text.is_empty()) {
        let (l, face) = l.strip_prefix("<I>").map_or((l, Face::Normal), |l| (l, Face::Italic));
        match l {
            "" => lines.push((String::new(), WHITE, face)),
            _ => {
                let all = wrap(l, 480.0, S, face);
                let last = all.len() - 1;
                // (a broken line keeps the space it ends with)
                lines.extend(all.into_iter().enumerate().map(|(k, l)| (if k < last { l + " " } else { l }, WHITE, face)));
            }
        }
    }
    if lines.is_empty() {
        return;
    }
    // the shadow takes a pixel on every side of the letters
    let w = lines.iter().map(|l| ui::said(&l.0, S, l.2)).fold(0.0, f32::max) + 22.0;
    let h = lines.len() as f32 * 18.0 + 8.0;
    let place = place(at.round(), vec2(w, h), vec2(screen_width(), screen_height()));
    let r = Rect::new(place.x, place.y, w, h);
    draw_rectangle(r.x, r.y, r.w, r.h, ui::DARK);
    if let Some(t) = tex.tga("tooltip.tga") {
        let half = t.height() * 0.5;
        ui::nine(&t, Rect::new(0.0, half, t.width(), half), r, [7.0; 4], Fill::Stretch, Color::from_rgba(128, 128, 128, 216));
        ui::nine(&t, Rect::new(0.0, 0.0, t.width(), half), r, [3.0; 4], Fill::None, WHITE);
    }
    for (k, (s, color, face)) in lines.iter().enumerate() {
        let (x, y) = (r.x + 11.0, r.y + 17.0 + k as f32 * 18.0);
        ui::soft(s, x, y, *face, *color, ui::SHADE);
    }
}

/// Where a tip of this size goes for the pointer at `at`: under it, or
/// over it when there is more room, and all of it on the screen.
fn place(at: Vec2, size: Vec2, screen: Vec2) -> Vec2 {
    // what can be seen of the pointer's picture
    const POINTER: Vec2 = vec2(15.0, 22.0);
    let before = at - 1.0;
    let after = screen - 1.0 - (at + POINTER);
    let y = if after.y < size.y && after.y < before.y { before.y - size.y } else { at.y + POINTER.y + 1.0 };
    let x = if screen.x - before.x < size.x && after.x < before.x { at.x + POINTER.x + 1.0 - size.x } else { before.x };
    vec2(x, y).min(screen - size).max(Vec2::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tip_stays_on_the_screen() {
        let screen = vec2(800.0, 600.0);
        let at = |x: f32, y: f32| place(vec2(x, y), vec2(200.0, 40.0), screen);
        assert_eq!(at(100.0, 100.0), vec2(99.0, 123.0));
        // no room under the pointer, nor to its right
        assert_eq!(at(100.0, 590.0), vec2(99.0, 549.0));
        assert_eq!(at(700.0, 100.0), vec2(516.0, 123.0));
        assert_eq!(at(0.0, 0.0), vec2(0.0, 23.0));
    }

    #[test]
    fn a_new_industry_tells_what_it_does() {
        let text = |takes: &[&str], makes: &[&str]| new_industry("Mill", 250_000, takes, makes).text.lines().nth(1).unwrap().to_string();
        assert_eq!(text(&["Wood", "Pulp"], &["Paper"]), "Mill converts Wood->Paper");
        assert_eq!(text(&["Wood", "Pulp"], &[]), "Mill demands  Wood, Pulp");
        assert_eq!(text(&[], &["Paper"]), "");
    }

    #[test]
    fn every_command_of_a_tip_has_a_key() {
        let all = (0..=act::CYCLE).map(|a| button(a, 1, false)).chain([TRAIN_SCRAP, TRAIN_CUSTOMIZE, TRAIN_LOCK, sell_track(true)]);
        for t in all.filter(|t| !t.command.is_empty()) {
            assert!(key(t.command).is_some(), "{}", t.command);
        }
        assert!(button(act::CITY, 1, false).command == "JumpToCity" && key("JumpToCity").is_some_and(|k| k.contains('+')));
    }
}
