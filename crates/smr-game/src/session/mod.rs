//! Enhanced multiplayer. Each match has a single owner of its mutable simulation.
use crate::{game::Game, world::World};
use anyhow::Result;
mod checkpoint;
mod commands;
mod host;
mod room;
pub mod scenario;
pub use host::Host;
pub use room::{Chart, Mode, Notice, Room};
pub use smr_protocol as wire;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the installed US East scenario"]
    fn multiplayer_roster() -> Result<()> {
        let world = World::load_us_east(&crate::world::install_dir())?;
        let mut g = start(world, 2, 1)?;
        assert_eq!(g.players.iter().map(|p| p.ai).collect::<Vec<_>>(), [false, false, true]);
        assert!(!g.waiting);
        for seat in 0..3 {
            assert_eq!(g.net.stations.iter().filter(|s| s.owner == seat).count(), 1);
            assert_eq!(g.players[seat].cash, g.players[0].cash);
            assert_eq!(g.companies[seat].held[seat], g.companies[0].held[0]);
        }
        assert_ne!(g.net.stations[0].serves, g.net.stations[1].serves);
        let refused: Result<()> = as_human(&mut g, 1, |game| {
            assert_eq!(game.actor, 1);
            anyhow::bail!("refused")
        });
        assert!(refused.is_err());
        assert_eq!(g.actor, 0);
        assert!(as_human(&mut g, 2, |_| Ok(())).is_err());
        Ok(())
    }
}

pub fn start(world: World, humans: usize, rivals: usize) -> Result<Game> {
    use crate::players::{MAX_PLAYERS, Player};
    anyhow::ensure!((2..=4).contains(&humans) && rivals <= MAX_PLAYERS - humans, "Invalid company count");
    let mut g = Game::new(world);
    g.net.humans = humans;
    g.apply_start(0);
    g.players[0].railroad = "Railroad 1".into();
    for seat in 1..humans {
        let name = format!("Railroad {}", seat + 1);
        g.add_company(Player::new(&name, &name, false));
    }
    g.add_ai(rivals);
    anyhow::ensure!(g.players.len() == humans + rivals, "Not enough company slots for this scenario");
    g.drop_rival_goals();
    if g.goals.end_year == 0 {
        g.goals.end_year = g.calendar.year.saturating_add(100);
    }
    for player in &mut g.players[1..humans] {
        player.progress = Some(Box::new(g.goals.clone()));
    }
    g.start_cities(None);
    for seat in 0..g.players.len() {
        anyhow::ensure!(g.net.stations.iter().any(|s| s.owner == seat), "Missing starting depot for company {}", seat + 1);
    }
    Ok(g)
}

fn as_human<T>(game: &mut Game, seat: usize, run: impl FnOnce(&mut Game) -> Result<T>) -> Result<T> {
    anyhow::ensure!(game.players.get(seat).is_some_and(|p| !p.ai && !p.out), "Inactive railroad");
    let actor = std::mem::replace(&mut game.actor, seat);
    let builder = game.net.builder;
    let result = run(game);
    game.actor = actor;
    game.net.builder = builder;
    result
}

#[cfg(test)]
mod play {
    use super::*;
    use wire::*;

    fn send(h: &mut Host, seat: usize, order: Order) -> Result<Reply> {
        let req = Request { epoch: 7, seq: h.next(seat), order };
        let r = h.submit(seat, req)?;
        assert_eq!(h.submit(seat, req)?, r, "duplicate changed reply");
        Ok(r)
    }

    fn trading_pairs(h: &Host) -> Vec<(f32, u32, u32)> {
        let mut pairs = Vec::new();
        for (a, x) in h.game.world.cities.iter().enumerate() {
            for (b, y) in h.game.world.cities.iter().enumerate().skip(a + 1) {
                if !(0..h.game.world.goods.len()).any(|i| h.game.producers[a].makes(i) && h.game.producers[b].accepts(i)) {
                    continue;
                }
                pairs.push(((x.pos[0] - y.pos[0]).hypot(x.pos[1] - y.pos[1]), a as u32, b as u32));
            }
        }
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
        pairs
    }

