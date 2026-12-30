//! Stock market: every railroad has 10 shares of 10 %; prices move on
//! purchases and sales and every 16 ticks with the company's earnings. No dividends,
//! no bankruptcy; owning all 10 shares of a rival takes it over. What is paid is as in 1.1:
//! buying and selling at once gains nothing.

use crate::events::{Link, Page, Paper};
use crate::game::Game;
use crate::players::{MAX_PLAYERS, money};
use anyhow::{Result, bail, ensure};

/// Shares per company.
pub const SHARES: u32 = 10;
/// Starting price in $10 000 units.
pub const START_PRICE: f32 = 20.0;
/// Shares the founder holds at the start (Investor `iStartingStock`).
pub const START_STOCK: u32 = 4;
/// Ticks between trades of one company by one player.
pub const COOLDOWN: u32 = 15;
const DAMP: f32 = 0.75188;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Company {
    /// Price per share in $10 000 (`+8`).
    pub price: f32,
    /// Momentum.
    pub momentum: f32,
    /// Shares nobody holds.
    pub free: u32,
    /// Shares held per player.
    #[serde(deserialize_with = "per_player")]
    pub held: [u32; MAX_PLAYERS],
    /// Trade cooldown per player (`+8` 4×4 matrix of the manager).
    #[serde(deserialize_with = "per_player")]
    pub cooldown: [u32; MAX_PLAYERS],
    /// The price at the end of every two years: the report's chart.
    #[serde(default)]
    pub past: Vec<f32>,
}

/// A number per player as saved, also from games with fewer slots (saves of four players).
fn per_player<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[u32; MAX_PLAYERS], D::Error> {
    let saved: Vec<u32> = serde::Deserialize::deserialize(d)?;
    let mut all = [0; MAX_PLAYERS];
    for (to, from) in all.iter_mut().zip(saved) {
        *to = from;
    }
    Ok(all)
}

impl Company {
    pub fn new(founder: usize) -> Self {
        let mut held = [0; MAX_PLAYERS];
        held[founder] = START_STOCK;
        Self { price: START_PRICE, momentum: 0.0, free: SHARES - START_STOCK, held, cooldown: [0; MAX_PLAYERS], past: Vec::new() }
    }

    /// Older saves noted the price every month: of `months` played, one in 24 stays.
    pub fn thin_out(&mut self, months: usize) {
        let (rows, had) = (months / 24, self.past.len());
        if had > rows {
            let gone = (months + 1).saturating_sub(had);
            self.past = (1..=rows).map(|r| self.past[(r * 24).saturating_sub(gone).min(had - 1)]).collect();
        }
    }

    /// The price itself (1/11 less before 1.1).
    pub fn sell_price(&self) -> i64 {
        (self.price * 10_000.0) as i64
    }

    /// By how much a purchase raises the price.
    fn step(&self) -> f32 {
        let a = 11.0 - self.free as f32;
        if self.free <= 5 { a } else { a * DAMP }
    }

    /// What one more share costs `buyer` (of 1.1): the price as it will be once it
    /// is bought (before 1.1 the one before), or a buyout when none are free.
    pub fn buy_price(&self, buyer: usize) -> i64 {
        if self.free == 0 { self.buyout_price(buyer) } else { ((self.step() + self.price) * 10_000.0) as i64 }
    }

    /// Twice the price for every share the buyer lacks.
    pub fn buyout_price(&self, buyer: usize) -> i64 {
        (SHARES - self.held[buyer]) as i64 * self.sell_price() * 2
    }
}

impl Game {
    fn buyout_locked(&self, seat: usize) -> bool {
        #[cfg(feature = "multiplayer")]
        {
            self.decisions.iter().any(|d| d.buyer as usize == seat || d.victim as usize == seat)
        }
        #[cfg(not(feature = "multiplayer"))]
        {
            let _ = seat;
            false
        }
    }

    /// Cost for the acting player of one more share of `c` (a buyout when none are free).
    pub fn share_cost(&self, c: usize) -> i64 {
        self.companies[c].buy_price(self.actor)
    }

    /// Whether Sell and Buy of `c`'s shares work for the acting player. Buy does so
    /// without the cash for it too, or with every share in hand: a click then buys nothing.
    pub fn trade_open(&self, c: usize) -> [bool; 2] {
        let co = &self.companies[c];
        let open = !self.players[c].out && co.cooldown[self.actor] == 0;
        [open && co.held[self.actor] > 0, open]
    }

