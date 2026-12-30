//! Simulation owner and seat lifecycle. Never call a graphics API on either worker.
use super::{Host, World, start, wire::*};
use anyhow::{Context, Result, ensure};
use smr_net::{Packet, Peer};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    time::{Duration, Instant},
};

pub enum Mode {
    Host { humans: usize, ai: usize, internet: bool, resume: bool },
    Join(String),
}
pub struct Chart {
    pub cities: Vec<(String, Point)>,
    pub factories: Vec<(u32, String, i64)>,
    pub half: f32,
    pub currency: String,
    pub terrain: Vec<u8>,
}
pub enum Notice {
    Loaded(Chart),
    Invite(usize, String),
    Message(Output),
    Error(String),
    RuleFailure,
}
enum Control {
    Send(Input),
    Invite(usize),
    Exit,
}

pub struct Room {
    pub notices: Receiver<Notice>,
    control: SyncSender<Control>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Room {
    pub fn launch(install: PathBuf, folder: String, mode: Mode) -> Result<Self> {
        Self::launch_with_rules(install, folder, mode, || Ok(Vec::new()))
    }

    /// Construct host-only rules on the simulation thread. A guest never invokes the factory.
    pub fn launch_with_rules(
        install: PathBuf,
        folder: String,
        mode: Mode,
        factory: impl FnOnce() -> Result<super::scenario::Rules> + Send + 'static,
    ) -> Result<Self> {
        let (tx, notices) = mpsc::sync_channel(64);
        let (control, rx) = mpsc::sync_channel(64);
        let worker = std::thread::Builder::new().name("railroads-match".into()).stack_size(8 * 1024 * 1024).spawn(move || {
            if let Err(e) = run(install, folder, mode, &tx, rx, factory) {
                let _ = tx.try_send(Notice::Error(format!("{e:#}")));
            }
        })?;
        Ok(Self { notices, control, worker: Some(worker) })
    }
    pub fn send(&self, input: Input) -> bool {
        self.control.try_send(Control::Send(input)).is_ok()
    }
    pub fn invite(&self, seat: usize) -> bool {
        self.control.try_send(Control::Invite(seat)).is_ok()
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Exit);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Hash only the base installation, before restoring active sites or applying host decisions.
/// ALPN v2 requires support for public objectives, scores, active sites and restrictions.
fn base_map(w: &World) -> Result<Fingerprint> {
    let sites = w.industries.iter().map(|i| (i.ty as u32, i.pos, i.yaw, i.level, i.city.map(|c| c as u32))).collect::<Vec<_>>();
    let cities = w.cities.iter().map(|c| (&c.tag, c.pos, c.level, c.start)).collect::<Vec<_>>();
    let engines = w
        .engines
        .iter()
        .map(|e| (&e.name, e.year, e.max_speed, e.speed0, e.cost, e.power, e.maintenance, e.len, &e.car_lens))
        .collect::<Vec<_>>();
    let goods = w.goods.iter().map(|g| (&g.name, g.class, g.min_price, g.max_price)).collect::<Vec<_>>();
    let types = w
        .industry_types
        .iter()
        .map(|t| {
            (&t.name, t.cost, &t.inputs, &t.outputs, t.recipes.iter().map(|r| (&r.input, &r.output, r.ratio, r.max)).collect::<Vec<_>>())
        })
        .collect::<Vec<_>>();
    Ok(digest(&encode(
        &(
            env!("CARGO_PKG_VERSION"),
            &w.name,
            w.layout,
            w.grid as u32,
            digest(&w.source),
            digest(&w.water),
            w.first_year,
            w.turns_per_month,
            cities,
            sites,
            engines,
            goods,
            types,
            crate::rules::Rules::default(),
        ),
        MAX_FRAME,
    )?))
}

fn shared_content(w: &World, map_key: Fingerprint) -> Result<Fingerprint> {
    let catalog = w.industry_types.iter().map(|t| t.in_city).collect::<Vec<_>>();
    Ok(digest(&encode(&(map_key, catalog), MAX_FRAME)?))
}

fn chart(w: &World) -> Chart {
    let half = w.map_half();
    let mut terrain = Vec::with_capacity(512 * 512 * 4);
    for row in 0..512 {
        for col in 0..512 {
            let p = [(col as f32 - 256.) * half / 256., (256. - row as f32) * half / 256.];
            let z = w.height_at(p);
            let shade = ((w.height_at([p[0] - 80., p[1] + 80.]) - z) * 0.36 + z * 0.035).clamp(-40., 70.) as i16;
            let rgba =
                if w.in_water(p) { [50, 101, 121, 255] } else { [(115 + shade) as u8, (141 + shade) as u8, (97 + shade) as u8, 255] };
            terrain.extend_from_slice(&rgba);
        }
    }
    Chart {
        currency: w.currency.clone(),
        half,
        terrain,
        cities: w.cities.iter().map(|c| (c.name.clone(), c.pos)).collect(),
        factories: w
            .industry_types
            .iter()
            .enumerate()
            .filter(|(_, t)| t.in_city)
            .map(|(i, t)| (i as u32, t.name.clone(), t.cost))
            .collect(),
    }
}

fn notify(tx: &SyncSender<Notice>, msg: Notice) -> Result<()> {
    tx.try_send(msg).map_err(|_| anyhow::anyhow!("Display fell behind"))
}
fn packet(msg: Output) -> Result<Packet> {
    Ok(encode(&msg, MAX_FRAME)?.into())
}
fn run(
    install: PathBuf,
    folder: String,
    mode: Mode,
    tx: &SyncSender<Notice>,
    rx: Receiver<Control>,
    factory: impl FnOnce() -> Result<super::scenario::Rules>,
) -> Result<()> {
    crate::ways::set_smart(true);
    crate::network::set_shaping(false);
    let root = if folder.starts_with(crate::maps::PREFIX) {
        crate::maps::open(&install, &folder, &std::sync::atomic::AtomicU32::new(0))?
    } else {
        install
    };
    let world = World::load_scenario(&root, &folder)?;
    crate::players::set_currency(&world.currency);
    // Keep the on-disk map key stable for unscripted v1 checkpoints.
    let map_key = base_map(&world)?;
    let fingerprint = shared_content(&world, map_key)?;
    notify(tx, Notice::Loaded(chart(&world)))?;
    match mode {
        Mode::Join(invite) => {
            let client = smr_net::connect(&invite, fingerprint)?;
            loop {
                loop {
                    match client.received.try_recv() {
                        Ok(msg) => notify(tx, Notice::Message(msg))?,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => anyhow::bail!("Connection closed"),
                    }
                }
                match rx.recv_timeout(Duration::from_millis(5)) {
                    Ok(Control::Exit) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                    Ok(Control::Send(input)) => ensure!(client.send(input), "Connection closed"),
                    _ => {}
                }
            }
        }
        Mode::Host { humans, ai, internet, resume } => {
            let dir = crate::health::documents()
                .join("multiplayer")
                .join(format!("{:032x}", u128::from_le_bytes(map_key[..16].try_into().unwrap())));
            let epoch = u64::from_le_bytes(smr_net::random()?);
            let path = dir.join(format!("{epoch:016x}.match"));
            let mut g = if resume {
                super::checkpoint::restore(&dir, world, || World::load_scenario(&root, &folder))?
            } else {
                start(world, humans, ai)?
            };
            g.open_towns(&root);
            let mut host = Host::with_rules(g, epoch, factory()?, resume)?;
            let listener = smr_net::listen(internet, fingerprint)?;
            for msg in [Output::Welcome { seat: 0, next: 1 }, Output::Frame(Box::new(host.publish()?)), host.private(0)] {
                notify(tx, Notice::Message(msg))?;
            }
            serve(&mut host, listener, path, tx, rx)
        }
    }
}

#[derive(Default)]
struct Seat {
    invitation: Option<(smr_net::Token, Instant)>,
    bound: Option<(smr_net::Token, smr_net::Identity)>,
    peer: Option<Peer>,
    lost: Option<Instant>,
    last_sync: Option<Instant>,
    syncing: bool,
    window: Option<Instant>,
    commands: u8,
    private: Option<Output>,
}
impl Seat {
    fn accepts(&self, p: &Peer) -> bool {
        self.bound.is_some_and(|(ticket, key)| {
            p.key == key && p.ticket == ticket && self.lost.is_none_or(|t| t.elapsed() < Duration::from_secs(120))
        }) || self.invitation.is_some_and(|(ticket, at)| p.ticket == ticket && at.elapsed() < Duration::from_secs(600))
    }
    fn disconnect(&mut self) {
        self.peer = None;
        self.lost = Some(Instant::now());
    }
    fn send(&mut self, packet: Packet) {
        if self.peer.as_ref().is_some_and(|p| !p.send(packet)) {
            self.disconnect();
        }
    }
}

fn interval(speed: u8) -> Duration {
    Duration::from_millis(match speed {
        1 => 500,
        3 => 125,
        _ => 250,
    })
}

#[cfg(target_os = "ios")]
fn suspensions() -> u32 {
    unsafe extern "C" {
        fn ipad_suspensions() -> u32;
    }
    // Host.m exposes only an atomic counter, never a UIKit object.
    unsafe { ipad_suspensions() }
}

fn serve(host: &mut Host, listener: smr_net::Listener, path: PathBuf, tx: &SyncSender<Notice>, rx: Receiver<Control>) -> Result<()> {
    let mut seats: Vec<Seat> = (0..host.state.humans).map(|_| Seat::default()).collect();
    let mut next = Instant::now();
    let mut last_save = Instant::now();
    let mut elapsed = Instant::now();
    let mut writing: Option<Receiver<Result<()>>> = None;
    let mut pending = None;
    let mut revision = host.state.revision;
    #[cfg(target_os = "ios")]
    let mut seen = suspensions();
    loop {
        #[cfg(target_os = "ios")]
        if suspensions() != seen {
            seen = suspensions();
            if host.state.live {
                host.state.speed = 0;
                host.state.revision += 1;
                host.save = true;
            }
        }
        let ms = elapsed.elapsed().as_millis().min(u32::MAX as u128) as u32;
        elapsed += Duration::from_millis(ms as u64);
        host.elapse(ms);
        if !host.state.live || host.state.speed == 0 {
            next = Instant::now() + interval(host.state.speed);
        }
        for _ in 0..4 {
            if Instant::now() < next {
                break;
            }
            host.step();
            next += interval(host.state.speed);
        }
        if next < Instant::now() {
            next = Instant::now() + interval(host.state.speed);
        }
        let old_speed = host.state.speed;
        if let Some(Control::Send(Input::Submit(r))) = pending.take() {
            notify(tx, Notice::Message(Output::Reply(host.submit(0, r)?)))?;
        }
        for (i, seat) in seats.iter_mut().enumerate().skip(1) {
            for _ in 0..4 {
                let Some(peer) = &seat.peer else { break };
                match peer.input.try_recv() {
                    Ok(Input::Submit(req)) => {
                        if seat.window.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                            seat.window = Some(Instant::now());
                            seat.commands = 0;
                        }
                        seat.commands += 1;
                        if seat.commands > 24 {
                            seat.disconnect();
                            break;
                        }
                        let Ok(reply) = host.submit(i, req) else {
                            seat.disconnect();
                            break;
                        };
                        seat.send(packet(Output::Reply(reply))?);
                    }
                    Ok(Input::Resync) => {
                        if seat.last_sync.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                            seat.disconnect();
                            break;
                        }
                        seat.last_sync = Some(Instant::now());
                        seat.syncing = true;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        seat.disconnect();
                        break;
                    }
                }
            }
            if !host.state.live && seat.peer.is_none() && host.state.ready & (1 << i) != 0 {
                host.state.ready &= !(1 << i);
                host.state.revision += 1;
            }
        }
        if old_speed != host.state.speed {
            next = Instant::now() + interval(host.state.speed);
        }
        if writing.is_none()
            && host.state.live
            && host.state.winners.is_empty()
            && (host.save || last_save.elapsed() >= Duration::from_secs(60))
        {
            host.save = false;
            last_save = Instant::now();
            host.state.checkpoint = Some("Saving...".into());
            host.state.revision += 1;
            writing = Some(super::checkpoint::write(&host.game, &path));
        }
        if let Some(writer) = &writing
            && let Ok(done) = writer.try_recv()
        {
            host.state.checkpoint = Some(if done.is_ok() { "Saved" } else { "Save failed" }.into());
            host.state.revision += 1;
            writing = None;
        }
        if std::mem::take(&mut host.rule_failed) {
            notify(tx, Notice::RuleFailure)?;
        }
        if host.state.revision != revision {
            let frame = Output::Frame(Box::new(host.publish()?));
            let bytes: Packet = encode(&frame, MAX_FRAME)?.into();
            notify(tx, Notice::Message(frame))?;
            for (i, seat) in seats.iter_mut().enumerate() {
                if i != 0 {
                    if seat.peer.is_none() {
                        continue;
                    }
                    seat.send(bytes.clone());
                }
                let private = host.private(i);
                if seat.private.as_ref() != Some(&private) {
                    if i == 0 {
                        notify(tx, Notice::Message(private.clone()))?;
                    } else {
                        seat.send(packet(private.clone())?);
                    }
                    seat.private = Some(private);
                }
            }
            revision = host.state.revision;
        }
        for seat in seats.iter_mut().skip(1) {
            if std::mem::take(&mut seat.syncing) {
                seat.send(packet(Output::Frame(Box::new(host.snapshot())))?);
            }
        }
        if let Ok(peer) = listener.incoming.try_recv() {
            if let Some((i, slot)) = seats.iter_mut().enumerate().skip(1).find(|(_, s)| s.accepts(&peer)) {
                slot.bound = Some((peer.ticket, peer.key));
                slot.invitation = None;
                slot.peer = Some(peer);
                slot.lost = None;
                slot.send(packet(Output::Welcome { seat: i as u8, next: host.next(i) })?);
                slot.send(packet(Output::Frame(Box::new(host.snapshot())))?);
                let private = host.private(i);
                slot.send(packet(private.clone())?);
                slot.private = Some(private);
            } else {
                peer.send(packet(Output::Refused("Expired or already claimed invitation".into()))?);
            }
        }
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(Control::Exit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Control::Send(Input::Resync)) => notify(tx, Notice::Message(Output::Frame(Box::new(host.snapshot()))))?,
            Ok(Control::Invite(i)) => {
                let slot = seats.get_mut(i).context("Invalid seat")?;
                if i > 0 && slot.peer.is_none() {
                    let ticket = smr_net::random()?;
                    slot.invitation = Some((ticket, Instant::now()));
                    notify(tx, Notice::Invite(i, listener.invite(ticket)))?;
                }
            }
            Ok(other) => pending = Some(other),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    if let Some(writer) = writing {
        writer.recv()??;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn receive(room: &Room, mut check: impl FnMut(Notice) -> bool) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            let msg = room.notices.recv_timeout(Duration::from_secs(15))?;
            if let Notice::Error(e) | Notice::Message(Output::Refused(e)) = msg {
                anyhow::bail!("{e}")
            }
            if check(msg) {
                return Ok(());
            }
        }
        anyhow::bail!("Timed out waiting for match")
    }
    #[test]
    fn multiplayer_shared_catalog() -> Result<()> {
        let mut w = World::default();
        w.industry_types.push(crate::industries::IndustryType::default());
        let base = base_map(&w)?;
        let first = shared_content(&w, base)?;
        w.industry_types[0].in_city = true;
        assert_ne!(first, shared_content(&w, base)?);
        w.industry_types[0].cost += 1;
        assert_ne!(base, base_map(&w)?);
        Ok(())
    }