    struct FirstDelivery(u8);
    impl scenario::Rule for FirstDelivery {
        fn identity(&self) -> scenario::Identity {
            scenario::Identity {
                id: "fixture.delivery".into(),
                version: 1,
                config: serde_json::json!({"goal":1}),
                content_hash: [self.0; 32],
            }
        }
        fn validate_restore(&self, _: scenario::View<'_>, d: &scenario::Decision) -> Result<()> {
            anyhow::ensure!(d.private.get("marker") == Some(&serde_json::json!("host-only-fixture")), "Missing private record");
            Ok(())
        }
        fn decide(&self, v: scenario::View<'_>, events: &[scenario::Event], prior: &scenario::Decision) -> Result<scenario::Decision> {
            use scenario::Event::*;
            let mut d = prior.clone();
            for e in events {
                match e {
                    ScenarioStarted => {
                        d.private.insert("marker".into(), serde_json::json!("host-only-fixture"));
                        d.blocked_industries.push(v.world.industry_types.iter().position(|t| t.in_city).unwrap() as u32);
                        d.objective = Some(Objective { label: "First delivery".into(), target: 1, scores: vec![0; v.companies] });
                    }
                    StationBuilt { .. } => {
                        d.blocked_industries.clear();
                        let n = d.private.get("built").and_then(|x| x.as_u64()).unwrap_or(0);
                        d.private.insert("built".into(), (n + 1).into());
                    }
                    Delivered { company, .. } => d.objective.as_mut().unwrap().scores[*company as usize] += 1,
                    CalendarChanged { .. } => {
                        d.private.insert("month".into(), v.month.into());
                    }
                    Finished { .. } => {
                        d.private.insert("done".into(), true.into());
                    }
                    _ => {}
                }
            }
            Ok(d)
        }
        fn victory(&self, _: scenario::View<'_>, d: &scenario::Decision) -> Result<Option<Vec<u8>>> {
            Ok(d.objective.as_ref().unwrap().scores.iter().position(|&n| n >= 1).map(|i| vec![i as u8]))
        }
    }

    #[test]
    #[ignore = "needs the installed US East scenario"]
    fn multiplayer_scenario_delivery() -> Result<()> {
        let load = || World::load_us_east(&crate::world::install_dir());
        let rules = |hash| -> scenario::Rules { vec![Box::new(FirstDelivery(hash))] };
        let mut h = Host::with_rules(start(load()?, 2, 0)?, 7, rules(9), false)?;
        let mut guest = Replica::default();
        guest.apply(h.publish()?)?;
        let kind = guest.state.scenario.blocked_industries[0];
        for i in 0..2 {
            assert!(send(&mut h, i, Order::Ready)?.error.is_none());
        }
        let before = h.game.scenario_rules.clone();
        assert!(send(&mut h, 1, Order::Industry(0, kind))?.error.unwrap().contains("locked"));
        assert_eq!(h.game.scenario_rules, before);
        let first = h.game.net.stations.len();
        for (_, a, b) in trading_pairs(&h) {
            if send(&mut h, 1, Order::Line(a, b))?.error.is_none() {
                break;
            }
        }
        let stations = &h.game.net.stations[first..];
        assert_eq!(stations.len(), 2);
        let buy = Order::BuyTrain(StationId(stations[0].session_id), StationId(stations[1].session_id));
        assert_eq!(send(&mut h, 1, buy)?.error, None);
        let saved = serde_json::to_value(&h.game.scenario_rules)?;
        assert_eq!(saved["entries"][0]["decision"]["private"]["built"], 2, "duplicate orders must not repeat effects");
        guest.apply(h.publish()?)?;
        assert!(guest.state.scenario.allows(kind));
        let dir = std::env::temp_dir().join(format!("smr-rules-{}", std::process::id()));
        checkpoint::write(&h.game, &dir.join("rules.match")).recv()??;
        let restore = || checkpoint::restore(&dir, load()?, load);
        assert!(Host::new(restore()?, 8).is_err());
        assert!(Host::with_rules(restore()?, 8, rules(8), true).is_err());
        let mut resumed = Host::with_rules(restore()?, 8, rules(9), true)?;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(h.game.scenario_rules, resumed.game.scenario_rules);
        resumed.publish()?;
        let mut rejoined = Replica::default();
        let bytes = encode(&Output::Frame(Box::new(resumed.snapshot())), MAX_FRAME)?;
        for private in ["fixture.delivery", "host-only-fixture"] {
            assert!(!bytes.windows(private.len()).any(|w| w == private.as_bytes()));
        }
        let Output::Frame(f) = decode(&bytes, MAX_FRAME)? else { unreachable!() };
        rejoined.apply(*f)?;
        assert_eq!(rejoined.state.scenario, guest.state.scenario);
        for i in 0..2 {
            resumed.submit(i, Request { epoch: 8, seq: 1, order: Order::Ready })?;
        }
        for _ in 0..2500 {
            resumed.step();
            if !resumed.state.winners.is_empty() {
                break;
            }
        }
        rejoined.apply(resumed.publish()?)?;
        assert_eq!(rejoined.state.winners, [1]);
        assert!(rejoined.state.scenario.objectives[0].scores[1] > 0);
        let after = serde_json::to_value(&resumed.game.scenario_rules)?;
        assert_eq!(after["entries"][0]["decision"]["private"]["done"], true);
        assert!(after["entries"][0]["decision"]["private"]["month"].is_number());
        Ok(())
    }