    /// Who holds each share of `c` that is sold, in the order of its marks: `c` itself first.
    pub fn holders(&self, c: usize) -> impl Iterator<Item = usize> {
        let others = (0..self.players.len()).filter(move |&h| h != c);
        std::iter::once(c).chain(others).flat_map(move |h| std::iter::repeat_n(h, self.companies[c].held[h] as usize))
    }

    /// BUYSTOCK: one share of company `c` for the acting player.
    /// With no free shares this is a buyout: every other holder is paid twice the price per
    /// share, as one more purchase would have it (since 1.1), and the buyer takes the company over.
    pub fn buy_share(&mut self, c: usize) -> Result<()> {
        let me = self.actor;
        ensure!(c < self.companies.len() && !self.players[c].out, "No such company");
        ensure!(!self.buyout_locked(c) && !self.buyout_locked(me), "Buyout decision pending");
        let co = &self.companies[c];
        ensure!(co.cooldown[me] == 0, "Wait a moment before trading {} again", self.players[c].name);
        ensure!(co.held[me] < SHARES, "You own all of {}", self.players[c].name);
        let cost = self.share_cost(c);
        ensure!(cost <= self.players[me].cash, "Not enough cash ({} needed)", money(cost));
        self.players[me].cash -= cost;
        self.players[me].book(self.calendar.year, "Shares bought", -cost);
        let co = &mut self.companies[c];
        co.cooldown[me] = COOLDOWN;
        if co.free > 0 {
            co.price += co.step();
            co.free -= 1;
            co.held[me] += 1;
        } else {
            let pay = ((co.step() + co.price) * 10_000.0) as i64 * 2;
            let what = format!("Buyout of {}", self.players[c].name);
            for p in (0..MAX_PLAYERS).filter(|&p| p != me) {
                let n = std::mem::take(&mut co.held[p]);
                if n > 0 && p < self.players.len() {
                    // of all trade in shares only this ends the wait of a new game
                    self.waiting &= pay == 0;
                    self.players[p].cash += n as i64 * pay;
                    self.players[p].book(self.calendar.year, "Shares sold", n as i64 * pay);
                    self.players[p].ledger.push((what.clone(), n as i64 * pay));
                }
            }
            self.companies[c].held[me] = SHARES;
        }
        if c != me && self.companies[c].held[me] == SHARES {
            if self.players[me].ai {
                self.take_over(me, c);
            } else {
                // the human chooses in the buyout window
                self.pending_takeover = Some(c);
            }
        } else {
            // the alert of a purchase
            let (who, of, free) = (&self.players[me].name, &self.players[c].name, self.companies[c].free);
            let head = if me == c { format!("{who} bought 10% of their own stock") } else { format!("{who} bought 10% of {of} stock") };
            let sub = if free == 0 {
                format!("All shares of {of} company have been purchased")
            } else {
                format!("{of} now has {}% of their shares available for purchase", free * 10)
            };
            self.links.push((self.news.len(), Link::Shares));
            self.news.push(format!("{head}\n{sub}"));
        }
        Ok(())
    }

    /// SELLSTOCK: one share of `c` at the sell price.
    pub fn sell_share(&mut self, c: usize) -> Result<()> {
        let me = self.actor;
        ensure!(c < self.companies.len() && !self.players[c].out, "No such company");
        ensure!(!self.buyout_locked(c) && !self.buyout_locked(me), "Buyout decision pending");
        let co = &mut self.companies[c];
        ensure!(co.cooldown[me] == 0, "Wait a moment before trading again");
        if co.held[me] == 0 {
            bail!("You have no shares of {}", self.players[c].name);
        }
        let cash = co.sell_price();
        let a = co.free as f32;
        co.price -= if co.free <= 4 { 10.0 - a } else { (10.0 - a) * DAMP };
        co.price = co.price.max(0.01);
        co.free += 1;
        co.held[me] -= 1;
        co.cooldown[me] = COOLDOWN;
        self.players[me].cash += cash;
        self.players[me].book(self.calendar.year, "Shares sold", cash);
        //
        let (who, of, free) = (&self.players[me].name, &self.players[c].name, self.companies[c].free);
        let head = if me == c { format!("{who} sold 10% of their own stock") } else { format!("{who} sold 10% of {of} stock") };
        self.links.push((self.news.len(), Link::Shares));
        self.news.push(format!("{head}\n{of} now has {}% of their stock available for purchase", free * 10));
        Ok(())
    }