    struct Unlock;
    impl crate::session::scenario::Rule for Unlock {
        fn identity(&self) -> crate::session::scenario::Identity {
            crate::session::scenario::Identity {
                id: "fixture.unlock".into(),
                version: 1,
                config: serde_json::json!({}),
                content_hash: [2; 32],
            }
        }
        fn decide(
            &self,
            view: crate::session::scenario::View<'_>,
            events: &[crate::session::scenario::Event],
            old: &crate::session::scenario::Decision,
        ) -> Result<crate::session::scenario::Decision> {
            use crate::session::scenario::Event;
            let mut next = old.clone();
            for event in events {
                match event {
                    Event::ScenarioStarted => {
                        next.blocked_industries.push(view.world.industry_types.iter().position(|t| t.in_city).unwrap() as u32);
                        next.objective = Some(Objective { label: "Unlock".into(), target: 1, scores: vec![0; view.companies] });
                    }
                    Event::MatchStarted => {
                        next.blocked_industries.clear();
                        next.objective.as_mut().unwrap().scores[1] += 1;
                    }
                    _ => {}
                }
            }
            Ok(next)
        }
        fn validate_restore(&self, _: crate::session::scenario::View<'_>, _: &crate::session::scenario::Decision) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    #[ignore = "needs the installed US East scenario"]
    fn multiplayer_scenario_room() -> Result<()> {
        let mode = Mode::Host { humans: 2, ai: 0, resume: false, internet: false };
        let host = Room::launch_with_rules(crate::world::install_dir(), "US_East".into(), mode, || Ok(vec![Box::new(Unlock)]))?;
        let join = || -> Result<Room> {
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                ensure!(Instant::now() < deadline, "No invitation");
                assert!(host.invite(1));
                while let Ok(n) = host.notices.recv_timeout(Duration::from_millis(100)) {
                    ensure!(Instant::now() < deadline, "Seat stayed occupied");
                    match n {
                        Notice::Invite(1, s) => {
                            return Room::launch_with_rules(crate::world::install_dir(), "US_East".into(), Mode::Join(s), || {
                                panic!("Guest invoked host factory")
                            });
                        }
                        Notice::Error(e) => anyhow::bail!("{e}"),
                        _ => {}
                    }
                }
            }
        };
        // Drain startup notices before requesting a single-use invitation.
        receive(&host, |n| matches!(n, Notice::Message(Output::Private { .. })))?;
        let guest = join()?;
        let mut epoch = 0;
        receive(&guest, |n| {
            if let Notice::Message(Output::Frame(f)) = n {
                assert_eq!(f.state.scenario.blocked_industries.len(), 1);
                assert_eq!(f.state.scenario.objectives[0].scores, [0, 0]);
                epoch = f.state.epoch;
                return true;
            }
            false
        })?;
        for r in [&host, &guest] {
            assert!(r.send(Input::Submit(Request { epoch, seq: 1, order: Order::Ready })));
        }
        let unlocked =
            |f: &Frame| f.state.live && f.state.scenario.blocked_industries.is_empty() && f.state.scenario.objectives[0].scores == [0, 1];
        receive(&guest, |n| matches!(n,Notice::Message(Output::Frame(f)) if unlocked(&f)))?;
        drop(guest);
        let back = join()?;
        receive(&back, |n| matches!(n,Notice::Message(Output::Frame(f)) if f.base.is_none() && unlocked(&f)))?;
        Ok(())
    }