    #[test]
    #[ignore = "scale exercise with installed US East scenario"]
    fn multiplayer_scale() -> Result<()> {
        use std::time::Instant;
        let mut h = Host::new(start(World::load_us_east(&crate::world::install_dir())?, 4, 7)?, 7)?;
        for seat in 0..4 {
            send(&mut h, seat, Order::Ready)?;
        }
        let pairs = trading_pairs(&h);
        for seat in 0..4 {
            h.game.players[seat].cash = 50_000_000;
            let first = h.game.net.stations.len();
            for &(_, a, b) in &pairs {
                if send(&mut h, seat, Order::Line(a, b))?.error.is_none() {
                    break;
                }
            }
            let stops = &h.game.net.stations[first..];
            anyhow::ensure!(stops.len() >= 2, "No line for {seat}");
            let order = Order::BuyTrain(StationId(stops[0].session_id), StationId(stops[1].session_id));
            for _ in 0..25 {
                assert_eq!(send(&mut h, seat, order)?.error, None);
            }
        }
        let mut r = Replica::default();
        r.apply(h.publish()?)?;
        let mut samples = Vec::new();
        let mut traffic = 0;
        for _ in 0..400 {
            let start = Instant::now();
            h.step();
            let packet = encode(&h.publish()?, MAX_FRAME)?;
            samples.push(start.elapsed());
            traffic += packet.len();
            r.apply(decode(&packet, MAX_FRAME)?)?;
        }
        samples.sort_unstable();
        eprintln!("{} trains, 400 steps, p95 step plus encode {:?}, {} bytes per step", h.game.trains.len(), samples[379], traffic / 400);
        assert_eq!(h.snapshot().state, r.state);
        assert_eq!(h.snapshot().map.as_ref(), Some(&r.map));
        Ok(())
    }

    #[test]
    #[ignore = "needs the installed US East scenario"]
    fn multiplayer_commands_and_replica() -> Result<()> {
        let g = start(World::load_us_east(&crate::world::install_dir())?, 2, 0)?;
        let mut h = Host::new(g, 7)?;
        let mut replica = Replica::default();
        replica.apply(h.publish()?)?;
        for seat in 0..2 {
            assert_eq!(send(&mut h, seat, Order::Ready)?.error, None);
            replica.apply(h.publish()?)?;
        }
        assert!(send(&mut h, 1, Order::Speed(0))?.error.is_some());
        assert!(send(&mut h, 1, Order::Station([f32::NAN, 0.], 0.))?.error.is_some());
        assert!(send(&mut h, 1, Order::BuyTrain(StationId(u64::MAX), StationId(1)))?.error.is_some());
        for seat in 0..2 {
            let pairs = trading_pairs(&h);
            let mut built = false;
            for (_, a, b) in pairs {
                let before = (h.game.net.pieces.len(), h.game.players[seat].cash, h.game.world.source.clone());
                let first = h.game.net.stations.len();
                if send(&mut h, seat, Order::Line(a, b))?.error.is_some() {
                    assert_eq!(before, (h.game.net.pieces.len(), h.game.players[seat].cash, h.game.world.source.clone()));
                    continue;
                }
                let stops = &h.game.net.stations[first..];
                let order = Order::BuyTrain(StationId(stops[0].session_id), StationId(stops[1].session_id));
                assert!(send(&mut h, 1 - seat, order)?.error.is_some());
                assert_eq!(send(&mut h, seat, order)?.error, None);
                assert_eq!(h.game.trains.len(), seat + 1);
                built = true;
                break;
            }
            assert!(built);
            as_human(&mut h.game, seat, |g| {
                let before = (g.net.nodes.len(), g.net.pieces.len(), g.players[seat].cash, g.rng);
                let mut split = false;
                for i in 0..g.net.pieces.len() {
                    let result = commands::construction(g, |g| {
                        g.split_track(i, g.net.pieces[i].curve.length / 2.)?;
                        split = true;
                        anyhow::bail!("forced error after cut")
                    });
                    assert!(result.is_err());
                    if split {
                        break;
                    }
                }
                assert!(split);
                assert_eq!(before, (g.net.nodes.len(), g.net.pieces.len(), g.players[seat].cash, g.rng));
                Ok(())
            })?;
            replica.apply(h.publish()?)?;
        }
        assert_eq!(send(&mut h, 0, Order::Speed(0))?.error, None);
        let rev = h.state.revision;
        h.step();
        assert_eq!(h.state.revision, rev);
        assert_eq!(send(&mut h, 0, Order::Speed(2))?.error, None);
        for _ in 0..2500 {
            h.step();
            let delta = h.publish()?;
            replica.apply(decode(&encode(&delta, MAX_FRAME)?, MAX_FRAME)?)?;
            if h.game.players.iter().all(|p| p.income > 0) {
                break;
            }
        }
        assert!(h.game.players.iter().all(|p| p.income > 0));
        let mut late = Replica::default();
        late.apply(h.snapshot())?;
        assert_eq!(late.state, replica.state);
        assert_eq!(late.map, replica.map);
        assert!(!h.game.goals.shipped.is_empty());
        assert!(!h.game.progress(1).unwrap().shipped.is_empty());
        let dir = std::env::temp_dir().join(format!("smr-match-{}", std::process::id()));
        let path = dir.join("7.match");
        checkpoint::write(&h.game, &path).recv()??;
        let load = || World::load_us_east(&crate::world::install_dir());
        let restored = checkpoint::restore(&dir, load()?, load)?;
        assert_eq!(restored.net.humans, 2);
        for seat in 0..2 {
            assert_eq!(restored.players[seat].cash, h.game.players[seat].cash);
            assert_eq!(restored.progress(seat), h.game.progress(seat));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("7.previous.match"), b"incomplete")?;
        let mut resumed = Host::new(checkpoint::restore(&dir, load()?, load)?, 8)?;
        std::fs::remove_dir_all(dir)?;
        assert!(send(&mut resumed, 0, Order::Ready).is_err());
        assert_eq!(resumed.game.trains.len(), 2);
        for seat in 0..2 {
            resumed.submit(seat, Request { epoch: 8, seq: 1, order: Order::Ready })?;
        }
        let reply = resumed.submit(1, Request { epoch: 8, seq: 2, order: Order::Retire })?;
        assert_eq!(reply.error, None);
        assert_eq!(resumed.state.winners, [0]);
        assert!(resumed.game.trains.iter().all(|t| t.owner == 0));
        Ok(())
    }

