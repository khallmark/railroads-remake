use super::{
    as_human, commands,
    scenario::{Event, Rules, Saved},
};
use crate::game::Game;
use anyhow::{Result, ensure};
use smr_protocol::*;
use std::collections::VecDeque;

pub struct Host {
    pub(super) game: Game,
    pub(super) state: State,
    replies: [VecDeque<Reply>; MAX_SEATS],
    next_id: u64,
    previous: Option<u64>,
    map: Map,
    hash: Fingerprint,
    pub(super) save: bool,
    rules: Rules,
    eliminated: u16,
    begun: bool,
    pub(super) rule_failed: bool,
}

impl Host {
    pub fn new(game: Game, epoch: u64) -> Result<Self> {
        Self::with_rules(game, epoch, Vec::new(), false)
    }
    pub fn with_rules(mut game: Game, epoch: u64, rules: Rules, resume: bool) -> Result<Self> {
        let scenario = Saved::attach(&mut game, &rules, resume)?;
        let eliminated = Self::out(&game);
        let humans = game.net.humans as u8;
        let mut host = Self {
            game,
            state: State { scenario, epoch, revision: 1, humans, speed: 2, ..Default::default() },
            replies: Default::default(),
            next_id: 1,
            previous: None,
            map: Map::default(),
            hash: [0; 32],
            save: false,
            rules,
            eliminated,
            begun: resume,
            rule_failed: false,
        };
        host.assign_ids();
        Ok(host)
    }

    fn out(game: &Game) -> u16 {
        game.players.iter().enumerate().fold(0, |bits, (i, p)| bits | ((p.out as u16) << i))
    }

    fn assign_ids(&mut self) {
        for key in
            self.game.net.pieces.iter_mut().map(|p| &mut p.session_id).chain(self.game.net.stations.iter_mut().map(|s| &mut s.session_id))
        {
            if *key == 0 {
                *key = self.next_id;
                self.next_id += 1;
            }
        }
    }

    pub fn next(&self, seat: usize) -> u64 {
        self.replies[seat].back().map_or(1, |r| r.seq + 1)
    }

    /// The transport supplies the authenticated seat, never a user-controlled field.
    pub fn submit(&mut self, seat: usize, r: Request) -> Result<Reply> {
        ensure!(seat < self.state.humans as usize && r.epoch == self.state.epoch, "Wrong match");
        if let Some(old) = self.replies[seat].iter().find(|old| old.seq == r.seq) {
            return Ok(old.clone());
        }
        ensure!(r.seq == self.next(seat), "Out of sequence");
        let error = self.execute(seat, r.order).err().map(|e| e.to_string());
        if error.is_none() {
            if !self.rules.is_empty() {
                let company = seat as u8;
                match r.order {
                    Order::Ready if self.state.live && !self.begun => {
                        self.begun = true;
                        self.game.scenario_events.push(Event::MatchStarted);
                    }
                    Order::Sell(id) => self.game.scenario_events.push(Event::TrainSold { company, train: id.0 }),
                    Order::UpgradeStation(id) => self.game.scenario_events.push(Event::StationUpgraded { company, station: id.0 }),
                    Order::Remove(id) => self.game.scenario_events.push(Event::TrackRemoved { company, rail: id.0 }),
                    Order::Trade { company: issuer, buy, .. } => {
                        self.game.scenario_events.push(Event::ShareTraded { company, issuer, bought: buy })
                    }
                    Order::Industry(city, kind) => self.game.scenario_events.push(Event::IndustryBuilt { company, city, kind }),
                    _ => {}
                }
            }
            self.commit();
        }
        let result = Reply { seq: r.seq, revision: self.state.revision, error };
        let history = &mut self.replies[seat];
        if history.len() == 128 {
            history.pop_front();
        }
        history.push_back(result.clone());
        Ok(result)
    }

    fn execute(&mut self, seat: usize, order: Order) -> Result<()> {
        ensure!(self.state.winners.is_empty(), "Match ended");
        if order == Order::Ready {
            ensure!(!self.state.live && self.state.ready & (1 << seat) == 0, "Already ready");
            self.state.ready |= 1 << seat;
            self.state.live = self.state.ready == (1 << self.state.humans) - 1;
            return Ok(());
        }
        ensure!(self.state.live, "Waiting for players");
        if let Order::Speed(n) = order {
            ensure!(seat == 0 && n <= 3, "Only the host controls speed");
            self.state.speed = n;
        } else if order == Order::Save {
            ensure!(seat == 0, "Only the host can save");
            self.save = true;
        } else {
            ensure!(self.state.speed != 0, "Game paused");
            as_human(&mut self.game, seat, |g| commands::apply(g, order))?;
        }
        Ok(())
    }

    /// Decisions use elapsed host time independent of simulation speed.
    pub(super) fn elapse(&mut self, ms: u32) {
        if !self.state.live || self.state.speed == 0 || !self.state.winners.is_empty() {
            return;
        }
        for d in &mut self.game.decisions {
            d.remaining_ms = d.remaining_ms.saturating_sub(ms);
        }
        while let Some(i) = self.game.decisions.iter().position(|d| d.remaining_ms == 0) {
            commands::resolve(&mut self.game, i, false);
            self.commit();
        }
    }

    pub fn step(&mut self) {
        if self.state.live && self.state.speed != 0 && self.state.winners.is_empty() {
            self.game.step();
            self.commit();
        }
    }
    fn dispatch(&mut self) -> Option<Vec<u8>> {
        if self.game.scenario_events.is_empty() {
            return None;
        }
        let mut events = std::mem::take(&mut self.game.scenario_events);
        let outcome = Saved::update(&mut self.game, &self.rules, &events, &mut self.state.scenario);
        events.clear();
        self.game.scenario_events = events;
        match outcome {
            Ok(winners) => winners,
            Err(_) => {
                self.rule_failed = true;
                None
            }
        }
    }