    /// The buyout window's answer for the company the human now owns outright: merge it,
    /// or liquidate it for [`Game::liquidation_value`].
    pub fn resolve_takeover(&mut self, liquidate: bool) {
        let Some(c) = self.pending_takeover.take() else { return };
        if liquidate {
            self.liquidate(0, c);
        } else {
            self.take_over(0, c);
        }
    }

    /// Half of what its track, trains and stations are worth.
    pub fn liquidation_value(&self, c: usize) -> i64 {
        let track: i64 = self.net.pieces.iter().filter(|p| p.owner == c).map(|p| p.value).sum();
        let trains: i64 = self.trains.iter().filter(|t| t.owner == c).map(|t| self.train_value(t)).sum();
        let stations: i64 = self.net.stations.iter().filter(|s| s.owner == c).map(|s| s.value).sum();
        ((track + trains + stations) as f32 * 0.5) as i64
    }

    /// Liquidate `victim` for `buyer`: the value is paid, the company's trains, stations and
    /// track disappear, and the rest goes as in a merger: its industries and shares to the buyer, with the prestige.
    pub fn liquidate(&mut self, buyer: usize, victim: usize) {
        let value = self.liquidation_value(victim);
        self.tear_down(victim);
        self.players[buyer].cash += value;
        self.players[buyer].book(self.calendar.year, "Liquidation", value);
        self.players[victim].capital = 0;
        self.take_over(buyer, victim);
    }

    /// The trains, stations and track of a railroad disappear.
    pub(crate) fn tear_down(&mut self, victim: usize) {
        self.trains.retain(|t| t.owner != victim);
        while let Some(s) = (0..self.net.stations.len()).find(|&s| self.net.stations[s].owner == victim) {
            self.remove_station(s);
        }
        while let Some(p) = (0..self.net.pieces.len()).find(|&p| self.net.pieces[p].owner == victim) {
            self.drop_piece(p);
        }
        self.blocks = self.net.blocks();
        self.auto_signals();
    }

    /// Merge `victim` into `buyer`: track, stations, trains and
    /// industries change hands, the victim's cash is lost, its shares go to the buyer.
    /// The buyout newspaper, also an alert: the human bought out, the human buying, or two rivals.
    fn buyout_paper(&mut self, buyer: usize, victim: usize) {
        let (b, v) = (self.players[buyer].name.clone(), self.players[victim].name.clone());
        let (head, sub, mast, cue) = if victim == 0 {
            (
                format!("{} BOOTED OUT IN HUMILIATING TAKEOVER BID!", v.to_uppercase()),
                format!("{b} now controls all of former RR"),
                "Pink Slip Pages",
                "AS2D_NEWSPAPER_BUYOUT_BAD",
            )
        } else if buyer == 0 {
            (
                format!("{} ORCHESTRATES AMAZING TAKEOVER", b.to_uppercase()),
                format!("{v} was dominated, analysts say"),
                "Movers and Shakers",
                "AS2D_NEWSPAPER_BUYOUT_GOOD",
            )
        } else {
            (
                format!("END OF THE LINE FOR {}", v.to_uppercase()),
                format!("Will anything slow down {b} ?"),
                "Rail Baron Monthly",
                "AS2D_NEWSPAPER_BUYOUT_GOOD",
            )
        };
        self.cues.push(cue);
        self.post_page(Page { head, sub, image: None, title: mast.to_string(), kind: Paper::Buyout });
    }

