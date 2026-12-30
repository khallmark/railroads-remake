//! The page "Right Now" of the rules of a running game (ours): what happens at once, whatever is
//! done with the window afterwards.

use crate::droplist::Boxes;
use crate::tips;
use crate::ui::{self, Face, UiTex};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::lang::{filled, tr};
use smr_game::players::money;
use smr_game::producers::Owner;

const LINE: f32 = 40.0;
const LEVELS: [&str; 4] = ["Village", "Town", "City", "Metropolis"];
const SIZES: [&str; 3] = ["Small", "Medium", "Large"];
const ROUTING: [&str; 2] = ["Easy", "Medium"];
/// World ticks a frame of skipping may take, in seconds.
const WORK: f64 = 0.03;

#[derive(Default)]
pub struct Now {
    /// The railroad, the city and the industry that the buttons are for.
    who: usize,
    city: usize,
    industry: usize,
    said: String,
    /// Ticks still to skip, and all of them.
    skip: (u32, u32),
}

impl Now {
    /// The page in `p`; `idle` is the mouse for all but the lists that are down.
    pub fn show(&mut self, tex: &mut UiTex, boxes: &mut Boxes, p: Rect, g: &mut Game, idle: Vec2, mouse: Vec2, press: bool) {
        if self.skip.0 > 0 {
            self.go_on(g);
        }
        let busy = self.skip.0 > 0;
        let cities = g.world.cities.len();
        let row = |k: usize| p.y + 4.0 + k as f32 * LINE;
        let at = |x: f32, k: usize, w: f32| Rect::new(p.x + x, row(k) + 3.0, w, 19.0);
        let label = |s: &str, k: usize| ui::bright(s, p.x + 6.0, row(k) + 18.0);
        let text = |s: &str, x: f32, k: usize| ui::soft(s, p.x + x, row(k) + 18.0, Face::Normal, WHITE, ui::SHADE);
        let hit = |r: Rect, name: &str, live: bool, about: &'static str| {
            ui::button_if(r, name, live && !busy, idle);
            tips::over(r, idle, tips::says(about));
            live && !busy && press && r.contains(idle)
        };
        // the railroad and what it has
        let playing: Vec<usize> = (0..g.players.len()).filter(|&k| !g.players[k].out).collect();
        self.who = if playing.contains(&self.who) { self.who } else { 0 };
        label("Railroad", 0);
        let names = playing.iter().map(|&k| if k == 0 { "You".to_string() } else { g.players[k].name.clone() }).collect();
        boxes.one(
            tex,
            Rect::new(p.x + 110.0, row(0), 230.0, ui::COMBO),
            names,
            playing.iter().position(|&k| k == self.who).unwrap_or(0),
            !busy,
            mouse,
        );
        let who = self.who;
        let trains = g.trains.iter().filter(|t| t.owner == who).count();
        text(&format!("{}: {}    {}: {trains}", tr("Cash"), tr(&money(g.players[who].cash)), tr("Trains")), 356.0, 0);
        label("Cash", 1);
        for (k, by) in [-1_000_000, -100_000, 100_000, 1_000_000, 10_000_000].into_iter().enumerate() {
            let name = if by < 0 { format!("- {}", tr(&money(-by))) } else { format!("+ {}", tr(&money(by))) };
            if hit(at(110.0 + k as f32 * 124.0, 1, 116.0), &name, true, "Add cash or take it away.") {
                g.players[who].cash += by;
            }
        }
        label("Trains", 2);
        if hit(at(110.0, 2, 116.0), "Renew", trains > 0, "Makes all engines of this railroad as good as new.") {
            g.renew_trains(who);
            self.said = "All trains are as good as new.".into();
        }
        // the rivals
        label("Rivals", 3);
        if hit(
            at(110.0, 3, 116.0),
            "Add Rival",
            g.players.len() < smr_game::players::MAX_PLAYERS,
            "Adds a new rival with a depot in one of the cities.",
        ) {
            self.said = match g.new_rival() {
                Some(p) => filled("{} has joined the game.", tr(&g.players[p].name)),
                None => "There is no room for another rival.".into(),
            };
        }
        if hit(at(234.0, 3, 116.0), "Remove", who > 0, "Removes the selected railroad. Its shareholders are paid for their shares.") {
            self.said = filled("{} has left the game.", tr(&g.players[who].name));
            g.close_rival(who);
        } else if hit(at(358.0, 3, 116.0), "Take Over", who > 0, "Take over the selected railroad. If it is the last rival, you win.") {
            self.said = filled("You have taken over {}.", tr(&g.players[who].name));
            g.take_over(0, who);
        }
        // places
        label("City", 4);
        self.city = self.city.min(cities.saturating_sub(1));
        let names = g.world.cities.iter().map(|c| c.name.clone()).collect();
        boxes.one(tex, Rect::new(p.x + 110.0, row(4), 230.0, ui::COMBO), names, self.city, !busy && cities > 0, mouse);
        label("Industry", 5);
        let works: Vec<usize> = (0..g.producers.len()).filter(|&k| matches!(g.producers[k].owner, Owner::Industry(_))).collect();
        self.industry = self.industry.min(works.len().saturating_sub(1));
        let names = works.iter().map(|&k| g.producers[k].name.clone()).collect();
        boxes.one(tex, Rect::new(p.x + 110.0, row(5), 230.0, ui::COMBO), names, self.industry, !busy && !works.is_empty(), mouse);
        for (k, place) in [Some(self.city).filter(|_| cities > 0), works.get(self.industry).copied()].into_iter().enumerate() {
            let Some(place) = place else { continue };
            let level = g.producers[place].level as usize;
            let all: &[&str] = if k == 0 { &LEVELS } else { &SIZES };
            text(all.get(level).copied().unwrap_or(""), 356.0, 4 + k);
            if hit(at(440.0, 4 + k, 92.0), "Larger", level + 1 < all.len(), "Grows by one level right away.") {
                g.resize(place, true);
            }
            if hit(at(540.0, 4 + k, 92.0), "Smaller", level > 0, "Shrinks by one level right away.") {
                g.resize(place, false);
            }
            if hit(at(640.0, 4 + k, 150.0), "Fill Storage", true, "Fills its storage with everything it supplies.") {
                g.fill_store(place);
                self.said = filled("The storage of {} is full.", tr(&g.producers[place].name));
            }
        }
        // what happens
        label("News", 6);
        if hit(at(110.0, 6, 116.0), "News Event", true, "Starts an event that changes the prices of goods or shares.") {
            g.fire_event();
            self.said = "The newspaper appears when you close this window.".into();
        }
        if hit(at(234.0, 6, 116.0), "Mayor Offer", true, "A mayor offers cash to the first railroad that delivers the goods.") {
            self.said = if g.offer_mayor() { "You have an offer from a mayor." } else { "No mayor has an offer right now." }.into();
        }
        if hit(at(358.0, 6, 116.0), "Patent", g.auction.is_none(), "Puts a patent up for auction.") {
            g.offer_patent();
            self.said =
                if g.auction.is_some() { "The auction starts when you close this window." } else { "No patents are available right now." }
                    .into();
        }
        label("Time", 7);
        let year = g.calendar.turns * 12;
        for (k, (name, ticks)) in [
            ("Skip a Month", g.calendar.turns),
            ("Skip a Year", year),
            ("Skip 5 Years", 5 * year),
            ("Skip 10 Years", 10 * year),
            ("Skip 25 Years", 25 * year),
        ]
        .into_iter()
        .enumerate()
        {
            if hit(
                at(110.0 + k as f32 * 124.0, 7, 116.0),
                name,
                !g.goals.over,
                "Skips ahead in time. You won't bid in auctions or see news from that period.",
            ) {
                self.skip = (ticks, ticks);
                self.said.clear();
            }
        }
        label("Routing", 8);
        boxes.one(
            tex,
            Rect::new(p.x + 110.0, row(8), 116.0, ui::COMBO),
            ROUTING.map(String::from).to_vec(),
            usize::from(g.routing > 0),
            !busy,
            mouse,
        );
        let free = Rect::new(p.x + 240.0, row(8), ui::said("Unlimited money for you", 14., Face::Normal) + 34., 24.0);
        if press && !busy && free.contains(idle) {
            g.unlimited ^= true;
        }
        ui::check(tex, free, "Unlimited money for you", g.unlimited, idle);
        // what came of it
        let now = format!("{} {}", tr(MONTHS[(g.calendar.month as usize).clamp(1, 12) - 1]), g.calendar.year);
        text(&if self.said.is_empty() { now } else { format!("{now}: {}", tr(&self.said)) }, 110.0, 9);
        if busy {
            let way = Rect::new(p.x + 110.0, row(10), 612.0, 12.0);
            draw_rectangle(way.x - 1.0, way.y - 1.0, way.w + 2.0, way.h + 2.0, Color::new(0.0, 0.0, 0.0, 0.6));
            draw_rectangle(way.x, way.y, way.w * (1.0 - self.skip.0 as f32 / self.skip.1.max(1) as f32), way.h, ui::CHOSEN);
        }
    }

    /// Skips on for a frame.
    fn go_on(&mut self, g: &mut Game) {
        let began = std::time::Instant::now();
        while self.skip.0 > 0 && began.elapsed().as_secs_f64() < WORK {
            let steps = self.skip.0.min(4);
            self.skip.0 -= steps;
            if !g.skip(steps) {
                self.skip.0 = 0;
                self.said = "The game is over.".into();
            }
        }
    }

    /// Row `v` was taken in box `k` of the window: the page's own come first. What is left for others.
    pub fn took(&mut self, k: usize, v: usize, g: &mut Game) -> Option<(usize, usize)> {
        match k {
            0 => self.who = (0..g.players.len()).filter(|&k| !g.players[k].out).nth(v).unwrap_or(0),
            1 => self.city = v,
            2 => self.industry = v,
            3 => g.routing = v as u8,
            _ => return Some((k - 4, v)),
        }
        None
    }
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