    fn commit(&mut self) {
        self.state.revision += 1;
        let first_new = self.next_id;
        self.assign_ids();
        let g = &mut self.game;
        g.tend_towns();
        g.terrain_dirty = None;
        g.handled.clear();
        g.cues.clear();
        g.laid.clear();
        g.raised.clear();
        if g.goals.end_year > 0 && g.calendar.year >= g.goals.end_year {
            while !g.decisions.is_empty() {
                commands::resolve(g, 0, false);
            }
        }
        if !self.rules.is_empty() {
            for p in g.net.pieces.iter().filter(|p| p.session_id >= first_new) {
                g.scenario_events.push(Event::TrackBuilt { company: p.owner as u8, rail: p.session_id });
            }
            for s in g.net.stations.iter().filter(|s| s.session_id >= first_new) {
                g.scenario_events.push(Event::StationBuilt { company: s.owner as u8, station: s.session_id });
            }
            let out = Self::out(g);
            for i in 0..g.players.len() {
                if out & !self.eliminated & (1 << i) != 0 {
                    g.scenario_events.push(Event::Eliminated { company: i as u8 });
                }
            }
            self.eliminated = out;
        }
        let custom = self.dispatch();
        let g = &self.game;
        let alive: Vec<_> = (0..g.players.len()).filter(|&i| !g.players[i].out).collect();
        if let Some(winners) = custom {
            self.state.winners = winners;
        } else if alive.len() == 1 || g.goals.end_year > 0 && g.calendar.year >= g.goals.end_year {
            let max = alive.iter().map(|&i| g.net_worth(i)).max();
            self.state.winners = alive.into_iter().filter(|&i| Some(g.net_worth(i)) == max).map(|i| i as u8).collect();
        }
        if !self.rules.is_empty() && !self.state.winners.is_empty() {
            self.game.scenario_events.push(Event::Finished { winners: self.state.winners.clone() });
            self.dispatch();
        }
    }

    /// Send these entries only to the peer bound to this seat.
    pub(super) fn private(&self, seat: usize) -> Output {
        let ledger = self.game.players[seat].ledger.iter().rev().take(5).cloned().collect();
        let decision = self.game.decisions.iter().find(|d| d.buyer as usize == seat).copied();
        Output::Private { ledger, decision }
    }

    /// Only public data crosses this boundary. Layout is sent on changes and on resync.
    pub fn publish(&mut self) -> Result<Frame> {
        let g = &self.game;
        let point = |[x, y, _]: [f32; 3]| [x, y];
        let map = Map {
            rails: g
                .net
                .pieces
                .iter()
                .map(|p| Rail { id: RailId(p.session_id), owner: p.owner as u8, curve: [p.curve.coeff[0], p.curve.coeff[1]] })
                .collect(),
            stations: g
                .net
                .stations
                .iter()
                .enumerate()
                .map(|(i, s)| Station {
                    id: StationId(s.session_id),
                    owner: s.owner as u8,
                    at: point(g.station_xyz(i)),
                    name: s.name.clone(),
                    size: s.size,
                })
                .collect(),
            industries: g
                .world
                .industries
                .iter()
                .enumerate()
                .map(|(i, ind)| {
                    let p = &g.producers[g.world.cities.len() + i];
                    Industry {
                        kind: ind.ty as u32,
                        city: ind.city.map(|c| c as u32),
                        at: ind.pos,
                        index: i as u32,
                        name: p.name.clone(),
                        owner: p.holder.map(|p| p as u8),
                    }
                })
                .collect(),
        };
        let changed = self.previous.is_none() || map != self.map;
        if changed {
            self.hash = digest(&encode(&map, MAX_FRAME)?);
            self.map = map;
        }
        let s = &mut self.state;
        s.year = g.calendar.year;
        s.month = g.calendar.month;
        s.companies = g
            .players
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let co = &g.companies[i];
                Company {
                    cash: p.cash,
                    income: p.income,
                    worth: g.net_worth(i),
                    objectives: g.progress(i).map_or([0; 2], |p| {
                        [p.met.iter().flatten().filter(|&&met| met).count() as u32, p.met.iter().flatten().count() as u32]
                    }),
                    out: p.out,
                    held: std::array::from_fn(|j| co.held[j] as u8),
                    price: std::array::from_fn(|j| co.buy_price(j)),
                    sell: co.sell_price(),
                }
            })
            .collect();
        s.trains = g
            .trains
            .iter()
            .map(|t| Train {
                id: TrainId(t.id as u64),
                owner: t.owner as u8,
                at: point(t.pose(&g.net, t.dist).0),
                priority: t.priority,
                color: t.look().color,
            })
            .collect();
        s.auction = g.auction.as_ref().map(|a| {
            (
                a.since,
                a.bid,
                a.ticks,
                if a.patent.is_some() { "Patent".into() } else { g.producers[g.world.cities.len() + a.industry].name.clone() },
            )
        });
        let base = self.previous.replace(s.revision);
        Ok(Frame { base, state: s.clone(), map: changed.then(|| self.map.clone()), map_digest: self.hash })
    }
    pub fn snapshot(&self) -> Frame {
        Frame { base: None, state: self.state.clone(), map: Some(self.map.clone()), map_digest: self.hash }
    }
}