    pub fn take_over(&mut self, buyer: usize, victim: usize) {
        self.buyout_paper(buyer, victim);
        for p in &mut self.net.pieces {
            if p.owner == victim {
                p.owner = buyer;
            }
        }
        // both lists go over in their own order, where a train may have the place of one sold before
        let mut stations: Vec<usize> = (0..self.net.stations.len()).filter(|&i| self.net.stations[i].owner == victim).collect();
        stations.sort_by_key(|&i| self.net.stations[i].slot);
        for &i in &stations {
            self.net.stations[i].slot = self.net.free_slot(buyer);
            self.net.stations[i].owner = buyer;
        }
        for i in self.trains_in_order().into_iter().filter(|&i| self.trains[i].owner == victim).collect::<Vec<_>>() {
            self.trains[i].slot = self.free_slot(buyer);
            self.trains[i].chooses |= victim != 0;
            self.trains[i].owner = buyer;
        }
        for pr in &mut self.producers {
            if pr.holder == Some(victim) {
                pr.holder = Some(buyer);
            }
        }
        for co in &mut self.companies {
            co.held[buyer] += std::mem::take(&mut co.held[victim]);
        }
        for h in &mut self.events.held {
            if h.owner == victim && h.left != -1 {
                h.owner = buyer;
            }
        }
        let capital = std::mem::take(&mut self.players[victim].capital);
        self.players[buyer].capital += capital;
        self.players[victim].cash = 0;
        self.players[victim].out = true;
        self.players[buyer].prestige += 2;
        let boost = 0.25 * self.companies[victim].price;
        self.companies[buyer].momentum += boost;
        self.stations_bought(buyer, &stations);
        if victim == 0 && self.net.humans <= 1 {
            // the local player taken over: game over
            self.goals.over = true;
        } else if buyer == 0 && self.players.iter().skip(1).all(|p| p.out) {
            self.goals.monopoly = true;
            self.goals.over = true;
        }
        let chain: Vec<usize> = (0..self.companies.len())
            .filter(|&c| c != buyer && c != victim && !self.players[c].out && self.companies[c].held[buyer] >= SHARES)
            .collect();
        for c in chain {
            if self.players[c].out || self.buyout_locked(c) {
                continue;
            }
            if self.players[buyer].ai || self.net.humans > 1 {
                self.take_over(buyer, c);
            } else if self.pending_takeover.is_none() {
                self.pending_takeover = Some(c);
            }
        }
    }

    /// What the track and stations cost, and the trains at today's price of their engines,
    /// whatever their age.
    pub fn assets(&self, p: usize) -> i64 {
        let track: i64 = self.net.pieces.iter().filter(|x| x.owner == p).map(|x| x.value).sum();
        let stations: i64 = self.net.stations.iter().filter(|x| x.owner == p).map(|x| x.value).sum();
        let trains: i64 = self.trains.iter().filter(|t| t.owner == p).map(|t| self.train_value(t)).sum();
        track + stations + trains
    }

    /// Company value: cash, shares at the sell price (those of companies
    /// taken over too), track, stations, trains and owned industries.
    pub fn net_worth(&self, p: usize) -> i64 {
        let shares: i64 = self.companies.iter().map(|c| c.held[p] as i64 * c.sell_price()).sum();
        let n = self.world.cities.len();
        let industries: i64 =
            (0..self.world.industries.len()).filter(|&i| self.producers[n + i].holder == Some(p)).map(|i| self.industry_value(i)).sum();
        self.players[p].cash + shares + self.assets(p) + industries
    }

    /// One world tick of the market (`stock_tick`): cooldowns, a price update every 16
    /// ticks from earnings E and train upkeep S of the running history row, of the companies
    /// taken over as well.
    pub(crate) fn stock_tick(&mut self) {
        for co in &mut self.companies {
            for c in &mut co.cooldown {
                *c = c.saturating_sub(1);
            }
        }
        if self.ticks % self.calendar.turns as u64 == 0 {
            for (c, co) in self.companies.iter_mut().enumerate() {
                let pl = &self.players[c];
                let [e, s] = [0, 1].map(|k| (pl.row[k] + pl.month[k]) as f32);
                let x = (e - s) / (e + s + 1.0);
                co.momentum += 0.1 * x;
                let dp = 0.1 * co.momentum;
                co.price = (co.price + dp).max(0.01);
                co.momentum -= dp;
            }
        }
    }