    #[test]
    #[ignore = "needs the installed US East scenario"]
    fn multiplayer_match_buyouts() -> Result<()> {
        let mut h = Host::new(start(World::load_us_east(&crate::world::install_dir())?, 4, 0)?, 7)?;
        for i in 0..4 {
            assert_eq!(send(&mut h, i, Order::Ready)?.error, None);
        }
        for (buyer, victim) in [(1, 0), (2, 3), (1, 2)] {
            h.game.players[buyer].cash = 100_000_000;
            let co = &mut h.game.companies[victim];
            co.free = 0;
            co.held = [0; 11];
            co.held[victim] = 10;
            let order = Order::Trade { company: victim as u8, buy: true, price: co.buy_price(buyer) };
            assert_eq!(send(&mut h, buyer, order)?.error, None);
            if victim == 0 {
                continue;
            }
            if victim == 3 {
                assert_eq!(h.game.decisions.len(), 2);
                assert!(matches!(h.private(0), Output::Private { decision: None, .. }));
                assert!(matches!(h.private(1), Output::Private { decision: Some(Buyout { victim: 0, .. }), .. }));
                assert!(matches!(h.private(2), Output::Private { decision: Some(Buyout { victim: 3, .. }), .. }));
                let balance = h.game.players[1].cash;
                assert!(send(&mut h, 1, order)?.error.is_some());
                assert_eq!(h.game.players[1].cash, balance);
                let attempt = Order::Resolve { victim: 0, liquidate: false };
                assert!(send(&mut h, 2, attempt)?.error.is_some());
                assert_eq!(send(&mut h, 0, Order::Speed(0))?.error, None);
                h.elapse(31_000);
                assert_eq!(h.game.decisions[0].remaining_ms, 30_000);
                let dir = std::env::temp_dir().join(format!("smr-buyouts-{}", std::process::id()));
                checkpoint::write(&h.game, &dir.join("7.match")).recv()??;
                let load = || World::load_us_east(&crate::world::install_dir());
                let restored = checkpoint::restore(&dir, load()?, load)?;
                std::fs::remove_dir_all(dir)?;
                assert_eq!(restored.decisions, h.game.decisions);
                for i in 0..4 {
                    assert_eq!(restored.players[i].cash, h.game.players[i].cash);
                }
                h = Host::new(restored, 7)?;
                for i in 0..4 {
                    send(&mut h, i, Order::Ready)?;
                }
                assert_eq!(send(&mut h, 1, attempt)?.error, None);
                assert_eq!(h.game.net.stations[0].owner, 1);
            }
            h.elapse(30_000);
            assert!(h.game.players[victim].out);
            assert_eq!(h.game.net.stations[victim].owner, buyer);
            assert!(send(&mut h, victim, order)?.error.is_some());
        }
        assert_eq!(h.state.winners, [1]);
        Ok(())
    }
}
