use crate::{game::Game, network::Target, train::StopPlan};
use anyhow::{Context, Result, bail, ensure};
use smr_protocol::*;

fn station(g: &Game, id: StationId) -> Result<usize> {
    g.net.stations.iter().position(|s| s.session_id == id.0 && s.owner == g.actor).context("Select one of your stations")
}
fn train(g: &Game, id: TrainId) -> Result<usize> {
    g.trains.iter().position(|t| t.id as u64 == id.0 && t.owner == g.actor).context("Select one of your trains")
}
fn rail(g: &Game, id: RailId) -> Result<usize> {
    g.net.pieces.iter().position(|p| p.session_id == id.0 && p.owner == g.actor).context("Track changed or belongs to a rival")
}

fn point(g: &Game, p: Point) -> Result<Point> {
    ensure!(p.iter().all(|n| n.abs() < g.world.map_half() - 200.), "Outside the map");
    Ok(p)
}

// Compound construction can fail after the first split or purchase. Journal terrain as
// the AI planner does, and restore the other mutable parts before publishing a reply.
pub(super) fn construction(g: &mut Game, build: impl FnOnce(&mut Game) -> Result<()>) -> Result<()> {
    let before = (g.net.clone(), g.trains.clone(), g.players.clone(), g.blocks.clone(), g.terrain_dirty, g.waiting, g.rng);
    let heard = g.towns.as_ref().map_or(0, |t| t.heard());
    let effects = (g.raised.len(), g.laid.len(), g.cues.len());
    crate::earthworks::begin(&mut g.world);
    let result = build(g);
    crate::earthworks::end(&mut g.world, result.is_err());
    if result.is_err() {
        (g.net, g.trains, g.players, g.blocks, g.terrain_dirty, g.waiting, g.rng) = before;
        if let Some(t) = &mut g.towns {
            t.forget(heard)
        }
        g.raised.truncate(effects.0);
        g.laid.truncate(effects.1);
        g.cues.truncate(effects.2);
    }
    result
}