    #[test]
    #[ignore = "needs the installed US East scenario"]
    fn multiplayer_room() -> Result<()> {
        let launch = |mode| Room::launch(crate::world::install_dir(), "US_East".into(), mode);
        let host = launch(Mode::Host { humans: 2, ai: 0, resume: false, internet: false })?;
        let mut epoch = 0;
        receive(&host, |n| {
            if let Notice::Message(Output::Frame(f)) = n {
                epoch = f.state.epoch;
                true
            } else {
                false
            }
        })?;
        assert!(host.invite(1));
        let mut ticket = None;
        receive(&host, |n| {
            if let Notice::Invite(1, s) = n {
                ticket = Some(s);
                true
            } else {
                false
            }
        })?;
        let ticket = ticket.unwrap();
        let guest = launch(Mode::Join(ticket.clone()))?;
        receive(&guest, |n| matches!(n, Notice::Message(Output::Welcome { seat: 1, next: 1 })))?;
        let other = launch(Mode::Join(ticket))?;
        receive(&other, |_| false).unwrap_err();
        for r in [&host, &guest] {
            assert!(r.send(Input::Submit(Request { epoch, seq: 1, order: Order::Ready })));
        }
        for r in [&host, &guest] {
            receive(r, |n| matches!(n,Notice::Message(Output::Frame(f)) if f.state.live))?;
        }
        let buy = Input::Submit(Request { epoch, seq: 2, order: Order::Trade { company: 1, buy: true, price: 0 } });
        // Simulate a lost rejection. The next response must match, even after a resync.
        let mut refused = None;
        assert!(guest.send(buy));
        receive(&guest, |n| {
            if let Notice::Message(Output::Reply(reply)) = n
                && reply.seq == 2
                && reply.error.is_some()
            {
                refused = Some(reply);
                return true;
            }
            false
        })?;
        assert!(guest.send(Input::Resync));
        receive(&guest, |n| matches!(n,Notice::Message(Output::Frame(f)) if f.base.is_none()))?;
        assert!(guest.send(buy));
        receive(&guest, |n| matches!(n,Notice::Message(Output::Reply(reply)) if Some(&reply)==refused.as_ref()))?;
        assert!(guest.send(Input::Submit(Request { epoch, seq: 3, order: Order::Speed(0) })));
        receive(&guest, |n| matches!(n, Notice::Message(Output::Reply(Reply { seq: 3, error: Some(_), .. }))))?;
        assert!(host.send(Input::Submit(Request { epoch, seq: 2, order: Order::Speed(0) })));
        receive(&guest, |n| matches!(n,Notice::Message(Output::Frame(f)) if f.state.speed==0))?;
        Ok(())
    }
}