    /// A month is over: the books take it, and every two years they start a new row.
    pub(crate) fn new_month(&mut self) {
        if self.calendar.month != self.month_seen {
            self.month_seen = self.calendar.month;
            let months = self.calendar.year.saturating_sub(self.calendar.first_year()) * 12 + self.calendar.month - 1;
            if months % 24 == 0 {
                self.companies.iter_mut().for_each(|co| co.past.push(co.price));
            }
            for p in &mut self.players {
                p.row = [p.row[0] + p.month[0], p.row[1] + p.month[1]];
                if months % 24 == 0 {
                    p.last_row = [std::mem::take(&mut p.row)[0], std::mem::take(&mut p.outlay)];
                }
                p.history.push_back(std::mem::take(&mut p.month));
                if p.history.len() > 12 {
                    p.history.pop_front();
                }
            }
        }
    }

    /// the original (as in 1.1), worked out when rival `p` has its turn: goes
    /// with every income of it. A Mogul's gets 1 000 and a Tycoon's 2 000 more while some human is
    /// worth at least as much; an Investor's 2 000 less while none is.
    pub(crate) fn ai_slush(&mut self, p: usize) {
        let behind = self.players.iter().any(|h| !h.ai && h.worth >= self.players[p].worth);
        self.players[p].slush = match (self.difficulty, behind) {
            (1, false) => -2_000,
            (3, true) => 1_000,
            (4, true) => 2_000,
            _ => 0,
        };
    }

    /// The part of its own railroad that rival `p` wants to hold.
    pub(crate) fn ai_own_stake(&self, p: usize) -> f32 {
        0.7 - self.robber(p) as f32 * 0.1
    }