pub(super) fn apply(g: &mut Game, order: Order) -> Result<()> {
    ensure!(!g.decisions.iter().any(|d| d.victim as usize == g.actor), "Waiting for the buyer's decision");
    match order {
        Order::Station(p, h) => {
            ensure!(h.is_finite() && h.abs() <= std::f32::consts::TAU, "Bad heading");
            g.build_station(point(g, p)?, h)?;
        }
        Order::Line(a, b) => {
            let city = |i: u32| g.world.cities.get(i as usize).map(|c| c.pos).context("Unknown city");
            let (a, b) = (city(a)?, city(b)?);
            ensure!(a != b, "Select two different cities");
            construction(g, |g| g.line(a, b, 500., 500.).map(|_| ()))?;
        }
        Order::Link(a, b) => {
            let (a, b) = (station(g, a)?, station(g, b)?);
            ensure!(a != b, "Select two different stations");
            let ends = |s: usize| {
                let p = &g.net.pieces[g.net.stations[s].piece];
                [p.a, p.b]
            };
            let mut choices = Vec::new();
            for from in ends(a) {
                for to in ends(b) {
                    if from != to
                        && let Ok(q) = g.quote(from, Target::Node(to))
                    {
                        choices.push((q.total, from, to));
                    }
                }
            }
            let (_, from, to) = choices.into_iter().min().context("No direct connection is possible")?;
            g.build_track(from, Target::Node(to))?;
        }
        Order::Extend(id, end, to) => {
            let p = &g.net.pieces[rail(g, id)?];
            g.build_track(if end { p.b } else { p.a }, Target::Point(point(g, to)?))?;
        }
        Order::Cut(id, fraction, to) => {
            let p = rail(g, id)?;
            ensure!((0.01..=0.99).contains(&fraction), "Invalid cut");
            let distance = g.net.pieces[p].curve.length * fraction;
            let to = point(g, to)?;
            construction(g, |g| g.build_track_cut(p, distance, Target::Point(to)).map(|_| ()))?;
        }
        Order::Remove(id) => {
            g.delete_track(rail(g, id)?)?;
        }
        Order::UpgradeStation(id) => g.upgrade_station(station(g, id)?)?,
        Order::BuyTrain(a, b) | Order::Route(_, a, b) => {
            let (a, b) = (station(g, a)?, station(g, b)?);
            ensure!(a != b, "Select two stations");
            let cars = g.default_consist(a, b);
            ensure!(!cars.is_empty(), "No goods to carry between these stations");
            if let Order::Route(id, _, _) = order {
                let i = train(g, id)?;
                let plan = StopPlan { cars, wait_full: false };
                g.set_route(i, &[a, b], &[plan.clone(), plan])?;
            } else {
                let train = g.buy_train(a, b, &cars)?;
                if g.scenario_rules.is_some() {
                    g.scenario_events
                        .push(super::scenario::Event::TrainPurchased { company: g.actor as u8, train: g.trains[train].id as u64 });
                }
            }
        }
        Order::Sell(id) => {
            g.sell_train(train(g, id)?)?;
        }
        Order::Priority(id, n) => {
            ensure!(n <= 2, "Bad priority");
            let i = train(g, id)?;
            g.trains[i].priority = n;
        }
        Order::Paint(id, color) => {
            let i = train(g, id)?;
            let mut look = g.trains[i].look();
            look.color = color;
            g.paint_train(i, look, [false, false]);
        }
        Order::Upgrade(id) => {
            let i = train(g, id)?;
            let engine = g.usual_engine().context("No engine available")?;
            g.upgrade_train(i, engine)?;
        }
        Order::Trade { company, buy, price } => {
            let c = company as usize;
            let co = g.companies.get(c).context("Unknown company")?;
            ensure!(price == if buy { co.buy_price(g.actor) } else { co.sell_price() }, "Stock price changed");
            if buy {
                g.buy_share(c)?;
                if let Some(victim) = g.pending_takeover.take() {
                    g.decisions.push(Buyout { buyer: g.actor as u8, victim: victim as u8, remaining_ms: 30_000 });
                }
            } else {
                g.sell_share(c)?;
            }
        }
        Order::Retire => {
            ensure!(g.decisions.is_empty(), "Finish pending buyouts before retiring");
            let me = g.actor;
            g.tear_down(me);
            for stock in &mut g.companies {
                stock.free += std::mem::take(&mut stock.held[me]);
            }
            for producer in &mut g.producers {
                if producer.holder == Some(me) {
                    producer.holder = None;
                }
            }
            g.players[me].out = true;
        }
        Order::Resolve { victim, liquidate } => {
            let index =
                g.decisions.iter().position(|d| d.buyer as usize == g.actor && d.victim == victim).context("No such buyout decision")?;
            resolve(g, index, liquidate);
        }
        Order::Auction(i) => {
            g.start_auction(i as usize)?;
        }
        Order::Bid { since, price } => {
            ensure!(g.auction.as_ref().is_some_and(|a| a.since == since && a.bid == price), "Auction changed");
            g.raise_bid(10_000)?;
        }
        Order::Industry(city, kind) => {
            ensure!((city as usize) < g.world.cities.len() && (kind as usize) < g.world.industry_types.len(), "Unknown city or industry");
            g.build_industry(city as usize, kind as usize)?;
        }
        _ => bail!("Not a railroad command"),
    }
    Ok(())
}

pub(super) fn resolve(g: &mut Game, index: usize, liquidate: bool) {
    let d = g.decisions.remove(index);
    let (buyer, victim) = (d.buyer as usize, d.victim as usize);
    if liquidate {
        g.liquidate(buyer, victim)
    } else {
        g.take_over(buyer, victim)
    }
    // A chain merger may have acquired the buyer's outstanding shares while locked.
    if let Some(parent) =
        (0..g.players.len()).find(|&i| i != buyer && !g.players[i].out && g.companies[buyer].held[i] == crate::stocks::SHARES)
    {
        g.take_over(parent, buyer);
    }
}