    /// A rival on the market, at the end of its turn (`ai_stock_review`): more than 240 − 40·Robber ticks after the last time, with
    /// trains, it buys its own shares up to `ai_own_stake`, then those of the railroad it
    /// bought last or else the cheapest, when price + 75 000 is within its cash and either it made
    /// 50 000 in the last two-year row, all it built counted, or the cash is three times the price.
    /// With no shares left to buy the price is that of a buyout. Since 1.1 the whole cash counts on
    /// every level, and up to Financier a human's railroad is not taken over.
    pub(crate) fn ai_stock_review(&mut self, p: usize) {
        if self.players[p].ai_state.stock_review >= self.ticks {
            return;
        }
        let robber = self.robber(p);
        self.players[p].ai_state.stock_review = self.ticks + (240 - 40 * robber.min(4)) as u64;
        if !self.trains.iter().any(|t| t.owner == p) {
            return;
        }
        // (ours: what it saves for a line is not for shares)
        let budget = self.players[p].cash - self.players[p].ai_state.wanted.unwrap_or(0);
        // not a human's with no shares left, nor to an Investor's with half of them its own
        let spared = |g: &Self, c: usize| {
            let co = &g.companies[c];
            !g.players[c].ai && (co.free == 0 && matches!(g.difficulty, 1 | 2) || g.difficulty == 1 && 2 * co.held[p] >= SHARES)
        };
        let cost_of = |g: &Self, c: usize| g.companies[c].buy_price(p);
        if self.players[p].ai_state.stock_target.is_some_and(|t| t >= self.players.len() || self.players[t].out) {
            self.players[p].ai_state.stock_target = None;
        }
        let own = &self.companies[p];
        let rivals: Vec<usize> = (0..self.companies.len()).filter(|&c| self.rules.trading && c != p && !self.players[c].out).collect();
        let target = if (own.held[p] as f32 / SHARES as f32) < self.ai_own_stake(p) && own.free > 0 {
            Some(p)
        } else {
            let last = self.players[p].ai_state.stock_target.filter(|&c| self.rules.trading && !spared(self, c));
            last.or_else(|| rivals.iter().copied().filter(|&c| !spared(self, c)).min_by_key(|&c| cost_of(self, c)))
        };
        let Some(c) = target else { return };
        let cost = cost_of(self, c);
        // the last rival whose shares are all sold is bought out as soon as the money is there
        let last = match rivals[..] {
            [r] => self.companies[r].free == 0 && self.companies[r].buyout_price(p) < budget && self.difficulty != 1 && !spared(self, r),
            _ => false,
        };
        let [income, spent] = self.players[p].last_row;
        if last || (cost + 75_000 < budget && (income - spent > 50_000 || 3 * cost < budget)) {
            let actor = std::mem::replace(&mut self.actor, p);
            let ok = self.buy_share(c).is_ok();
            self.actor = actor;
            if ok && c != p {
                self.players[p].ai_state.stock_target = Some(c).filter(|&c| !self.players[c].out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn the_buttons_wait_only_for_the_cooldown() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(2);
        g.players[0].cash = 10_000_000;
        assert_eq!(g.trade_open(2), [false, true], "nothing to sell yet");
        g.buy_share(2).unwrap();
        assert_eq!(g.trade_open(2), [false, false]);
        g.companies[2].cooldown[0] = 0;
        g.players[0].cash = 0;
        assert_eq!(g.trade_open(2), [true, true], "Buy asks for no cash");
        // its own certificates stand before yours
        g.companies[2].held =
            [1, 1, 2, 0].into_iter().chain(std::iter::repeat(0)).take(MAX_PLAYERS).collect::<Vec<_>>().try_into().unwrap();
        assert_eq!(g.holders(2).collect::<Vec<_>>(), [2, 2, 0, 1]);
        g.companies[2].held[0] = SHARES;
        assert_eq!(g.trade_open(2), [true, true], "nor for a share to buy");
        g.players[2].out = true;
        assert_eq!(g.trade_open(2), [false, false]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn shares_move_the_price_and_a_full_buy_takes_over() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        // a founder with four shares: Investor, with the patch Mogul
        let level = g.world.difficulties.iter().position(|d| d.starting_stock == 4).unwrap();
        g.set_difficulty(level);
        g.add_ai(1);
        g.players[0].cash = 10_000_000;
        // 6 free: +5·0.75188 → 23.76, which is what it costs
        assert_eq!(g.share_cost(1), 237_594);
        g.buy_share(1).unwrap();
        assert!((g.companies[1].price - 23.7594).abs() < 1e-3);
        assert_eq!(g.players[0].cash, 10_000_000 - 237_594);
        assert!(g.buy_share(1).is_err(), "cooldown");
        // selling it back (a = 5 > 4): −5·0.75188, and nothing gained
        g.companies[1].cooldown[0] = 0;
        g.sell_share(1).unwrap();
        assert!((g.companies[1].price - 20.0).abs() < 1e-3);
        assert_eq!(g.players[0].cash, 10_000_000);
        // buy all free shares, then the buyout of the founder's 4
        for _ in 0..6 {
            g.companies[1].cooldown[0] = 0;
            g.buy_share(1).unwrap();
        }
        assert_eq!(g.companies[1].free, 0);
        g.companies[1].cooldown[0] = 0;
        let pay = g.companies[1].sell_price() * 2 * 4;
        let ai_cash = g.players[1].cash;
        assert_eq!(g.share_cost(1), pay);
        g.buy_share(1).unwrap();
        assert_eq!(g.pending_takeover, Some(1), "the human chooses: merge or liquidate");
        g.resolve_takeover(false);
        assert!(g.players[1].out);
        assert!(g.goals.monopoly && g.goals.over, "the last rival gone: monopoly");
        assert_eq!(g.players[1].cash, 0, "victim cash is lost (merge), {ai_cash} + {pay} paid");
        assert_eq!(g.companies[1].held[0], SHARES);
        assert!(g.news.last().unwrap().contains("ORCHESTRATES AMAZING TAKEOVER"));
    }
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_ahead_pays_and_one_behind_is_helped() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        let mut fund = |level, mine, theirs| {
            g.set_difficulty(level);
            (g.players[0].worth, g.players[1].worth) = (mine, theirs);
            g.ai_slush(1);
            g.players[1].slush
        };
        let (poor, rich) = (0, 9_000_000);
        assert_eq!([fund(1, poor, rich), fund(1, rich, poor)], [-2_000, 0]);
        assert_eq!([fund(2, poor, rich), fund(2, rich, poor)], [0, 0]);
        assert_eq!([fund(3, poor, rich), fund(3, rich, poor)], [0, 1_000]);
        assert_eq!([fund(4, poor, rich), fund(4, rich, poor)], [0, 2_000]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn liquidating_a_rival_removes_its_railroad_and_pays_half() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.start_cities(None);
        while g.ticks < 4000 {
            g.step();
        }
        assert!(g.net.stations.iter().any(|s| s.owner == 1), "the rival built something");
        g.players[0].cash = 100_000_000;
        while g.pending_takeover.is_none() {
            g.companies[1].cooldown[0] = 0;
            g.buy_share(1).unwrap();
        }
        let value = g.liquidation_value(1);
        let (cash, prestige) = (g.players[0].cash, g.players[0].prestige);
        assert!(value > 0);
        g.producers.last_mut().unwrap().holder = Some(1);
        g.resolve_takeover(true);
        assert_eq!(g.producers.last().unwrap().holder, Some(0), "its industries go to the buyer");
        assert_eq!(g.players[0].prestige, prestige + 2);
        assert!(g.players[1].out);
        assert_eq!(g.players[0].cash, cash + value);
        assert!(g.net.pieces.iter().all(|p| p.owner != 1));
        assert!(g.net.stations.iter().all(|s| s.owner != 1));
        assert!(g.trains.iter().all(|t| t.owner != 1));
        for (k, piece) in g.net.pieces.iter().enumerate() {
            for n in [piece.a, piece.b] {
                assert!(g.net.nodes[n].pieces.contains(&k));
            }
        }
        assert!(g.net.stations.iter().all(|s| g.net.pieces[s.piece].owner == s.owner));
    }

    /// The trains of a railroad bought keep the order of its list, where a new one takes the first free place.
    #[test]
    #[ignore = "needs the original game"]
    fn trains_taken_over_keep_their_order() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(2);
        g.actor = 2;
        g.players[2].cash = 5_000_000;
        let (a, b, _) = g.demo_freight(None).unwrap();
        for _ in 0..3 {
            g.buy_train(a, b, &[]).unwrap();
        }
        let old: Vec<usize> = g.trains.iter().map(|t| t.id).collect();
        g.sell_train(0).unwrap();
        g.buy_train(a, b, &[]).unwrap();
        let last = g.trains.last().unwrap();
        assert_eq!((last.slot, g.trains.len()), (0, 3), "it takes the place of the one sold");
        let want = [last.id, old[1], old[2]];
        g.net.stations[a].slot = 1;
        g.net.stations[b].slot = 0;
        g.take_over(1, 2);
        assert_eq!(g.trains_in_order().into_iter().map(|i| g.trains[i].id).collect::<Vec<_>>(), want);
        assert_eq!((g.net.stations[b].slot, g.net.stations[a].slot), (0, 1));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn takeover_transfers_active_patents_and_the_shares_keep_their_worth() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.players[0].cash = 50_000_000;
        g.events.held.push(crate::events::Held { patent: 0, owner: 1, left: 500 });
        g.events.held.push(crate::events::Held { patent: 1, owner: 1, left: -1 });
        while g.pending_takeover.is_none() {
            g.companies[1].cooldown[0] = 0;
            g.buy_share(1).unwrap();
        }
        let worth = g.net_worth(0);
        assert!(worth > g.players[0].cash + 10 * g.companies[1].sell_price());
        g.resolve_takeover(false);
        assert!(g.players[1].out);
        assert!(g.sell_share(1).is_err(), "cannot sell shares of eliminated company");
        assert!(g.events.held.iter().any(|h| h.patent == 0 && h.owner == 0 && h.left == 500));
        assert!(g.events.held.iter().any(|h| h.patent == 1 && h.owner == 1 && h.left == -1));
        assert_eq!(g.net_worth(0), worth);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_remembers_its_target_and_buys_out_even_with_other_rivals_free() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.set_difficulty(2); // Financier
        g.add_ai(2);
        g.actor = 1;
        g.players[1].cash = 100_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        g.actor = 0;
        // AI 1 holds full own stake; human (0) still has free shares, rival (2) is cheaper first
        g.companies[1].held[1] = SHARES;
        g.companies[1].free = 0;
        g.companies[0].price = 50.0;
        g.companies[2].price = 10.0;
        g.players[1].ai_state.stock_review = 0;
        g.ticks = 1;
        g.ai_stock_review(1);
        assert_eq!(g.players[1].ai_state.stock_target, Some(2));
        // Exhaust rival 2's free shares while player 0 still has free shares; AI 1 should buy out 2
        g.companies[2].held[1] += g.companies[2].free;
        g.companies[2].free = 0;
        g.companies[2].cooldown[1] = 0;
        g.players[1].ai_state.stock_review = 0;
        g.ai_stock_review(1);
        assert!(g.players[2].out, "AI 1 bought out remembered target 2 despite player 0 having free shares");
        assert_eq!(g.players[1].ai_state.stock_target, None);
    }
}
