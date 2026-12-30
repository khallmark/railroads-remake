//! Game state: world, network and the players' cash.

use crate::draws::Draws;
use crate::economy::{CAR_LOAD, Calendar, Market, goods_quote, receipt};
use crate::landscape::Layout;
use crate::network::{Network, NodeId, Quote, Serves, Target, wrap};
use crate::players::money;
use crate::producers::{Growth, Owner, Producer, market_capacity, producers};
use crate::train::{Look, StopPlan, Train, TrainState};
use crate::world::{Engine, World};
use anyhow::{Context, Result, bail, ensure};

/// A car a train took cargo into or out of, for those who show it.
#[derive(Clone, Copy, Debug)]
pub struct Handled {
    pub train: usize,
    pub car: usize,
    pub station: usize,
    /// Which of the station's tracks it stands on.
    pub track: usize,
    pub good: usize,
    /// Loaded, not emptied.
    pub loaded: bool,
    pub at: [f32; 3],
}

/// The map's camera as a saved game keeps it: of each pair the value
/// now, then the one it glides to.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct View {
    pub place: [[f32; 2]; 2],
    pub dist: [f32; 2],
    pub yaw: [f32; 2],
}

/// A message in the column at the top left.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Shown {
    /// Its place in `news`.
    pub message: usize,
    /// The tick it goes at.
    pub until: u64,
    /// The `id` of a train that stands still: the message stays while it does, then it leaves the
    /// log too.
    pub train: Option<usize>,
    /// Never meant for the log: it leaves that too when it goes.
    #[serde(default)]
    pub brief: bool,
}

/// How long a message stands there, in ticks, and how many can at once.
const SHOWN_TICKS: u64 = 120;
/// The same of a message that is not for the log.
const BRIEF_TICKS: u64 = 11;
const MOST_SHOWN: usize = 100;

pub struct Game {
    pub world: World,
    pub net: Network,
    /// Railroads: human seats first, then AI rivals.
    pub players: Vec<crate::players::Player>,
    /// Player on whose behalf commands run (build, buy, bid); defaults to seat zero.
    pub actor: usize,
    pub trains: Vec<Train>,
    pub calendar: Calendar,
    /// Cities (first) and industries with their recipe stocks.
    pub producers: Vec<Producer>,
    /// Who makes what, as the rivals know it: what goes in and what comes out by a recipe,
    /// and the places that had it as the game began or was opened, or as the industry was built.
    pub(crate) makers: Vec<(Option<usize>, usize, Vec<usize>)>,
    /// What the rivals by the original's rules know of the places, and what the others do.
    pub(crate) known: [crate::ai::Known; 2],
    /// How far apart two joined stations of a rival were when it first looked at the run between them: it goes
    /// by that as long as both stand, wherever a new platform has moved them since. Saves do not hold it, nor
    /// do those of the original.
    pub(crate) apart: std::collections::HashMap<(usize, usize), f32>,
    /// Market profile per good (index into `world.goods`).
    pub markets: Vec<Market>,
    /// Running industry auction and the queue behind it (`auction_tick`).
    pub auction: Option<Auction>,
    pub auction_queue: Vec<Auction>,
    /// Messages for the player (growth, auctions), newest last.
    pub news: Vec<String>,
    /// Where a message (by index) happened: a click on it takes the camera there.
    pub news_at: Vec<(usize, [f32; 2])>,
    /// What a click on a message opens, by its index.
    pub links: Vec<(usize, crate::events::Link)>,
    /// The messages in the column at the top left, and how many have been put there.
    pub column: Vec<Shown>,
    told: usize,
    /// Where the player looks from, for the next save; set by the front end.
    pub view: Option<View>,
    /// Money earned and spent since the screen last took it, for the texts over the map (not saved).
    pub raised: Vec<Raised>,
    /// Year of the last yearly roll of industry shares.
    pub(crate) year_seen: u32,
    /// Block id per track piece, rebuilt when the track changes.
    pub blocks: Vec<usize>,
    /// What our control of the trains keeps between the steps (not saved).
    pub(crate) traffic: crate::traffic::Traffic,
    /// World ticks since the start (4 per second at 1×).
    pub ticks: u64,
    /// The game's LCG state.
    pub rng: u32,
    /// The generators of the news, the patents, the mayors and the rivals.
    pub(crate) streams: Option<crate::draws::Streams>,
    /// The rival whose turn it is to think, and the tick of the turn before.
    pub ai_turn: usize,
    pub(crate) ai_last: u64,
    /// What the goods were worth to the rivals at the last tick.
    pub(crate) ai_prices: Vec<f32>,
    /// Stock record per player (same index).
    pub companies: Vec<crate::stocks::Company>,
    pub(crate) month_seen: u32,
    /// The human's progress through the scenario eras.
    pub goals: crate::goals::Progress,
    /// Terrain grid area reshaped by track since the renderer last looked (not saved).
    pub terrain_dirty: Option<crate::earthworks::Rect>,
    /// Index into `world.difficulties` (1 = Investor).
    pub difficulty: usize,
    /// Routing Difficulty of the setup screen: 0 Easy, 1 Medium (default). Easy keeps every
    /// train in the lenient block mode 0, Medium starts each leg strict (mode 1).
    pub routing: u8,
    /// Random events, patents and the newspaper.
    pub events: crate::events::Events,
    /// A company the human just bought outright, waiting for Merge or Liquidate.
    pub pending_takeover: Option<usize>,
    #[cfg(feature = "multiplayer")]
    pub(crate) decisions: Vec<smr_protocol::Buyout>,
    #[cfg(feature = "multiplayer")]
    pub(crate) scenario_rules: Option<Box<crate::session::scenario::Saved>>,
    #[cfg(feature = "multiplayer")]
    pub(crate) scenario_events: Vec<crate::session::scenario::Event>,
    /// 2D sound scripts to play (drained by the front end; not saved).
    pub cues: Vec<&'static str>,
    /// Cars that began to be loaded or were emptied (drained by the front end; not saved).
    pub handled: Vec<Handled>,
    /// Track just laid, by anybody (drained by the front end; not saved).
    pub laid: Vec<crate::network::Curve>,
    /// Signals of stations found for a plan of track that is being laid: piece and parameter.
    signal_orders: Vec<(usize, f32)>,
    /// Pieces of a rival's line whose ground is shaped once all of it is planned.
    pub(crate) held: Option<Vec<usize>>,
    /// The cities' buildings (None where nobody is looking).
    pub towns: Option<crate::towns::Towns>,
    /// Kept until the city models are loaded.
    saved_towns: Option<crate::towns::Saved>,
    /// The date, rivals, events and mayors wait for the first transaction.
    pub waiting: bool,
    /// Test mode (ours): the human's cash never runs out, rivals play as usual and the
    /// scenario's goals are not checked.
    pub unlimited: bool,
    /// Display speed records in km/h instead of mph (synced from `Options::metric`).
    pub metric: bool,
    /// What the player has changed about the game (ours).
    pub rules: crate::rules::Rules,
    /// Top speed, speed and power of each engine by the game's files.
    pub(crate) plain: Vec<(f32, f32, f32)>,
    /// The engines each rival chooses from this year, with what they were chosen by (`worth.rs`).
    pub(crate) liked: Vec<([u32; 5], Vec<usize>)>,
}

/// Industry auction (record): the player is the only bidder (no AI yet), so
/// the bid is reserved from cash and the player wins when the timer runs out.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Auction {
    /// Index into `world.industries`.
    pub industry: usize,
    pub bid: i64,
    /// Highest bidder (index into `players`).
    #[serde(default)]
    pub leader: usize,
    /// World ticks left (UI seconds = ticks·0.25).
    pub ticks: i32,
    /// World tick of the last bid (the manager's): rivals wait from here.
    #[serde(default)]
    pub since: u64,
    /// A patent auction (index into `world.patents`) instead of an industry.
    #[serde(default)]
    pub patent: Option<usize>,
    /// Someone has bid (patent auctions open with no leader).
    #[serde(default = "yes")]
    pub led: bool,
}

fn yes() -> bool {
    true
}

/// Saved game: everything that changes during play; the scenario data (terrain, types,
/// goods, engines) is loaded from the install again. Our own JSON format, not the
/// original .sav.
#[derive(serde::Serialize, serde::Deserialize)]
struct SaveFile {
    version: u32,
    scenario: String,
    /// Its folder, or the player's map it is of ([`crate::maps::PREFIX`]).
    #[serde(default)]
    folder: String,
    #[serde(default = "Layout::old")]
    layout: Layout,
    net: Network,
    players: Vec<crate::players::Player>,
    trains: Vec<Train>,
    calendar: Calendar,
    producers: Vec<Producer>,
    markets: Vec<crate::economy::Market>,
    /// Names of the goods as the save numbers them; missing in older saves.
    #[serde(default)]
    goods: Vec<String>,
    auction: Option<Auction>,
    auction_queue: Vec<Auction>,
    news: Vec<String>,
    #[serde(default)]
    news_at: Vec<(usize, [f32; 2])>,
    #[serde(default)]
    links: Vec<(usize, crate::events::Link)>,
    #[serde(default)]
    column: Vec<Shown>,
    #[serde(default)]
    view: Option<View>,
    year_seen: u32,
    industries: Vec<crate::industries::Industry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    towns: Option<crate::towns::Saved>,
    ticks: u64,
    rng: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    streams: Option<crate::draws::Streams>,
    ai_turn: usize,
    #[serde(default)]
    ai_last: u64,
    #[serde(default)]
    ai_prices: Vec<f32>,
    companies: Vec<crate::stocks::Company>,
    pub(crate) month_seen: u32,
    #[serde(default)]
    goals: crate::goals::Progress,
    #[serde(default = "investor")]
    pub(crate) difficulty: usize,
    #[serde(default = "medium")]
    routing: u8,
    #[serde(default)]
    events: crate::events::Events,
    #[serde(default)]
    waiting: Option<i64>,
    #[serde(default)]
    unlimited: bool,
    #[serde(default)]
    pending_takeover: Option<usize>,
    #[cfg(feature = "multiplayer")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    decisions: Vec<smr_protocol::Buyout>,
    #[cfg(feature = "multiplayer")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scenario_rules: Option<Box<crate::session::scenario::Saved>>,
    #[serde(default)]
    rules: crate::rules::Rules,
    /// The reshaped ground (`earthworks::export`); missing in older saves.
    #[serde(default)]
    terrain: Option<Vec<crate::earthworks::Cell>>,
}

impl SaveFile {
    fn city_layout_matches(&self, world: &World) -> bool {
        world.cities.iter().enumerate().all(|(i, city)| {
            let Some(p) = self.producers.get(i) else { return false };
            // Extra towns on enlarged maps come from other scenarios and can have
            // levels that were never defined by the holiday scenario.
            p.owner == Owner::City(i)
                && p.pos[..2] == city.pos
                && (!city.tag.starts_with("TAG_SANTA_") || world.city_type(p.level).is_some())
        })
    }

    /// The file appears whole or not at all: an older one stays until the new one is written.
    fn write(&self, path: &std::path::Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let part = path.with_extension("part");
        std::fs::write(&part, serde_json::to_vec(self)?)?;
        std::fs::rename(&part, path)?;
        Ok(())
    }

    /// Give good `g` everywhere the number `now[g]`, out of `n`.
    fn renumber(&mut self, now: &[usize], n: usize) {
        fn moved<T: Default + Clone>(v: &mut Vec<T>, now: &[usize], n: usize) {
            if v.is_empty() {
                return;
            }
            let mut to = vec![T::default(); n];
            v.drain(..).zip(now).for_each(|(x, &k)| to[k] = x);
            *v = to;
        }
        for t in &mut self.trains {
            moved(&mut t.engine.car_lens, now, n);
            moved(&mut t.engine.car_backs, now, n);
            t.cars.iter_mut().for_each(|c| c.good = now[c.good]);
            let lists = t.plan.iter_mut().chain(t.waiting.iter_mut().flat_map(|w| &mut w.1));
            lists.flat_map(|p| &mut p.cars).chain(&mut t.part_loaded).for_each(|g| *g = now[*g]);
        }
        for r in self.producers.iter_mut().flat_map(|p| &mut p.recipes) {
            r.input.iter_mut().chain(&mut r.output).for_each(|g| *g = now[*g]);
        }
        for p in &mut self.players {
            moved(&mut p.delivered, now, n);
            let s = &mut p.ai_state;
            s.last_good.iter_mut().chain(&mut s.shipped).for_each(|g| *g = now[*g]);
            for m in &mut s.missions {
                m.chain.iter_mut().chain(&mut m.stage).chain([&mut m.good]).for_each(|g| *g = now[*g]);
            }
        }
        for progress in self.players.iter_mut().filter_map(|p| p.progress.as_mut()) {
            progress.shipped.iter_mut().for_each(|s| s.0 = now[s.0]);
        }
        self.goals.shipped.iter_mut().for_each(|s| s.0 = now[s.0]);
        self.events.mayor.iter_mut().for_each(|m| m.good = now[m.good]);
        moved(&mut self.events.prices, now, n);
        if self.ai_prices.len() == n {
            moved(&mut self.ai_prices, now, n);
        } else {
            self.ai_prices.clear();
        }
    }
}

fn investor() -> usize {
    1
}

fn medium() -> u8 {
    1
}

/// The scenario starts on 1 January of its first era's iEraBeginYear: live, Southwest U.S. (era begin
/// month 9) opens in "January, 1850". iEraBeginMonth (era+4) does not set the date.
fn world_start(world: &World) -> Calendar {
    Calendar::starting(world.eras.first().map_or(crate::economy::START_YEAR, |e| e.begin.1), world.turns_per_month)
}

/// Train Table mode: the human's cash every tick.
pub const TABLE_CASH: i64 = 99_999_999;

// Version 2 readers silently ignore the placement flags and rebuild the wrong map.
const LEGACY_VERSION: u32 = 2;
const PLACEMENT_VERSION: u32 = 3;
const CITY_TYPES_VERSION: u32 = 4;

fn supported_version(version: u32) -> bool {
    matches!(version, LEGACY_VERSION | PLACEMENT_VERSION | CITY_TYPES_VERSION)
}

/// Auction length in world ticks (30 s) and the minimum left after a bid.
pub const AUCTION_TICKS: i32 = 120;
pub const AUCTION_EXTEND: i32 = 60;

/// The track of a quote, also of one refused.
fn allowed(q: Result<Quote>) -> Result<Quote> {
    q.or_else(|e| match e.downcast::<crate::network::Refused>()? {
        mut r if r.price.len() == 1 => Ok(r.price.remove(0)),
        r => Err(r.into()),
    })
}

/// City type of a level (Village 0 .. Metropolis 3).
/// Target `to` once piece `p` has been cut at `s` and its second part is piece `new`.
pub(crate) fn after_cut(to: Target, p: usize, s: f32, new: usize) -> Target {
    match to {
        Target::Piece(q, x) if q == p && x > s => Target::Piece(new, x - s),
        _ => to,
    }
}

/// A place for a station on track (`Game::station_spot`).
#[derive(Clone, Copy, Debug)]
pub struct StationSpot {
    pub piece: usize,
    /// Arc length of its centre along the piece.
    pub arc: f32,
    pub at: [f32; 2],
    pub heading: f32,
    /// The building stands to the right of the piece's own direction.
    pub flip: bool,
}

/// World ticks an annex takes to load one car: its Load1..3 animation lasts 2 s in every annex model,
/// trunc(2 / 0.25 + 0.5). Cars at city stations have none and take one tick.
const LOADER_TICKS: u32 = 8;

/// What another place is to the one pointed at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deal {
    Itself,
    /// It takes what is made here.
    Demands,
    /// It makes what is taken here.
    Supplies,
}

#[derive(Clone, Copy, Debug)]
pub struct Partner {
    pub place: usize,
    pub good: Option<usize>,
    pub deal: Deal,
}

impl Game {
    pub fn new(world: World) -> Self {
        let producers = producers(&world);
        // B = C at scenario start; C over producers listing the good
        let markets = market_capacity(&producers, world.goods.len()).into_iter().map(Market::start).collect();
        let start = world_start(&world);
        let end_year = world.eras.last().map_or(0, |e| e.end.1);
        let met = world.eras.iter().map(|e| vec![false; e.conditions.len()]).collect();
        let plain = world.engines.iter().map(|e| (e.max_speed, e.speed0, e.power)).collect();
        let mut g = Self {
            world,
            net: Network::default(),
            players: vec![crate::players::Player::human()],
            actor: 0,
            trains: Vec::new(),
            calendar: start,
            producers,
            makers: Vec::new(),
            known: Default::default(),
            apart: Default::default(),
            markets,
            auction: None,
            auction_queue: Vec::new(),
            news: Vec::new(),
            news_at: Vec::new(),
            links: Vec::new(),
            column: Vec::new(),
            told: 0,
            view: None,
            raised: Vec::new(),
            year_seen: start.year,
            blocks: Vec::new(),
            traffic: Default::default(),
            ticks: 0,
            rng: 0x2D8A_5F31,
            streams: None,
            ai_turn: 0,
            ai_last: 0,
            ai_prices: Vec::new(),
            companies: vec![crate::stocks::Company::new(0)],
            month_seen: start.month,
            goals: crate::goals::Progress { end_year, met, ..Default::default() },
            terrain_dirty: None,
            difficulty: 1,
            routing: 1,
            events: Default::default(),
            pending_takeover: None,
            #[cfg(feature = "multiplayer")]
            decisions: Vec::new(),
            #[cfg(feature = "multiplayer")]
            scenario_rules: None,
            #[cfg(feature = "multiplayer")]
            scenario_events: Vec::new(),
            cues: Vec::new(),
            handled: Vec::new(),
            laid: Vec::new(),
            signal_orders: Vec::new(),
            held: None,
            towns: None,
            saved_towns: None,
            waiting: false,
            unlimited: false,
            metric: false,
            rules: Default::default(),
            plain,
            liked: Vec::new(),
        };
        g.note_makers(0);
        g
    }

    /// Build the cities up. In a new game this comes before anybody has track.
    pub fn open_towns(&mut self, install: &std::path::Path) {
        self.towns = crate::towns::Towns::new(install, &self.world, &self.net).map_err(|e| eprintln!("cities: {e:#}")).ok();
        self.tend_towns();
    }

    /// The cities grow, and make room for what has been built.
    pub fn tend_towns(&mut self) {
        if let Some(t) = &mut self.towns {
            let r = t.tick_with(&mut self.world, &self.net, self.saved_towns.take().as_ref());
            self.terrain_dirty = crate::earthworks::union(self.terrain_dirty, r);
            let n = self.world.cities.len();
            for (i, ind) in self.world.industries.iter().enumerate().filter(|x| x.1.city.is_some()) {
                self.producers[n + i].pos = [ind.pos[0], ind.pos[1], self.world.surface_at(ind.pos).0];
            }
        }
    }

    /// Show the cities what is being planned: the track, or a depot (its city, place and the way its
    /// track runs).
    pub fn plan_towns(&mut self, track: &[(crate::network::Curve, Vec<crate::structures::Span>)], depot: Option<(usize, [f32; 2], f32)>) {
        if let Some(t) = &mut self.towns {
            t.plan(&self.world, &self.net, track, depot);
        }
    }

    /// Track went away, or is about to.
    fn track_gone(&mut self, p: usize) {
        if let Some(t) = &mut self.towns {
            t.gone(&self.net.pieces[p].curve);
        }
    }

    /// A new game stands still until the human first spends or earns.
    pub fn wait_for_player(&mut self) {
        self.waiting = true;
    }

    /// Test mode: unlimited cash for the human.
    pub fn set_unlimited(&mut self) {
        self.unlimited = true;
        self.players[0].cash = TABLE_CASH;
    }

    /// The difficulty level in force (Investor when the XML is missing).
    pub fn level(&self) -> crate::world::Difficulty {
        self.world.difficulties.get(self.difficulty).cloned().unwrap_or_else(crate::world::Difficulty::investor)
    }

    /// By what level railroad `p` pays for track, trains and their upkeep and is paid for goods:
    /// a rival always as a Financier (since 1.1, there).
    pub fn level_of(&self, p: usize) -> crate::world::Difficulty {
        let financier = if self.players[p].ai { self.world.difficulties.get(2).cloned() } else { None };
        let mut level = financier.unwrap_or_else(|| self.level());
        let (r, side) = (&self.rules, self.side(p));
        level.track_cost *= r.track[side];
        level.train_cost *= r.engines[side];
        level.train_maint *= r.upkeep[side];
        level
    }

    /// Start a new game at difficulty `d`: every railroad's starting cash and the
    /// founders' shares (`iStartingCash`, `iStartingStock`).
    pub fn set_difficulty(&mut self, d: usize) {
        self.difficulty = d.min(self.world.difficulties.len().saturating_sub(1));
        for p in 0..self.players.len() {
            self.apply_start(p);
        }
    }

    pub(crate) fn apply_start(&mut self, p: usize) {
        let l = self.level();
        self.players[p].cash = (l.starting_cash as f64 * f64::from(self.rules.cash[self.side(p)])) as i64;
        let stock = l.starting_stock.min(crate::stocks::SHARES);
        let c = &mut self.companies[p];
        c.held[p] = stock;
        c.free = crate::stocks::SHARES - stock;
    }

    /// A quote at this difficulty and with the builder's patents on track, bridges and tunnels.
    fn priced(&self, q: Quote) -> Quote {
        use crate::events::{BRIDGE_COST, TRACK_COST, TUNNEL_COST};
        q.priced([TRACK_COST, BRIDGE_COST, TUNNEL_COST].map(|k| self.patent_mod(self.actor, k)), self.level_of(self.actor).track_cost)
    }

    /// The same for a plan that cannot be laid too.
    fn with_price(&self, q: Result<Quote>) -> Result<Quote> {
        q.map(|q| self.priced(q)).map_err(|e| match e.downcast::<crate::network::Refused>() {
            Ok(mut r) => {
                r.price = r.price.into_iter().map(|q| self.priced(q)).collect();
                r.into()
            }
            Err(e) => e,
        })
    }

    /// The price of a plan that cannot be laid, when that is more than there is in cash.
    pub fn too_dear<'a>(&self, e: &'a anyhow::Error) -> Option<&'a [Quote]> {
        let r = e.downcast_ref::<crate::network::Refused>().filter(|r| r.why != crate::network::Refused::BRIDGE)?;
        (r.price.iter().map(|q| q.total).sum::<i64>() > self.players[self.actor].cash).then_some(&r.price)
    }

    /// Price of an engine for the acting player (trunc(cost · fTrainCostModifier)).
    pub fn train_price(&self, e: &Engine) -> i64 {
        (e.cost as f32 * self.level_of(self.actor).train_cost) as i64
    }

    /// What a train is worth: its engine's price for its owner (`train_value`).
    pub fn train_value(&self, t: &Train) -> i64 {
        (t.engine.cost as f32 * self.level_of(t.owner).train_cost) as i64
    }

    /// What is given for a train when it is replaced; half of it when it is sold:
    /// trunc(25·value / (age in months + 25)).
    pub fn trade_in(&self, t: &Train) -> i64 {
        self.train_value(t) * 25 / (self.calendar.months(t.counter) as i64 + 25)
    }

    /// Write the game to `path` (JSON).
    pub fn save_game(&self, path: &std::path::Path) -> Result<()> {
        self.save_file().write(path)
    }

    /// The same for the game as it is now, written on another thread; tells when that is done.
    pub fn save_aside(&self, path: std::path::PathBuf) -> std::sync::mpsc::Receiver<Result<()>> {
        let (file, (tx, rx)) = (self.save_file(), std::sync::mpsc::channel());
        std::thread::spawn(move || {
            let _ = tx.send(file.write(&path));
        });
        rx
    }

    fn save_file(&self) -> SaveFile {
        SaveFile {
            version: if self.world.layout.inherit_city_types
                || self.world.layout.manhattan
                || self.world.layout.regional
                || self.world.files.folder.eq_ignore_ascii_case("Santa")
            {
                CITY_TYPES_VERSION
            } else {
                LEGACY_VERSION
            },
            scenario: self.world.name.clone(),
            folder: self.world.files.folder.clone(),
            layout: self.world.layout,
            net: self.net.clone(),
            players: self.players.clone(),
            trains: self.trains.clone(),
            calendar: self.calendar,
            producers: self.producers.clone(),
            markets: self.markets.clone(),
            goods: self.world.goods.iter().map(|g| g.name.clone()).collect(),
            auction: self.auction.clone(),
            auction_queue: self.auction_queue.clone(),
            news: self.news.clone(),
            news_at: self.news_at.clone(),
            links: self.links.clone(),
            column: self.column.clone(),
            view: self.view,
            year_seen: self.year_seen,
            industries: self.world.industries.clone(),
            towns: self.towns.as_ref().map(|t| t.save()).or_else(|| self.saved_towns.clone()),
            ticks: self.ticks,
            rng: self.rng,
            streams: self.streams.clone(),
            ai_turn: self.ai_turn,
            ai_last: self.ai_last,
            ai_prices: self.ai_prices.clone(),
            companies: self.companies.clone(),
            month_seen: self.month_seen,
            goals: self.goals.clone(),
            difficulty: self.difficulty,
            routing: self.routing,
            events: self.events.clone(),
            waiting: self.waiting.then_some(self.players[0].cash),
            unlimited: self.unlimited,
            pending_takeover: self.pending_takeover,
            #[cfg(feature = "multiplayer")]
            decisions: self.decisions.clone(),
            #[cfg(feature = "multiplayer")]
            scenario_rules: self.scenario_rules.clone(),
            rules: self.rules.clone(),
            terrain: Some(crate::earthworks::export(&self.world)),
        }
    }

    /// The scenario's folder (or the player's map) and the map layout of a save, to load its world first.
    pub fn saved_map(install: &std::path::Path, path: &std::path::Path) -> Result<(String, Layout)> {
        #[derive(serde::Deserialize)]
        struct Head {
            version: u32,
            scenario: String,
            #[serde(default)]
            folder: String,
            #[serde(default = "Layout::old")]
            layout: Layout,
        }
        let bytes = std::fs::read(path)?;
        let h: Head = serde_json::from_slice(&bytes)?;
        if h.folder.starts_with(crate::maps::PREFIX) {
            return Ok((h.folder, h.layout));
        }
        // older saves know the map's name alone
        let folder = crate::world::scenarios(install)
            .into_iter()
            .find(|(f, n)| *n == h.scenario || *f == h.scenario)
            .with_context(|| format!("no map {}", h.scenario))?
            .0;
        let mut layout = h.layout;
        // Two early Super builds wrote version 3 without marking which city sizes they used.
        // Fixed maps can have identical sites but require different city levels.
        if h.version == PLACEMENT_VERSION && !layout.inherit_city_types && folder.eq_ignore_ascii_case("Santa") {
            let file: SaveFile = serde_json::from_slice(&bytes)?;
            if !file.city_layout_matches(&World::load_layout(install, &folder, layout)?) {
                layout.inherit_city_types = true;
            }
        }
        Ok((folder, layout))
    }

    /// Why the file `path` cannot be loaded, in the original's words; None when it can.
    pub fn bad_save(path: &std::path::Path) -> Option<&'static str> {
        #[derive(serde::Deserialize)]
        struct Head {
            version: u32,
            #[allow(dead_code)]
            scenario: String,
        }
        let bytes = std::fs::read(path).unwrap_or_default();
        match serde_json::from_slice::<Head>(&bytes) {
            Err(_) => Some("The file type is incorrect."),
            Ok(h) if !supported_version(h.version) => Some("The file version is invalid."),
            Ok(_) => serde_json::from_slice::<SaveFile>(&bytes).is_err().then_some("File version may be incorrect."),
        }
    }

    /// Load a game saved by [`Game::save_game`] onto freshly loaded scenario data.
    pub fn load_game(mut world: World, path: &std::path::Path) -> Result<Self> {
        let mut f: SaveFile = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(supported_version(f.version), "Save version {} is not supported", f.version);
        ensure!(f.scenario == world.name, "Save is for {}, not {}", f.scenario, world.name);
        if f.version == PLACEMENT_VERSION && (f.layout.cities || world.files.folder.eq_ignore_ascii_case("Santa")) {
            ensure!(f.city_layout_matches(&world), "Saved city positions or levels do not match this map");
            f.layout.inherit_city_types = world.layout.inherit_city_types;
        }
        ensure!(f.layout == world.layout, "Save is for another map of {}", world.name);
        ensure!(f.producers.len() == world.cities.len() + f.industries.len(), "Save does not match the map");
        // the numbers of its goods today
        let now: Option<Vec<usize>> = if f.goods.is_empty() {
            (0..f.markets.len()).map(|k| world.goods.iter().position(|g| g.before == k)).collect()
        } else {
            f.goods.iter().map(|n| world.goods.iter().position(|g| g.name == *n)).collect()
        };
        // kinds of industries, bridges and tunnels, and patents it has only by number
        let known = f.industries.iter().all(|i| i.ty < world.industry_types.len())
            && f.net.pieces.iter().flat_map(|p| &p.spans).all(|s| {
                let kind = world.structures.types(s.kind).get(s.ty);
                kind.is_some_and(|t| s.pieces.iter().all(|&k| k < t.list(s.side).len()))
            })
            && f.auction.iter().chain(&f.auction_queue).all(|a| a.patent.is_none_or(|k| k < world.patents.len()));
        let Some(now) = now.filter(|n| known && f.markets.len() == n.len()) else { bail!("Save was made with other mods") };
        f.renumber(&now, world.goods.len());
        for (c, p) in world.cities.iter_mut().zip(&f.producers) {
            c.level = p.level;
        }
        world.industries = f.industries;
        let mut g = Game::new(world);
        g.saved_towns = f.towns;
        g.set_rules(f.rules);
        g.net = f.net;
        g.net.stations.iter_mut().for_each(|s| g.world.depots.know(s));
        // older saves do not say which place in its owner's list a station has
        for i in 0..g.net.stations.len() {
            let s = &g.net.stations[i];
            if g.net.stations[..i].iter().any(|o| (o.owner, o.slot) == (s.owner, s.slot)) {
                g.net.stations[i].slot = g.net.free_slot(s.owner);
            }
            // nor where it stands on its tracks
            g.net.settle(i);
        }
        g.players = f.players;
        g.players.iter_mut().for_each(|p| p.add_up());
        g.trains = f.trains;
        // (one moved to another route for money had the number of the first until now)
        for i in 1..g.trains.len() {
            let t = &g.trains[i];
            if g.trains[..i].iter().any(|o| (o.owner, o.slot) == (t.owner, t.slot)) {
                g.trains[i].slot = g.free_slot(t.owner);
            }
        }
        // an engine is what the game's files say of it now; when its mod has been left out, the
        // newest the map had then takes its place
        for t in &mut g.trains {
            let (all, old) = (&g.world.engines, &t.engine);
            let fits = |e: &&Engine| e.year <= old.year && (old.passengers_and_mail_only || !e.passengers_and_mail_only);
            let newest = |of: &[Engine]| of.iter().filter(fits).max_by_key(|e| e.year).cloned();
            let same = all.iter().find(|e| e.name == old.name).cloned();
            if let Some(e) = same.or_else(|| newest(&all[..g.world.own_engines])).or_else(|| newest(all)) {
                t.engine = e;
            }
        }
        g.calendar = f.calendar;
        g.producers = f.producers;
        // a good that a mod has added since begins its market now
        for (m, k) in f.markets.into_iter().zip(now) {
            g.markets[k] = m;
        }
        // A multiplayer rejoin must preserve the live bid and countdown.
        let multiplayer = g.players.iter().any(|p| p.progress.is_some());
        if multiplayer {
            g.begin_as_loaded();
        }
        (g.auction, g.auction_queue) = (f.auction, f.auction_queue);
        if !multiplayer {
            g.begin_as_loaded();
        }
        (g.news, g.news_at) = (f.news, f.news_at);
        (g.links, g.column, g.view) = (f.links, f.column, f.view);
        g.told = g.news.len();
        g.mend_news();
        g.year_seen = f.year_seen;
        (g.ticks, g.rng, g.ai_turn, g.ai_last) = (f.ticks, f.rng, f.ai_turn, f.ai_last);
        g.streams = f.streams;
        g.ai_prices = f.ai_prices;
        (g.companies, g.month_seen) = (f.companies, f.month_seen);
        let months = g.calendar.year.saturating_sub(g.calendar.first_year()) * 12 + g.month_seen - 1;
        g.companies.iter_mut().for_each(|c| c.thin_out(months as usize));
        g.goals = f.goals;
        let left_out = std::mem::take(&mut g.goals.start_era);
        g.goals.won.splice(0..0, vec![false; left_out]);
        g.drop_late_eras();
        g.drop_rival_goals();
        g.difficulty = f.difficulty;
        g.routing = f.routing;
        g.events = f.events;
        g.waiting = f.waiting.is_some();
        g.unlimited = f.unlimited;
        g.pending_takeover = f.pending_takeover;
        #[cfg(feature = "multiplayer")]
        {
            g.decisions = f.decisions;
            g.scenario_rules = f.scenario_rules;
        }
        // the ground as it was saved; older saves: the scenario ground, industry stamps, then
        // every track
        match &f.terrain {
            Some(cells) => g.terrain_dirty = crate::earthworks::import(&mut g.world, cells),
            None => {
                for p in 0..g.net.pieces.len() {
                    g.conform_piece(p);
                }
            }
        }
        // older saves: some track went through hills without its tunnels, and those side by side were
        // as any other. In all others they stay as they were built: a rival's are those of its plan,
        // which the ground would not give now.
        let old = !g.world.layout.apart;
        for p in (0..g.net.pieces.len()).filter(|_| old) {
            use crate::structures::Kind::Tunnel;
            let piece = &g.net.pieces[p];
            let s = &g.world.structures;
            let samples = crate::structures::sample(&g.world, s, &piece.curve);
            let beside = g.net.beside_tunnel(&piece.curve, &samples, piece.owner, Some(p));
            if beside.iter().any(|b| !b.is_empty()) || !piece.spans.iter().any(|s| s.kind == Tunnel) {
                let found = crate::structures::find(s, &piece.curve, &samples, g.calendar.year, piece.overlap, None, &beside);
                let spans = &mut g.net.pieces[p].spans;
                spans.retain(|s| s.kind != Tunnel);
                spans.extend(found.into_iter().filter(|s| s.kind == Tunnel));
            }
        }
        g.blocks = g.net.blocks();
        g.world.shore = crate::industries::shore_distance(&g.world, g.world.layout.exact);
        Ok(g)
    }

    /// Price of `amount` cars of good `g` today; for player `p` with the player's patents and
    /// difficulty (since 1.1, there).
    fn market_quote(&self, g: usize, amount: f32, p: Option<usize>) -> i32 {
        let pay = if self.world.goods[g].class < 2 { &self.rules.fares } else { &self.rules.freight };
        let own: Vec<f32> =
            p.map_or(Vec::new(), |p| self.patent_mods_good(p, g).chain([self.level_of(p).delivery_earn, pay[self.side(p)]]).collect());
        goods_quote(&self.world.goods[g], &self.markets[g], amount, self.calendar.year, self.world.first_year, &own).unwrap_or(0)
    }

    /// What railroad `p` is paid for a full car of good `g` today.
    pub(crate) fn price_for(&self, p: usize, g: usize) -> i32 {
        self.market_quote(g, 1.0, Some(p))
    }

    /// Price of a full car of good `g` today, no patent counted.
    pub fn car_price(&self, g: usize) -> i32 {
        self.market_quote(g, 1.0, None)
    }

    /// What a full car of good `g` is worth to the player (the list of goods since 1.1).
    pub fn price_for_you(&self, g: usize) -> i32 {
        self.market_quote(g, 1.0, Some(0))
    }

    /// New Year: the prices go on record.
    fn record_prices(&mut self) {
        let n = self.world.goods.len();
        self.events.prices.resize(n, Vec::new());
        for g in 0..n {
            let price = self.car_price(g);
            self.events.prices[g].push(price);
        }
    }

    /// Who brings a good to market, the largest share of the deliveries first: (player, %),
    /// rounded down.
    pub fn leaders(&self, good: usize) -> Vec<(usize, u32)> {
        let n = |p: usize| self.players[p].delivered.get(good).copied().unwrap_or(0);
        let all: u32 = (0..self.players.len()).map(n).sum();
        let mut v: Vec<(usize, u32)> = (0..self.players.len()).filter(|&p| n(p) > 0).map(|p| (p, n(p) * 100 / all)).collect();
        v.sort_by_key(|&(p, _)| std::cmp::Reverse(n(p)));
        v
    }

    /// A text over the map for the player whose turn it is: what they paid (red)
    /// or got (green) at `at`.
    fn raise(&mut self, owner: usize, text: String, at: [f32; 3], gain: bool) {
        raise(&mut self.raised, Raised { owner, text, at, gain });
    }

    fn spend(&mut self, what: String, amount: i64) -> Result<()> {
        let line = match what.split(' ').next() {
            Some("Track") => "Tracks",
            Some("Industry") => "Industries",
            Some("Train") => "Trains",
            // category 7 of the original
            Some("Transfer") => "Train Rerouting",
            _ => "Stations",
        };
        // the player buys trains, engines and transfers into debt: from the buttons
        //  to the commands nothing asks
        let credit = !self.players[self.actor].ai && matches!(line, "Trains" | "Train Rerouting");
        ensure!(credit || amount <= self.players[self.actor].cash, "Not enough cash ({} needed)", money(amount));
        self.players[self.actor].cash -= amount;
        self.players[self.actor].outlay += amount;
        self.players[self.actor].book(self.calendar.year, line, -amount);
        if !what.starts_with("Industry") {
            self.players[self.actor].capital += amount;
        }
        if amount != 0 {
            self.waiting = false;
        }
        self.players[self.actor].ledger.push((what, -amount));
        Ok(())
    }

    /// Station centre in world XYZ, at the height of its track (not of the ground, which a loaded
    /// game rebuilds without the earthworks of deleted track).
    pub fn station_xyz(&self, s: usize) -> [f32; 3] {
        self.net.station_centre(s)
    }

    /// Producers a station serves: the city followed by its in-city
    /// industries, or the one industry of an annex.
    pub fn station_producers(&self, s: usize) -> Vec<usize> {
        let n = self.world.cities.len();
        match self.net.stations[s].serves {
            Serves::City(c) => std::iter::once(c)
                .chain((0..self.world.industries.len()).filter(|&i| self.world.industries[i].city == Some(c)).map(|i| n + i))
                .collect(),
            Serves::Industry(i) => vec![n + i],
        }
    }

    /// What a station is called: "Eloy Depot", an annex like its industry
    /// ("Eloy Maize Co.").
    pub fn station_label(&self, s: usize) -> String {
        match self.net.stations[s].serves {
            Serves::City(c) => self.net.station_called(s).replace("@CITY", &self.world.cities[c].name),
            Serves::Industry(i) => self.producers[self.world.cities.len() + i].name.clone(),
        }
    }

    /// Mail bags on the platform of a city's station, 0…4 (from every producer of
    /// mail it serves): one for any mail at all, then one more from 1, 2 and 3 wagons, each
    /// times the producer's level + 1.
    pub fn mail_bags(&self, s: usize) -> Option<usize> {
        let mail = self.world.goods.iter().position(|g| g.name == "Mail")?;
        let Serves::City(_) = self.net.stations[s].serves else { return None };
        let from = self.station_producers(s).into_iter().rfind(|&p| self.producers[p].makes(mail));
        Some(from.map_or(0, |p| {
            let (n, p) = (self.producers[p].available(mail), &self.producers[p]);
            let full = (1..4).filter(|&i| n >= (i * (p.level + 1)) as f32).count();
            full + usize::from(n > 0.0)
        }))
    }

    /// People on the platform of a city's station, and how many of them fill a car: all there is room for when the town has as many as it can hold.
    pub fn people(&self, s: usize) -> (usize, usize) {
        let st = &self.net.stations[s];
        let good = self.world.goods.iter().position(|g| g.is_passenger());
        let (Serves::City(c), Some(good)) = (st.serves, good) else { return (0, 0) };
        let town = &self.producers[c];
        let holds: f32 = town.recipes.iter().filter(|r| r.output == Some(good)).map(|r| r.max).sum();
        if holds <= 0.0 {
            return (0, 0);
        }
        let room = st.def.max_passengers as usize;
        let n = |carloads: f32| ((room as f32 * (carloads / holds) + 0.5) as usize).min(room);
        (n(town.available(good)), n(1.0))
    }

    /// City or industry `p`, a city with the industries in it.
    pub fn with_works(&self, p: usize) -> Vec<usize> {
        let n = self.world.cities.len();
        let works = (0..self.world.industries.len()).filter(|&i| p < n && self.world.industries[i].city == Some(p)).map(|i| n + i);
        std::iter::once(p).chain(works).collect()
    }

    /// How far city or industry `q` is from a place, its own size taken off: the squares of the
    /// distance over the ground and of half the diagonal of its box.
    pub fn away_from(&self, q: usize, at: [f32; 3]) -> f32 {
        let reach = match q.checked_sub(self.world.cities.len()) {
            None => 300.0 + 100.0 * self.world.cities[q].level as f32,
            Some(i) => self.world.industry_types[self.world.industries[i].ty].half_diag,
        };
        let p = self.seen_at(q);
        (p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2) - reach.powi(2)
    }

    /// City or industry `p` itself, then every place it trades with, the nearest first, joined by rail or not, each with the dearest good that changes hands; one
    /// waiting to be fetched goes before those that are not.
    pub fn trade_partners(&self, p: usize) -> Vec<Partner> {
        let n = self.world.cities.len();
        let own = self.with_works(p);
        // an industry outside the cities stands for what it makes
        let makes = if p >= n && !self.producers[p].in_city { self.producers[p].recipes.iter().find_map(|r| r.output) } else { None };
        let mut out = vec![Partner { place: p, good: makes, deal: Deal::Itself }];
        let from = self.seen_at(p);
        let mut others: Vec<(f32, usize)> =
            (0..self.producers.len()).filter(|q| !own.contains(q)).map(|q| (self.away_from(q, from), q)).collect();
        others.sort_by(|a, b| a.0.total_cmp(&b.0));
        let here = |g: usize| own.iter().map(|&q| self.producers[q].available(g)).sum::<f32>();
        for (_, q) in others {
            let there = &self.producers[q];
            let mut best: Option<(bool, i32, Partner)> = None;
            for r in own.iter().flat_map(|&o| &self.producers[o].recipes) {
                let gives = r.input.filter(|&g| there.makes(g)).map(|g| (g, Deal::Supplies, there.available(g) > 0.0));
                let takes = r.output.filter(|&g| there.accepts(g)).map(|g| (g, Deal::Demands, here(g) > 0.0));
                for (g, deal, ready) in gives.into_iter().chain(takes) {
                    let price = self.car_price(g);
                    if best.as_ref().is_none_or(|b| (ready && !b.0) || (ready == b.0 && price > b.1)) {
                        best = Some((ready, price, Partner { place: q, good: Some(g), deal }));
                    }
                }
            }
            out.extend(best.map(|b| b.2));
        }
        out
    }

    /// New messages come into the column and old ones leave it: that of a train that
    /// stands still when it moves, at the soonest after its time, or at once when it is gone.
    pub fn tend_column(&mut self) {
        for k in self.told..self.news.len() {
            let train = match self.news_link(k) {
                Some(crate::events::Link::Train(id)) => Some(*id),
                _ => None,
            };
            self.column.push(Shown { message: k, until: self.ticks + SHOWN_TICKS, train, brief: false });
        }
        self.told = self.news.len();
        let (trains, news, now) = (&self.trains, &mut self.news, self.ticks);
        self.column.retain(|a| {
            let stays = match a.train {
                Some(id) => trains.iter().find(|t| t.id == id).is_some_and(|t| a.until > now || t.stuck >= crate::train::STUCK_TICKS),
                None if a.brief => a.until > now,
                None => return a.until > now,
            };
            if !stays {
                news[a.message].clear();
            }
            stays
        });
        let over = self.column.len().saturating_sub(MOST_SHOWN);
        self.column.drain(..over);
    }

    /// Nothing is kept of a message that is no longer in `news`, in the column or beside it.
    pub(crate) fn mend_news(&mut self) {
        let n = self.news.len();
        self.told = self.told.min(n);
        self.column.retain(|a| a.message < n);
        self.links.retain(|l| l.0 < n);
        self.news_at.retain(|a| a.0 < n);
    }

    /// A message for the column alone, gone in under three seconds.
    pub fn note(&mut self, line: &str) {
        self.tend_column();
        self.column.push(Shown { message: self.told, until: self.ticks + BRIEF_TICKS, train: None, brief: true });
        self.news.push(line.into());
        self.told = self.news.len();
    }

    /// The right button sends message `k` out of the column; one of a train that
    /// stands still stays until the train moves.
    pub fn dismiss(&mut self, k: usize) {
        self.column.iter_mut().filter(|a| a.message == k).for_each(|a| a.until = 0);
        self.tend_column();
    }

    /// Does message `k` stand in the column still?
    pub fn in_column(&self, k: usize) -> bool {
        self.column.iter().any(|a| a.message == k)
    }

    /// Where message `k` happened.
    pub fn news_place(&self, k: usize) -> Option<[f32; 2]> {
        self.news_at.iter().find(|n| n.0 == k).map(|n| n.1)
    }

    /// Places that make good `g`, and those that only take it: the minimap's
    /// marks for the good pointed at in the list.
    pub fn good_places(&self, g: usize) -> (Vec<usize>, Vec<usize>) {
        let all = || 0..self.producers.len();
        let makes = |&p: &usize| self.producers[p].recipes.iter().any(|r| r.output == Some(g));
        (all().filter(makes).collect(), all().filter(|p| !makes(p) && self.producers[*p].accepts(g)).collect())
    }

    /// Unload train `i` at `stations[1]`: each loaded car from
    /// another station is split equally between the station's producers accepting its
    /// good; each share is paid separately and stocked as their input. Cars nobody
    /// accepts keep their load.
    fn deliver(&mut self, i: usize) -> u32 {
        let mut actions = 0;
        let at = self.trains[i].stations[1];
        let local = self.station_producers(at);
        // good by good, in the order of their first loaded cars
        let cars = &self.trains[i].cars;
        let mut order: Vec<usize> = (0..cars.len()).filter(|&c| cars[c].amount > 0.0).collect();
        order.sort_by_key(|&c| cars.iter().position(|d| d.amount > 0.0 && d.good == cars[c].good));
        for c in order {
            let car = self.trains[i].cars[c].clone();
            if car.source == Some(at) {
                continue;
            }
            // (from where its station stands now, though it has moved since)
            let Some((from, from_city)) = car.source.map(|s| (self.station_xyz(s), self.station_city(s))).or(car.origin) else {
                continue;
            };
            let takers: Vec<usize> = local.iter().copied().filter(|&p| self.producers[p].accepts(car.good)).collect();
            if takers.is_empty() {
                continue;
            }
            actions += 1;
            // ShipGoods counts +1 per car delivered
            self.record_shipment(self.actor, car.good, from_city, at, 1.0);
            let shipped = &mut self.players[self.actor].ai_state.shipped;
            if !shipped.contains(&car.good) {
                shipped.push(car.good);
            }
            let share = car.amount / takers.len() as f32;
            let multiplier = self.net.stations[at].def.multiplier;
            let at_car = self.trains[i].car_xyz(&self.net, c);
            for (k, p) in takers.into_iter().enumerate() {
                let good = &self.world.goods[car.good];
                let mut quote = self.market_quote(car.good, share, Some(self.actor));
                if good.class == 1 && self.trains[i].title.is_some() {
                    // a named train draws 10 % more passengers
                    quote += (quote as f32 * 0.1_f32) as i32;
                }
                match receipt(good, from, self.producers[p].pos, car.counter, quote, multiplier) {
                    Ok(amount) => {
                        // plus an AI's slush fund on cash
                        let earned = amount as i64;
                        let cash_gain = earned + self.players[self.actor].slush;
                        crate::tally::gift(self.actor, cash_gain - earned);
                        if cash_gain != 0 {
                            self.waiting = false;
                        }
                        let what = format!("{} to {}", good.name, self.producers[p].name);
                        self.players[self.actor].cash += cash_gain;
                        self.players[self.actor].count_delivery(car.good);
                        self.players[self.actor].book(self.calendar.year, &good.name, earned);
                        self.players[self.actor].income += earned;
                        self.players[self.actor].month[0] += earned;
                        self.players[self.actor].ledger.push((what, cash_gain));
                        self.industry_credit(p, earned);
                        self.trains[i].earned += earned;
                        let slot = self.calendar.slot();
                        self.trains[i].stats.earn(slot, earned);
                        if earned > 0 {
                            let at = [at_car[0], at_car[1], at_car[2] + 150.0 + 50.0 * k as f32];
                            self.raise(self.actor, format!("+{}", money(earned)), at, true);
                        }
                    }
                    Err(e) => eprintln!("delivery not paid: {e:#}"),
                }
                self.markets[car.good].delivered(share);
                self.producers[p].receive(car.good, share);
                self.grow(p, share);
            }
            #[cfg(feature = "multiplayer")]
            if self.scenario_rules.is_some() {
                // A car can supply several producers. Count the car once, independent of receipts and rendering.
                self.scenario_events.push(crate::session::scenario::Event::Delivered {
                    company: self.actor as u8,
                    train: self.trains[i].id as u64,
                    good: car.good as u32,
                    station: self.net.stations[at].session_id,
                });
            }
            self.mayor_delivery(at, car.good, car.amount);
            self.handle(i, c, at, car.good, false);
            let car = &mut self.trains[i].cars[c];
            car.amount = 0.0;
            car.source = None;
            car.origin = None;
            car.counter = 0;
            break;
        }
        actions
    }

    /// Train `i` stands at a stop with cargo for it still on board ("Unloading at").
    pub fn unloading(&self, i: usize) -> bool {
        let t = &self.trains[i];
        let at = t.stations[1];
        t.serving.is_some()
            && t.cars.iter().any(|c| {
                c.amount > 0.0 && c.source != Some(at) && self.station_producers(at).iter().any(|&p| self.producers[p].accepts(c.good))
            })
    }

    /// Cars already on a train keep the style and hookups they had when added.
    pub fn new_car(&self, engine: &Engine, good: usize) -> crate::economy::Car {
        let mut car = engine.new_car(good);
        let style = engine.passenger_style(self.calendar.year);
        if style != engine.car
            && self.standard_coach(good)
            && let Some(body) = &mut car.body
        {
            body.style = style.to_string();
            if style == crate::steel::STYLE && self.rules.long_passenger_cars {
                (body.len, body.back) = (crate::steel::LONG, -crate::steel::LONG * 0.5);
            }
        }
        car
    }

    /// A map may give even the ordinary passenger and mail goods its own models.
    pub(crate) fn standard_coach(&self, good: usize) -> bool {
        let Some(g) = self.world.goods.get(good) else { return false };
        let model = match g.name.as_str() {
            "Passengers" => "Passenger_Car.kfm",
            "Mail" => "Mail_Car.kfm",
            _ => return false,
        };
        self.world.car_types.iter().find(|c| c.good == good).is_some_and(|c| c.kfm.eq_ignore_ascii_case(model))
    }

    /// One action at the stop train `i` stands at:
    /// unload a car, drop a car the stop's list has no place for (with its cargo), add a missing
    /// one, put one in the station's queue for loading. Once there was nothing to unload or drop, that
    /// part is over for this stop. Cars are added only where the station
    /// makes their good, 8 at most. While another train is being loaded here it only waits.
    /// False when there is nothing left to do.
    fn service(&mut self, i: usize) -> bool {
        let at = self.trains[i].stations[1];
        let turn = self.turn_time(self.net.stations[at].def.turn_time);
        self.trains[i].serving = Some(turn);
        if self.trains[i].loading.is_some() {
            self.trains[i].state = TrainState::Stopped(2);
            return true;
        }
        let taken = self.trains.iter().any(|t| t.loading.is_some() && t.stations[1] == at);
        // (one just bought or moved to a new route starts with what it has: the counter of its stops is 0)
        // At the end of the loop it is only unloaded; the next one begins first.
        let starting = self.trains[i].arrivals == 0 || self.trains[i].begun;
        let ends = self.trains[i].loop_ends();
        let empties = !taken && !starting && !self.trains[i].emptied;
        let moves = self.trains[i].first_move != 0.0 || self.trains[i].pulls_up(&self.net);
        if empties && moves && self.has_to_empty(i) && self.pull_up(i) {
            (self.trains[i].leg_sum, self.trains[i].leg_steps) = (0.0, 0);
            return true;
        }
        let unloads = empties && (self.deliver(i) > 0 || self.drop_surplus_car(i));
        self.trains[i].emptied |= !taken && !starting && !unloads;
        let acted = taken
            || unloads
            || !ends && {
                let add = self.missing_car(i);
                let load = if add.is_none() { self.next_load(i) } else { None };
                let some = add.is_some() || matches!(load, Some(Some(_)));
                if some && self.trains[i].first_move != 0.0 && self.pull_up(i) {
                    return true;
                } else if some && !self.may_turn(i) || some && self.trains[i].turn_at_stop(&self.net) {
                    true
                } else if some && self.pull_up(i) {
                    return true;
                } else if let Some(g) = add {
                    let car = self.new_car(&self.trains[i].engine, g);
                    self.trains[i].cars.push(car);
                    self.trains[i].unlisted = false;
                    true
                } else if let Some(Some(car)) = load {
                    if self.trains[i].queued.iter().all(|q| q.car != car) {
                        let last = self.trains.iter().flat_map(|t| &t.queued).map(|q| q.place).max().unwrap_or(0);
                        let full = self.waiting(i);
                        self.trains[i].queued.push(crate::train::Queued { car, place: last + 1, full });
                    }
                    true
                } else {
                    false
                }
            };
        if acted {
            self.update_load(i);
            // the next action comes after `turn` steps; this step's countdown takes one more
            self.trains[i].state = TrainState::Stopped(turn + 2);
        }
        acted
    }

    /// Whether train `i` has a car to unload or to drop at its stop.
    fn has_to_empty(&self, i: usize) -> bool {
        let t = &self.trains[i];
        let (at, local) = (t.stations[1], self.station_producers(t.stations[1]));
        let sold =
            |c: &crate::economy::Car| c.amount > 0.0 && c.source != Some(at) && local.iter().any(|&p| self.producers[p].accepts(c.good));
        t.cars.iter().any(sold) || self.surplus_car(i).is_some()
    }

    /// Of a good with more cars than the stop's list has, the first car.
    fn surplus_car(&self, i: usize) -> Option<usize> {
        let t = &self.trains[i];
        let plan = t.plan.get(t.leg)?;
        t.cars.iter().position(|c| t.with_good(c.good) > plan.with_good(c.good))
    }

    /// It goes, loaded or not.
    fn drop_surplus_car(&mut self, i: usize) -> bool {
        let Some(k) = self.surplus_car(i) else { return false };
        let t = &mut self.trains[i];
        t.cars.remove(k);
        t.queued.retain(|q| q.car != k);
        t.queued.iter_mut().filter(|q| q.car > k).for_each(|q| q.car -= 1);
        true
    }

    /// First good of the stop's list that has more cars there than on the train and is made here:
    /// they are added good by good, not in the order of the list.
    fn missing_car(&self, i: usize) -> Option<usize> {
        let t = &self.trains[i];
        if t.cars.len() >= 8 {
            return None;
        }
        let plan = t.plan.get(t.leg)?;
        let local = self.station_producers(t.stations[1]);
        plan.cars.iter().copied().find(|&g| t.with_good(g) < plan.with_good(g) && local.iter().any(|&p| self.producers[p].makes(g)))
    }

    /// Whether car `c` of train `i` still takes cargo at its stop: an empty one, unless a car of
    /// its good was already loaded less than full; with "wait for full load" any that is not full.
    fn wants_cargo(&self, i: usize, c: &crate::economy::Car) -> bool {
        (self.waiting(i) && c.amount < 1.0) || (c.amount <= 0.0 && !self.trains[i].part_loaded.contains(&c.good))
    }

    fn waiting(&self, i: usize) -> bool {
        let t = &self.trains[i];
        t.plan.get(t.leg).is_some_and(|p| p.wait_full)
    }

    /// Cargo of `good` ready at station `s`.
    fn ready(&self, s: usize, good: usize) -> f32 {
        self.station_producers(s).iter().map(|&p| self.producers[p].available(good)).sum()
    }

    /// The first car of train `i` the station has cargo for, as the car to queue: the first empty
    /// one of that good. `Some(None)`: only a part-filled car wants it, and none is ever topped
    /// up, so the train leaves.
    fn next_load(&self, i: usize) -> Option<Option<usize>> {
        let t = &self.trains[i];
        let c = t.cars.iter().find(|c| self.wants_cargo(i, c) && self.ready(t.stations[1], c.good) > 0.0)?;
        Some(t.cars.iter().position(|d| d.good == c.good && d.amount <= 0.0))
    }

    /// Length of the cars of train `i` ahead of the first one its stop has still to fill
    /// (cars not on the stop's list do not count).
    fn lead(&self, i: usize) -> f32 {
        let t = &self.trains[i];
        let Some(plan) = t.plan.get(t.leg) else { return 0.0 };
        let local = self.station_producers(t.stations[1]);
        let mut left = plan.cars.clone();
        let mut sum = 0.0;
        for c in &t.cars {
            let Some(k) = left.iter().position(|&g| g == c.good) else { continue };
            left.remove(k);
            if self.wants_cargo(i, c) && local.iter().any(|&p| self.producers[p].makes(c.good)) {
                break;
            }
            sum += t.car_len(c);
        }
        sum
    }

    /// At an annex, move on so that the next car stands under the loader, or back at once when its
    /// list of cars has changed meanwhile, before a car is emptied or dropped as well; elsewhere a new
    /// train goes to its place, and one whose place a new route has moved. True when it has to.
    fn pull_up(&mut self, i: usize) -> bool {
        let lead = self.lead(i);
        let t = &mut self.trains[i];
        let first = std::mem::take(&mut t.first_move);
        let to = t.annex_pos(&self.net, lead).unwrap_or(t.dist + first);
        if (to - t.dist).abs() <= 0.01 {
            return false;
        }
        t.limit = to;
        t.state = TrainState::Running;
        true
    }

    /// World tick of the stations' queues: where no train is being loaded, the
    /// first car in line is, as full as the stock allows; one of a train that waits for a full
    /// load only when there is enough to fill it, else the next in line goes first.
    fn loading_tick(&mut self) {
        for t in &mut self.trains {
            t.loading = t.loading.and_then(|n| n.checked_sub(1));
        }
        // player by player, as the stations are on their lists
        let queued =
            |(i, t): (usize, &Train)| t.queued.iter().map(|q| (t.owner, t.stations[1], q.place, i, q.car, q.full)).collect::<Vec<_>>();
        let mut line: Vec<_> = self.trains.iter().enumerate().flat_map(queued).collect();
        line.sort_unstable();
        for (_, s, _, i, car, wait) in line {
            if self.trains.iter().any(|t| t.loading.is_some() && t.stations[1] == s) {
                continue;
            }
            let Some(c) = self.trains[i].cars.get(car) else {
                self.trains[i].queued.retain(|q| q.car != car);
                continue;
            };
            let (good, need) = (c.good, 1.0 - c.amount);
            if wait && self.ready(s, good) < need {
                continue;
            }
            let actor = std::mem::replace(&mut self.actor, self.trains[i].owner);
            self.load(i, car, s);
            self.actor = actor;
            let annex = matches!(self.net.stations[s].serves, Serves::Industry(_));
            let works = (LOADER_TICKS as f32 * self.rules.loading).round() as u32;
            let t = &mut self.trains[i];
            if t.cars[car].amount < 1.0 && !wait {
                t.part_loaded.push(good);
            }
            // the loader works as long on a car for which nothing is left
            t.queued.retain(|q| q.car != car);
            (t.loading, t.speed) = (Some(if annex { works } else { 0 }), 0.0);
            self.handle(i, car, s, good, true);
            self.update_load(i);
        }
    }

    /// Tell the front end about car `car` of train `i` at `station`.
    fn handle(&mut self, i: usize, car: usize, station: usize, good: usize, loaded: bool) {
        if self.handled.len() < 100 {
            let t = &self.trains[i];
            let at = t.platform(&self.net);
            let track = self.net.station_tracks(station).iter().position(|p| *p == at).unwrap_or(0);
            self.handled.push(Handled { train: i, car, station, track, good, loaded, at: t.car_xyz(&self.net, car) });
        }
    }

    /// Fill car `car` of train `i` at `station` from its producers' output stocks, producer by
    /// producer until it is full.
    fn load(&mut self, i: usize, car: usize, station: usize) {
        let mut total = 0.0f32;
        for p in self.station_producers(station) {
            let c = &mut self.trains[i].cars[car];
            if c.amount >= 1.0 {
                break;
            }
            let good = c.good;
            // (goods made of others: none left is news to the rivals at once)
            let stores =
                |q: &Producer| q.recipes.iter().filter(|r| r.output == Some(good) && r.input.is_some() && r.stock_out > 0.0).count();
            let before = stores(&self.producers[p]);
            let taken = self.producers[p].take(good, 1.0 - c.amount);
            c.amount += taken;
            if stores(&self.producers[p]) < before {
                self.ai_tear_card(p);
            }
            total += taken;
            self.markets[good].loaded(taken);
            // picking up cargo counts toward growth
            if taken > 0.0 {
                self.grow(p, taken);
            }
        }
        if total > 0.0 {
            let origin = (self.station_xyz(station), self.station_city(station));
            let c = &mut self.trains[i].cars[car];
            c.source = Some(station);
            c.origin = Some(origin);
            c.counter = 0;
        }
    }

    pub fn build_station(&mut self, centre: [f32; 2], heading: f32) -> Result<usize> {
        let serves = self.net.check_station(&self.world, centre, heading, self.actor)?;
        self.build_station_for(centre, heading, serves)
    }

    /// A free-standing station for a given place (`Network::build_station_for`).
    pub(crate) fn build_station_for(&mut self, centre: [f32; 2], heading: f32, serves: Serves) -> Result<usize> {
        self.net.builder = self.actor;
        let cost = self.station_cost(self.actor, self.world.new_station(serves, self.actor).build_cost);
        ensure!(cost <= self.players[self.actor].cash, "Not enough cash");
        let s = self.net.build_station_for(&self.world, centre, heading, serves)?;
        let name = self.net.stations[s].name.clone();
        // an annex stands on its industry's side
        if let Serves::Industry(i) = serves {
            let at = self.world.industries[i].at();
            self.net.stations[s].flip = (at[0] - centre[0]) * -heading.sin() + (at[1] - centre[1]) * heading.cos() > 0.0;
        }
        self.spend(format!("Station {name}"), cost)?;
        self.raise(self.actor, paid(cost), self.station_xyz(s), false);
        self.conform_piece(self.net.stations[s].piece);
        self.net.attach_new_station(s);
        self.station_added(s);
        Ok(s)
    }

    /// Where the player's station goes: with track of
    /// their own it always sits on it, at the place nearest to `cursor` however far; `None`
    /// before the first track, when it stands free.
    pub fn station_spot(&self, cursor: [f32; 2]) -> Option<StationSpot> {
        let (piece, t) = self.own_place(cursor)?;
        let curve = &self.net.pieces[piece].curve;
        let (p, heading, arc) = (curve.point(t), curve.heading(t), curve.arc_at(t));
        let at = [p[0], p[1]];
        // the building stands on the cursor's side, an annex on its industry's
        let toward = match crate::network::station_target(&self.world, at) {
            Some(Serves::Industry(i)) => self.world.industries[i].at(),
            _ => cursor,
        };
        let flip = (toward[0] - at[0]) * -heading.sin() + (toward[1] - at[1]) * heading.cos() > 0.0;
        Some(StationSpot { piece, arc, at, heading, flip })
    }

    /// The place of the player's track nearest to `cursor`:
    /// piece and curve parameter.
    fn own_place(&self, cursor: [f32; 2]) -> Option<(usize, f32)> {
        (0..self.net.pieces.len())
            .filter(|&p| self.net.pieces[p].owner == self.actor)
            .map(|p| (p, crate::network::nearest_point(&self.net.pieces[p].curve, cursor)))
            .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
            .map(|(p, (t, _))| (p, t))
    }

    /// Where the signal tool puts a signal for the cursor: the nearest place of the
    /// player's track, however far, or its end when that is within 100. Piece and arc length.
    pub fn signal_at_cursor(&self, cursor: [f32; 2]) -> Option<(usize, f32)> {
        let (p, t) = self.own_place(cursor)?;
        let c = &self.net.pieces[p].curve;
        let end = 100.0 / c.length;
        let s = if t < end {
            0.0
        } else if t > 1.0 - end {
            c.length
        } else {
            c.arc_at(t)
        };
        Some((p, s))
    }

    /// What a station at `spot` would serve, or why it cannot stand there.
    pub fn check_station_spot(&self, spot: &StationSpot) -> Result<Serves> {
        self.net.check_serves(&self.world, spot.at, self.actor)
    }

    /// How high one stands there: as high as the rails, but a depot no more than 60 over
    /// the ground, so that of a bridge is below it.
    pub fn station_height(&self, spot: &StationSpot, annex: bool) -> f32 {
        let rails = self.net.pieces[spot.piece].curve.point_at(spot.arc)[2];
        if annex { rails } else { rails.min(self.world.sample_height(spot.at) + 60.0) }
    }

    /// Build a station on the player's track.
    pub fn build_station_at(&mut self, spot: &StationSpot) -> Result<usize> {
        let serves = self.check_station_spot(spot)?;
        let cost = self.station_cost(self.actor, self.world.new_station(serves, self.actor).build_cost);
        ensure!(cost <= self.players[self.actor].cash, "Not enough cash");
        let mut centre = self.net.pieces[spot.piece].curve.point_at(spot.arc);
        centre[2] = self.station_height(spot, matches!(serves, Serves::Industry(_)));
        let s = self.station_on(spot.piece, centre, serves, spot.flip)?;
        self.station_added(s);
        // (the end of the original; the first stations of a game get none)
        self.find_station_signals(&[s], usize::MAX);
        self.drop_station_signals();
        Ok(s)
    }

    /// A station for `serves` standing at `centre` of its platform.
    pub(crate) fn station_on(&mut self, platform: usize, centre: [f32; 3], serves: Serves, flip: bool) -> Result<usize> {
        let cost = self.station_cost(self.actor, self.world.new_station(serves, self.actor).build_cost);
        self.net.builder = self.actor;
        let s = self.net.add_station(&self.world, platform, serves, flip);
        self.net.stations[s].moved = Some(centre);
        self.net.settle(s);
        self.spend(format!("Station {}", self.net.stations[s].name), cost)?;
        self.raise(self.actor, paid(cost), self.station_xyz(s), false);
        // a rival's order names no track but the platform
        if !self.players[self.actor].ai {
            self.net.attach_new_station(s);
        }
        self.auto_signals();
        Ok(s)
    }

    pub fn quote(&self, from: NodeId, to: Target) -> Result<Quote> {
        self.with_price(self.net.quote(&self.world, from, to, self.calendar.year, self.actor))
    }

    /// Track from arc length `s` of piece `p`, which is cut only when it is built.
    pub fn quote_cut(&self, p: usize, s: f32, to: Target) -> Result<Quote> {
        ensure!(self.net.pieces.get(p).is_some_and(|q| q.owner == self.actor), "That is not your track");
        let mut net = self.net.clone();
        let (n, new) = net.split(&self.world, p, s, self.calendar.year)?;
        self.with_price(net.quote(&self.world, n, after_cut(to, p, s, new), self.calendar.year, self.actor))
    }

    /// The pieces of track that cannot be laid, with the bridges and tunnels it would have.
    pub fn refused_plan(&self, e: &anyhow::Error) -> Vec<(crate::network::Curve, Vec<crate::structures::Span>)> {
        let Some(r) = e.downcast_ref::<crate::network::Refused>() else { return Vec::new() };
        let s = &self.world.structures;
        r.plan
            .iter()
            .map(|(c, over)| {
                let samples = crate::structures::sample(&self.world, s, c);
                let beside = self.net.beside_tunnel(c, &samples, self.actor, None);
                (c.clone(), crate::structures::find(s, c, &samples, self.calendar.year, *over, None, &beside))
            })
            .collect()
    }

    /// Cut piece `p` at `s` and build from there, or neither.
    pub fn build_track_cut(&mut self, p: usize, s: f32, to: Target) -> Result<NodeId> {
        let q = self.quote_cut(p, s, to)?;
        ensure!(q.total <= self.players[self.actor].cash, "Not enough cash ({} needed)", money(q.total));
        let new = self.net.pieces.len();
        let n = self.split_track(p, s)?;
        let n = self.lay_quoted(n, after_cut(to, p, s, new), &q, None)?;
        self.drop_station_signals();
        Ok(n)
    }

    /// Lay track that was allowed and priced as `asked` before the track at its ends was cut. The cut
    /// changes the ground, but nothing is asked or priced anew.
    fn lay_quoted(&mut self, from: NodeId, to: Target, asked: &Quote, share: Option<(i64, i64)>) -> Result<NodeId> {
        let to = self.resolve_target(to)?;
        self.net.builder = self.actor;
        let q = allowed(self.quote(from, to))?;
        self.check_through(&q)?;
        let double = share.is_some();
        self.lay(from, to, q, share.unwrap_or_else(|| Quote::shares(std::slice::from_ref(asked), self.players[self.actor].ai)), double)
    }

    /// Pieces from `first` on were just built, each for a `share` (`Quote::shares`): the last is the player's
    /// most recent (refunded in full when deleted).
    fn built(&mut self, first: usize, (cost, value): (i64, i64)) {
        for p in first..self.net.pieces.len() {
            self.net.pieces[p].value = value;
            if cost > 0 {
                self.raise(self.actor, paid(cost), self.net.pieces[p].curve.point(1.0), false);
            }
        }
        if self.net.pieces.len() > first {
            self.players[self.actor].last_piece = Some(self.net.pieces.len() - 1);
        }
        // (with nobody looking they are not collected)
        if self.laid.len() > 100 {
            self.laid.clear();
        }
        self.laid.extend(self.net.pieces[first..].iter().map(|p| p.curve.clone()));
    }

    /// A split of piece `p` passes "most recently built" on to the new half `new`.
    fn moved_last(&mut self, p: usize, new: usize) {
        for pl in &mut self.players {
            if pl.last_piece == Some(p) {
                pl.last_piece = Some(new);
            }
        }
    }

    /// Where producer `p` is seen on the map: an industry where its building stands, on the lot its
    /// city's layout gave it or beside the track in its yard. `Producer::pos` is the middle of the yard.
    pub fn seen_at(&self, p: usize) -> [f32; 3] {
        let pr = &self.producers[p];
        let crate::producers::Owner::Industry(i) = pr.owner else { return pr.pos };
        let ind = &self.world.industries[i];
        let at = ind.stands().map(|s| s.0).or(ind.city.map(|c| self.world.cities[c].pos)).unwrap_or(ind.pos);
        [at[0], at[1], self.world.height_at(at)]
    }

    /// What deleting track piece `p` gives back: its value if it is your most recent piece,
    /// else half; and half of each station whose last track it is.
    pub fn track_refund(&self, p: usize) -> i64 {
        let v = self.net.pieces[p].value;
        let back = if self.players[self.actor].last_piece == Some(p) { v } else { v / 2 };
        back + self.only_on(p).iter().map(|&s| self.net.stations[s].value / 2).sum::<i64>()
    }

    /// Stations with no track but `p`.
    fn only_on(&self, p: usize) -> Vec<usize> {
        self.net.stations_on(p).into_iter().filter(|&s| self.net.stations[s].extra.is_empty()).collect()
    }

    /// DELETEOBJECT on track: own track
    /// only, not the last piece, not a middle platform, not under a train, and every train
    /// routed over it must find another way to the same platform. Refund: what it cost if it is the
    /// most recent piece, otherwise half. A station goes with its last track, for half its value.
    pub fn delete_track(&mut self, p: usize) -> Result<i64> {
        let piece = &self.net.pieces[p];
        ensure!(piece.owner == self.actor, "Not yours to delete!");
        let own = self.net.pieces.iter().filter(|q| q.owner == self.actor).count();
        ensure!(own > 1, "Can't delete this piece of track.");
        // since 1.1 a train's new way is looked for from the next piece on
        ensure!(!self.trains.iter().any(|t| t.next_piece(&self.net) == Some(p)), "Can't delete this piece of track.");
        for t in &self.trains {
            let under = t.pieces_between(t.dist - t.length(), t.dist).any(|x| x.0 == p) || t.hangs_over(&self.net, p);
            ensure!(!under, "A train is on this track");
            ensure!(!t.ends_loop_over(&self.net, p), "Can't delete this piece of track.");
        }
        // middle platform of a 3-track station cannot be deleted
        for s in 0..self.net.stations.len() {
            let tracks = self.net.station_tracks(s);
            ensure!(tracks.len() <= 2 || !tracks[1..tracks.len() - 1].contains(&p), "Can't delete this piece of track.");
        }
        let gone = self.only_on(p);
        if let Some(t) = self.trains.iter().find(|t| t.stops.iter().chain(t.ordered().0).any(|s| gone.contains(s))) {
            anyhow::bail!("A train to {} has no other way", self.station_label(t.stops[0]));
        }
        let mut net = self.net.clone();
        for s in self.net.stations_on(p) {
            // a station that loses its first track moves onto the next
            if net.stations[s].piece == p
                && let Some(&next) = net.stations[s].extra.first()
            {
                net.lead_with(s, next);
                let (at, c) = (net.station_centre(s), &net.pieces[next].curve);
                let to = c.point(crate::network::nearest_point(c, [at[0], at[1]]).0);
                net.stations[s].moved = Some([to[0], to[1], self.world.surface_at([to[0], to[1]]).0]);
            }
        }
        let moved = net.remove_piece(p);
        self.loops_survive(&net)?;
        let mut trains = self.trains.clone();
        // a train with no way on reverses along its route: that must still lead back
        let back = |t: &Train, net: &Network| {
            let tracks = net.station_tracks(t.stations[0]);
            t.route().iter().any(|r| tracks.contains(&r.0))
        };
        // who is where on the track as it will be
        let blocks = net.blocks();
        let mut lists = vec![Vec::new(); blocks.iter().max().map_or(0, |m| m + 1)];
        for i in 0..trains.len() {
            self.occupy(&mut lists, i, |q| blocks[Network::renumber(q, p, moved)]);
        }
        for (i, t) in trains.iter_mut().enumerate() {
            let free = |q: usize| lists[blocks[q]].first().is_none_or(|&f| f == i);
            let ran = t.loop_goes_on(&self.net);
            let could_return = back(t, &self.net);
            if !t.after_removal(&net, p, moved, free) || (ran && !t.loop_goes_on(&net)) || (!ran && could_return && !back(t, &net)) {
                anyhow::bail!("A train to {} has no other way", net.stations[t.stations[1]].name);
            }
        }
        self.track_gone(p);
        let v = self.net.pieces[p].value;
        let refund = if self.players[self.actor].last_piece == Some(p) { v } else { v / 2 };
        let stations: Vec<i64> = gone.iter().map(|&s| self.net.stations[s].value).collect();
        let halves: i64 = stations.iter().map(|v| v / 2).sum();
        for (&s, v) in gone.iter().zip(&stations) {
            self.raise(self.actor, money(v / 2), self.station_xyz(s), true);
        }
        if refund != 0 {
            self.raise(self.actor, money(refund), self.net.pieces[p].curve.point(1.0), true);
        }
        self.net = net;
        self.trains = trains;
        for &s in gone.iter().rev() {
            self.remove_station(s);
        }
        for pl in &mut self.players {
            pl.last_piece = match pl.last_piece {
                Some(q) if q == p => None,
                Some(q) => Some(Network::renumber(q, p, moved)),
                None => None,
            };
        }
        // straight into the cash: the books know nothing of it
        let pl = &mut self.players[self.actor];
        pl.cash += refund + halves;
        pl.capital -= (v + stations.iter().sum::<i64>()).min(pl.capital);
        self.blocks = self.net.blocks();
        self.auto_signals();
        Ok(refund + halves)
    }

    /// Every leg of every train's loop that had a way still has one on `net`, the network with a
    /// piece taken out (walks the whole loop of stops).
    fn loops_survive(&self, net: &Network) -> Result<()> {
        for stops in self.trains.iter().flat_map(|t| [Some(&t.stops), t.waiting.as_ref().map(|w| &w.0)]).flatten() {
            if self.net.whole_loop(stops).is_some() && net.whole_loop(stops).is_none() {
                anyhow::bail!("A train to {} has no other way", self.station_label(stops[0]));
            }
            for k in 0..stops.len() {
                let (a, b) = (stops[k], stops[(k + 1) % stops.len()]);
                if a != b && self.net.route(a, b).is_some() && net.route(a, b).is_none() {
                    anyhow::bail!("A train to {} has no other way", self.station_label(b));
                }
            }
        }
        Ok(())
    }

    /// Remove piece `p` with no checks or refund (liquidation): references renumbered.
    pub(crate) fn drop_piece(&mut self, p: usize) {
        self.track_gone(p);
        let moved = self.net.remove_piece(p);
        let net = &self.net;
        self.trains.retain_mut(|t| t.after_removal(net, p, moved, |_| true));
        for pl in &mut self.players {
            pl.last_piece = match pl.last_piece {
                Some(q) if q == p => None,
                Some(q) => Some(Network::renumber(q, p, moved)),
                None => None,
            };
        }
    }

    /// Take station `s`, where no train stops, off the map; its track is
    /// removed separately.
    pub fn remove_station(&mut self, s: usize) {
        let moved = self.net.remove_station(s);
        let renum = |x: usize| if x == moved { s } else { x };
        for t in &mut self.trains {
            for c in &mut t.cars {
                c.source = c.source.filter(|&x| x != s).map(renum);
            }
            if t.stations[0] == s {
                t.stations[0] = t.stations[1];
            }
            let waiting = t.waiting.iter_mut().flat_map(|w| &mut w.0);
            for x in t.stops.iter_mut().chain(t.stations.iter_mut()).chain(waiting) {
                *x = renum(*x);
            }
        }
        let runs = std::mem::take(&mut self.apart).into_iter().filter(|((a, b), _)| *a != s && *b != s);
        self.apart = runs.map(|((a, b), d)| ((renum(a), renum(b)), d)).collect();
        self.players.iter_mut().for_each(|p| p.ai_state.station_gone(s, moved));
    }

    /// Train `i` on the new stops without a transfer: with the same stops, or
    /// more of them after the old ones, it goes on (`Train::go_on`). Before its loop has set out it stands at
    /// once at the new first stop and goes on loading (since 1.1). Else the whole new loop must join up
    /// platform by platform, and it goes on to the stop it is heading for when that is on the new
    /// route, or leaves at once for the nearest new stop (the first stop is never picked, as in
    /// the original). `None` when no track leads there.
    pub(crate) fn rerouted(&self, i: usize, stops: &[usize]) -> Option<Train> {
        let old = &self.trains[i];
        let mut t = old.clone();
        t.waiting = None;
        if stops == old.stops {
            return Some(t);
        }
        if old.at_first_stop() {
            return Train::new(&self.net, old.engine.clone(), stops, &[], &self.taken_track(Some(i)))
                .map(|new| old.starts_over(&self.net, new));
        }
        t.stops = stops.to_vec();
        let taken = self.taken_track(Some(i));
        if stops.starts_with(&old.stops) {
            // (on its way back to the first stop only the next loop takes them up)
            if old.leg == 0 && t.reaches(&self.net, old.stops.len()) {
                (t.stops, t.waiting) = (old.stops.clone(), Some((stops.to_vec(), Vec::new())));
                return Some(t);
            }
            if old.leg != 0 && t.go_on(&self.net, |p| !taken.contains(&p)) {
                t.ran.clear();
                return Some(t);
            }
        }
        t.ran.clear();
        // (as a new train's: past the platforms others stand at when there is such a loop)
        let legs = self.net.whole_loop_past(stops, &taken).or_else(|| self.net.whole_loop(stops))?;
        (t.strict, t.diverted) = (self.routing != 0, true);
        let platform = |k: usize| legs[k - 1].last().map(|r| r.0);
        let sent = |t: &Train, k: usize| t.headed_for(&self.net, k, platform(k)?, |p| !taken.contains(&p));
        let same = (1..stops.len()).filter(|&k| stops[k] == old.stations[1]).find_map(|k| sent(&t, k));
        same.or_else(|| (1..stops.len()).filter_map(|k| sent(&t, k)).min_by(|a, b| a.1.total_cmp(&b.1))).map(|x| x.0)
    }

    /// What moving train `i` onto the route `stops` costs:
    /// nothing when it can get there by track, else "Would you like to pay @DOLLAR to transfer
    /// this train to that new route?" at half its price (`train_value` / 2).
    pub fn transfer_cost(&self, i: usize, stops: &[usize]) -> i64 {
        if self.rerouted(i, stops).is_some() { 0 } else { self.train_value(&self.trains[i]) / 2 }
    }

    /// Goods the last stop's list has that nobody on the route pays for ("The following goods
    /// are being picked up on your route but are not being delivered", of 1.1):
    /// going on from the first stop there is no station that takes them while they are aboard,
    /// nor, going back from the last one, both a station that makes and one that takes them.
    pub fn undelivered(&self, stops: &[usize], plan: &[StopPlan]) -> Vec<usize> {
        let mut goods = plan.last().map(|p| p.cars.clone()).unwrap_or_default();
        goods.sort_unstable();
        goods.dedup();
        goods.retain(|&g| {
            let aboard = |k: usize| plan.get(k).is_some_and(|p| p.cars.contains(&g));
            let of = |f: &dyn Fn(&Producer) -> bool| -> Vec<bool> {
                stops.iter().map(|&s| self.station_producers(s).iter().any(|&p| f(&self.producers[p]))).collect()
            };
            let (takes, makes) = (of(&|p| p.accepts(g)), of(&|p| p.makes(g)));
            let only = |v: &[bool]| (v.iter().filter(|&&x| x).count() == 1).then(|| v.iter().position(|&x| x)).flatten();
            if !takes.contains(&true) || only(&takes).is_some_and(|k| only(&makes) == Some(k)) {
                return true;
            }
            let kept = (0..stops.len()).take_while(|&k| aboard(k)).count();
            if takes.iter().position(|&x| x).is_some_and(|k| k <= kept) {
                return false;
            }
            let (mut taken, mut made) = (false, false);
            for k in (0..stops.len()).rev().take_while(|&k| aboard(k)) {
                if !taken && takes[k] {
                    taken = true;
                } else {
                    made |= makes[k];
                }
            }
            !(taken && made)
        });
        goods
    }

    /// "Route" on the train panel ("Modify this train's route or cargo consist."): new stops
    /// and consists for train `i`, by track if it can (`rerouted`). Otherwise it is transferred,
    /// cars and all, to the first stop for `transfer_cost`. Returns what was paid.
    pub fn set_route(&mut self, i: usize, stops: &[usize], plan: &[StopPlan]) -> Result<i64> {
        self.set_route_for(i, stops, plan, None)
    }

    /// The same after a question that named the transfer's price: `asked` is paid, whatever the
    /// train is worth with another engine by now (the way and the price are kept,
    /// sent).
    pub fn set_route_for(&mut self, i: usize, stops: &[usize], plan: &[StopPlan], asked: Option<i64>) -> Result<i64> {
        ensure!(i < self.trains.len(), "No such train");
        ensure!(self.trains[i].owner == self.actor, "Not yours to change!");
        ensure!((2..=crate::train::MAX_STOPS).contains(&stops.len()), "A route needs 2 to 10 stops");
        ensure!(plan.len() == stops.len(), "One consist per stop");
        ensure!(plan.iter().all(|p| p.cars.len() <= 8), "At most 8 cars");
        ensure!(stops.iter().all(|&s| self.net.stations[s].owner == self.actor), "Trains can only stop at your stations");
        if let Some(mut t) = self.rerouted(i, stops).filter(|_| asked.unwrap_or(0) == 0) {
            *t.waiting.as_mut().map_or(&mut t.plan, |w| &mut w.1) = plan.to_vec();
            (t.unlisted, t.chooses) = (false, false);
            self.trains[i] = t;
            self.list_anew(self.actor);
            // where it halts at the stop ahead goes by its cars there and the track of the leg after;
            // a head already past that point stays where it is
            if !self.trains[i].turned && self.trains[i].serving.is_none() {
                let lead = self.lead(i);
                let t = &mut self.trains[i];
                t.set_lead(&self.net, lead);
                t.limit = t.limit.max(t.dist);
            }
            return Ok(0);
        }
        let cost = asked.unwrap_or_else(|| self.transfer_cost(i, stops));
        let engine = &self.trains[i].engine;
        let cars = plan[0].cars.iter().map(|&g| self.new_car(engine, g)).collect();
        let mut t = Train::with_cars(&self.net, engine.clone(), stops, cars, &self.taken_track(Some(i)))
            .ok_or_else(|| anyhow::anyhow!("The stops are not connected"))?;
        self.spend("Transfer Train".to_string(), cost)?;
        t.plan = plan.to_vec();
        let strict = self.routing != 0;
        let old = &mut self.trains[i];
        t.moved_from(&self.net, old);
        (t.id, t.slot) = (old.id, old.slot);
        (t.owner, t.counter, t.priority, t.earned, t.maintenance_in) =
            (old.owner, old.counter, old.priority, old.earned, old.maintenance_in);
        (t.look, t.reviewed, t.best, t.review, t.full) = (old.look, old.reviewed, old.best, old.review, old.full);
        t.title = old.title.take();
        t.strict = strict;
        t.stats = std::mem::take(&mut old.stats);
        *old = t;
        self.list_anew(self.actor);
        self.update_load(i);
        Ok(cost)
    }

    /// "Upgrade" ("Replace this train's engine with a different engine."): engine `e` for
    /// train `i` (CHANGETRAIN): pays the price of the new one (1.0 counted the
    /// difficulty's factor twice) less `trade_in` for the old (spend category 1, may be negative),
    /// and the train's age restarts.
    pub fn upgrade_train(&mut self, i: usize, e: usize) -> Result<i64> {
        ensure!(i < self.trains.len(), "No such train");
        ensure!(self.trains[i].owner == self.actor, "Not yours to change!");
        let engine = self.world.engines.get(e).cloned().ok_or_else(|| anyhow::anyhow!("No such engine"))?;
        self.check_engine(self.actor, e)?;
        let cost = self.train_price(&engine) - self.trade_in(&self.trains[i]);
        if cost > 0 {
            self.spend(format!("Train {}", engine.name), cost)?;
        } else {
            self.players[self.actor].cash -= cost;
            self.players[self.actor].outlay += cost;
            self.players[self.actor].book(self.calendar.year, "Trains", -cost);
            if cost != 0 {
                self.waiting = false;
            }
        }
        for k in 0..self.trains[i].cars.len() {
            let good = self.trains[i].cars[k].good;
            if matches!(self.world.goods[good].name.as_str(), "Passengers" | "Mail") {
                self.trains[i].cars[k].body = self.new_car(&engine, good).body;
            }
        }
        let t = &mut self.trains[i];
        // the model colour survives the swap (keeps)
        t.look = Some(t.look());
        t.set_engine(engine);
        t.counter = 0;
        t.maintenance_in = 40;
        t.measure(&self.net);
        t.come_in_anew(&self.net);
        t.find_place_anew(&self.net);
        self.update_load(i);
        Ok(cost)
    }

    /// Sell train `i` (1.1): half the trade-in value,
    /// trunc(trunc(value·25 / (age in months + 25)) / 2), which the books don't show; its cargo is lost.
    pub fn sell_train(&mut self, i: usize) -> Result<i64> {
        ensure!(i < self.trains.len(), "No such train");
        ensure!(self.trains[i].owner == self.actor, "Not yours to delete!");
        let t = self.trains.remove(i);
        self.list_anew(self.actor);
        self.tend_column();
        let (value, paid) = (self.train_value(&t), self.trade_in(&t) / 2);
        let pl = &mut self.players[self.actor];
        pl.cash += paid;
        pl.capital -= value.min(pl.capital);
        if paid > 0 && !self.level().train_table {
            let (at, _) = t.pose(&self.net, t.dist);
            self.raise(self.actor, format!("+{}", money(paid)), [at[0], at[1], at[2] + 150.0], true);
        }
        Ok(paid)
    }

    /// Split a track piece at arc length `s` for a junction (free); trains on it keep going.
    pub fn split_track(&mut self, piece: usize, s: f32) -> Result<NodeId> {
        ensure!(self.net.pieces[piece].owner == self.actor, "That is not your track");
        let (node, _) = self.cut_piece(piece, s)?;
        self.auto_signals();
        Ok(node)
    }

    /// Split piece `p` at arc length `s`, with the ground under both halves and the trains on it. The
    /// ground changes as far as the rails reach, made before the bridges are found anew: the first
    /// half has those of the whole piece then, the second none.
    fn cut_piece(&mut self, p: usize, s: f32) -> Result<(NodeId, usize)> {
        let k = &self.net.pieces[p];
        let bridges = self.world.structures.bridged(&k.spans, k.curve.length);
        let (node, new) = self.net.split(&self.world, p, s, self.calendar.year)?;
        for (q, bridges) in [(p, &bridges[..]), (new, &[])] {
            let curve = &self.net.pieces[q].curve;
            let samples = crate::structures::sample(&self.world, &self.world.structures, curve);
            let r = crate::earthworks::conform(&mut self.world, curve, bridges, &samples, crate::earthworks::Mode::Split);
            self.terrain_dirty = crate::earthworks::union(self.terrain_dirty, r);
        }
        for t in &mut self.trains {
            t.on_split(&self.net, p, s, new);
        }
        self.moved_last(p, new);
        Ok((node, new))
    }

    /// Anybody may lay track through a building, as in the original; with F10 rivals go
    /// around them.
    fn check_through(&self, q: &Quote) -> Result<()> {
        ensure!(!self.players[self.actor].ai || !crate::network::shaping() || q.through.is_none(), "{}", q.through.unwrap_or_default());
        Ok(())
    }

    pub fn build_track(&mut self, from: NodeId, to: Target) -> Result<NodeId> {
        let n = self.lay_track(from, to, None)?;
        self.drop_station_signals();
        Ok(n)
    }

    /// The same as part of a longer plan (double track), whose every piece costs one `share`, joins
    /// the stations it passes, and after which the signals of stations are still to come.
    pub(crate) fn lay_track(&mut self, from: NodeId, to: Target, share: Option<(i64, i64)>) -> Result<NodeId> {
        self.check_node_owner(from)?;
        if let Target::Piece(..) = to {
            // validate before splitting the piece
            let q = self.quote(from, to)?;
            ensure!(q.total <= self.players[self.actor].cash, "Not enough cash ({} needed)", money(q.total));
            return self.lay_quoted(from, to, &q, share);
        }
        let to = self.resolve_target(to)?;
        self.net.builder = self.actor;
        let q = self.quote(from, to)?;
        self.check_through(&q)?;
        let (double, share) =
            (share.is_some(), share.unwrap_or_else(|| Quote::shares(std::slice::from_ref(&q), self.players[self.actor].ai)));
        self.lay(from, to, q, share, double)
    }

    /// A rival's joint between a platform and the line beside it ([`crate::network::Network::quote_joint`]).
    pub(crate) fn lay_joint(&mut self, from: NodeId, to: Target) -> Result<NodeId> {
        let to = self.resolve_target(to)?;
        let Target::Node(n) = to else { bail!("a joint ends on track") };
        self.net.builder = self.actor;
        let q = self.with_price(self.net.quote_joint(&self.world, from, n, self.calendar.year, self.actor))?;
        let share = Quote::shares(std::slice::from_ref(&q), self.players[self.actor].ai);
        self.lay(from, to, q, share, false)?;
        self.drop_station_signals();
        Ok(n)
    }

    /// A rival's line between two ends of track. One that costs more than its `cash` is laid whether it
    /// may be or not: with its debt it builds it like that, else it only
    /// saves up for it, and asks again once it has the money.
    pub(crate) fn lay_line(&mut self, from: NodeId, to: NodeId, cash: i64) -> Result<NodeId> {
        self.build_track(from, Target::Node(to)).or_else(|e| match e.downcast::<crate::network::Refused>()? {
            mut r if r.price.len() == 1 && r.price[0].total > cash => {
                let q = r.price.remove(0);
                let share = Quote::shares(std::slice::from_ref(&q), self.players[self.actor].ai);
                let n = self.lay(from, Target::Node(to), q, share, false)?;
                self.drop_station_signals();
                Ok(n)
            }
            r => Err(r.into()),
        })
    }

    /// The node at `to`, where track of ours is cut for it.
    pub(crate) fn join(&mut self, to: Target) -> Result<NodeId> {
        match self.resolve_target(to)? {
            Target::Node(n) => Ok(n),
            _ => bail!("no track there"),
        }
    }

    /// A piece of double track from a node or a place of its own, allowed and priced before.
    pub(crate) fn lay_beside(&mut self, from: Result<NodeId, crate::parallel::Joint>, to: Target, share: (i64, i64)) -> Result<NodeId> {
        self.net.builder = self.actor;
        match from {
            Ok(n) => {
                let q = allowed(self.quote(n, to))?;
                self.check_through(&q)?;
                self.lay(n, to, q, share, true)
            }
            Err(j) => {
                let q = allowed(self.quote_headed(j.p, j.h, to))?;
                self.check_through(&q)?;
                self.lay_free(to, q, Some(share), true)
            }
        }
    }

    /// Pay a `share` for each piece of the track quoted and lay it.
    fn lay(&mut self, from: NodeId, to: Target, q: Quote, share: (i64, i64), double: bool) -> Result<NodeId> {
        self.spend("Track".into(), share.0 * q.plan.len() as i64)?;
        let first = self.net.pieces.len();
        let n = self.net.build(from, to, q);
        self.built(first, share);
        self.signals_after_building(first, double);
        Ok(n)
    }

    /// Track from a free point not attached to any track (start segment −1).
    /// Returns the far node.
    pub fn build_track_free(&mut self, start: [f32; 2], to: Target) -> Result<NodeId> {
        let n = self.build_free(to, None, false, |g, to| g.quote_free(start, to))?;
        self.drop_station_signals();
        Ok(n)
    }

    /// The same at a given height and in a given direction, for double track (at a `share` as in
    /// `lay_track`) or a rival's platform: it joins the stations it passes.
    pub(crate) fn lay_track_headed(&mut self, start: [f32; 3], h0: f32, to: Target, share: Option<(i64, i64)>) -> Result<NodeId> {
        self.build_free(to, share, true, |g, to| g.quote_headed(start, h0, to))
    }

    fn build_free(
        &mut self,
        to: Target,
        share: Option<(i64, i64)>,
        joins: bool,
        quote: impl Fn(&Game, Target) -> Result<Quote>,
    ) -> Result<NodeId> {
        if let Target::Piece(p, _) = to {
            ensure!(self.net.pieces[p].owner == self.actor, "That track belongs to another railroad");
        }
        let q = quote(self, to)?;
        ensure!(q.total <= self.players[self.actor].cash, "Not enough cash ({} needed)", money(q.total));
        let to = self.resolve_target(to)?;
        self.net.builder = self.actor;
        let q = quote(self, to)?;
        self.check_through(&q)?;
        self.lay_free(to, q, share, joins)
    }

    /// A rival's platform between two free ends: nothing is asked of it.
    pub(crate) fn lay_platform(&mut self, start: [f32; 3], h0: f32, to: Target) -> Result<NodeId> {
        self.net.builder = self.actor;
        let q = self.with_price(self.net.quote_plain(&self.world, start, h0, to, self.calendar.year, self.actor))?;
        self.lay_free(to, q, None, true)
    }

    /// Pay for the track quoted from a free point and lay it.
    fn lay_free(&mut self, to: Target, q: Quote, share: Option<(i64, i64)>, joins: bool) -> Result<NodeId> {
        let share = share.unwrap_or_else(|| Quote::shares(std::slice::from_ref(&q), self.players[self.actor].ai));
        self.spend("Track".into(), share.0 * q.plan.len() as i64)?;
        let first = self.net.pieces.len();
        let from = self.net.add_free_start(&q);
        let n = self.net.build(from, to, q);
        self.built(first, share);
        self.signals_after_building(first, joins);
        Ok(n)
    }

    /// A start and direction with `len` of dry, gentle ground ahead and beside it (tests, demos).
    pub fn dry_line(&self, len: f32) -> Option<([f32; 2], [f32; 2])> {
        for c in &self.world.cities {
            for ring in 2..14 {
                for a in 0..24 {
                    let (s, co) = (a as f32 * 15f32.to_radians()).sin_cos();
                    let from = [c.pos[0] + co * 500.0 * ring as f32, c.pos[1] + s * 500.0 * ring as f32];
                    for d in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
                        let h: Vec<_> = (0..=(len / 50.0) as i32)
                            .map(|k| {
                                crate::structures::surface(
                                    &self.world,
                                    [from[0] + d[0] * 50.0 * k as f32, from[1] + d[1] * 50.0 * k as f32],
                                )
                            })
                            .collect();
                        let (lo, hi) = h.iter().fold((f32::MAX, f32::MIN), |m, x| (m.0.min(x.0), m.1.max(x.0)));
                        let limit = self.world.map_half();
                        let inside = [0, 1].iter().all(|&i| from[i].abs() < limit && (from[i] + d[i] * len).abs() < limit);
                        if inside && h.iter().all(|x| !x.1) && hi - lo < 250.0 && lo > 900.0 {
                            return Some((from, d));
                        }
                    }
                }
            }
        }
        None
    }

    /// Quote for a free start point.
    pub fn quote_free(&self, start: [f32; 2], to: Target) -> Result<Quote> {
        self.with_price(self.net.quote_free(&self.world, start, to, self.calendar.year, self.actor))
    }

    /// The same, not crossing the track `past`.
    pub(crate) fn quote_past(&self, start: [f32; 3], h0: f32, to: Target, past: &[crate::network::Attached]) -> Result<Quote> {
        self.with_price(self.net.quote_from(&self.world, start, h0, to, self.calendar.year, past, self.actor))
    }

    /// Quote for a free start point at a given height and in a given direction.
    pub fn quote_headed(&self, start: [f32; 3], h0: f32, to: Target) -> Result<Quote> {
        self.with_price(self.net.quote_headed(&self.world, start, h0, to, self.calendar.year, self.actor))
    }

    /// Owner check of a target; a point along a piece splits it into a junction node.
    fn resolve_target(&mut self, to: Target) -> Result<Target> {
        match to {
            Target::Node(n) => {
                self.check_node_owner(n)?;
                Ok(to)
            }
            Target::Point(_) | Target::At(..) | Target::Turned(..) => Ok(to),
            Target::Piece(p, s) => Ok(Target::Node(self.split_track(p, s)?)),
        }
    }

    /// Our default consist (the original has none, the player picks cars): one car per
    /// good made at one end and accepted at the other, at most 8.
    pub fn default_consist(&self, a: usize, b: usize) -> Vec<usize> {
        let (pa, pb) = (self.station_producers(a), self.station_producers(b));
        let flows = |from: &[usize], to: &[usize], g: usize| {
            from.iter().any(|&p| self.producers[p].makes(g)) && to.iter().any(|&p| self.producers[p].accepts(g))
        };
        (0..self.world.goods.len()).filter(|&g| flows(&pa, &pb, g) || flows(&pb, &pa, g)).take(8).collect()
    }

    /// An AI train's cars at stop `at` for a
    /// route with `others`, and whether more whole loads wait than it can have cars. Demand per
    /// good = what the station's producers have waiting and what is `aboard`, each amount over
    /// 0.25, when another stop accepts it; goods by price, highest first; up to ceil(demand) cars
    /// each within min(8, 2 + ⌊Power/2⌋) cars, skipping a good once one more car would drop the
    /// top speed, at its age, below (3.4 + 2.1·min(1, (Power−2)·0.2))·MaxSpeed.
    fn auto_consist(&self, leg: usize, stops: &[usize], engine: &Engine, age: u32, aboard: &[crate::economy::Car]) -> (Vec<usize>, bool) {
        let at = stops[leg];
        let here = self.station_producers(at);
        // (stops are told apart by their place on the route, not by the station; ours by the station)
        let other = |k: &usize| if self.ours_for(self.net.stations[at].owner) { stops[*k] != at } else { *k != leg };
        let there: Vec<usize> = (0..stops.len()).filter(other).flat_map(|k| self.station_producers(stops[k])).collect();
        let mut demand: Vec<(usize, f32, i32)> = Vec::new();
        let mut whole = 0;
        for g in 0..self.world.goods.len() {
            if engine.passengers_and_mail_only && self.world.goods[g].class >= 2 {
                continue;
            }
            if !there.iter().any(|&p| self.producers[p].accepts(g)) {
                continue;
            }
            let waiting = here.iter().flat_map(|&p| self.producers[p].recipes.iter()).filter(|r| r.output == Some(g)).map(|r| r.stock_out);
            let carried = aboard.iter().filter(|c| c.good == g).map(|c| c.amount);
            let loads = waiting.chain(carried).filter(|&n| n > 0.25);
            let (d, n) = loads.fold((0.0f32, 0), |(d, n), x| (d + x, n + x as usize));
            whole += n;
            if d > 0.0 {
                demand.push((g, d, self.car_price(g)));
            }
        }
        demand.sort_by(|a, b| b.2.cmp(&a.2));
        let max = (2 + (engine.power / 2.0) as usize).min(8);
        let floor = (3.4 + 2.1 * ((engine.power - 2.0) * 0.2).min(1.0)) * engine.max_speed;
        let power = self.patent_mod(self.actor, crate::events::LOCO_POWER);
        let (mut cars, mut load) = (Vec::new(), 0.0f32);
        'goods: for (g, d, _) in demand {
            let w = CAR_LOAD[self.world.goods[g].class.min(4) as usize];
            for _ in 0..d.ceil() as usize {
                if cars.len() >= max {
                    break 'goods;
                }
                if crate::train::engine_speed_with(engine, age, load + w, 0.0, power) < floor {
                    continue 'goods;
                }
                cars.push(g);
                load += w;
            }
        }
        (cars, whole > max)
    }

    /// New Year: an alert for each locomotive first sold this year, which opens its screen; none with the Train Table, which has had them all along. Of
    /// those the map has from elsewhere one does: mods bring up to a dozen a year.
    fn new_engines(&mut self) {
        if self.level().train_table || self.rules.any_year {
            return;
        }
        let year = self.calendar.year as i32;
        let new: Vec<usize> = (0..self.world.engines.len())
            .filter(|&k| self.world.engines[k].year == year && !self.rules.off[0].contains(&self.world.engines[k].name))
            .collect();
        let own = new.iter().filter(|&&k| k < self.world.own_engines).count();
        for k in new.into_iter().take(own + 1) {
            let e = self.world.engines[k].clone();
            let maker = if e.manufacturer.is_empty() { e.name.clone() } else { e.manufacturer.clone() };
            self.links.push((self.news.len(), crate::events::Link::Engine(e.name.clone())));
            self.news.push(format!("{} ANNOUNCES NEW ENGINE!\nThe {}: New king of the rails?", maker.to_uppercase(), e.model_name()));
        }
    }

    /// The engines the railroad that acts can buy this year ([`Game::engines_for`]).
    pub fn engines_for_sale(&self) -> Vec<usize> {
        self.engines_for(self.actor)
    }

    /// The engine the route screen opens with: the newest of the map's own, or of all while the
    /// map has none yet.
    pub fn usual_engine(&self) -> Option<usize> {
        self.newest_engine(false).or_else(|| self.engines_for_sale().pop())
    }

    /// Newest engine on sale of the map's own list by `Year`, which a rival takes
    /// (tie -> later in XML).
    pub fn newest_engine(&self, freight_ok: bool) -> Option<usize> {
        let sale = self.engines_for_sale();
        let newest = |own: bool| {
            sale.iter()
                .copied()
                .filter(|&e| (!own || e < self.world.own_engines) && (!freight_ok || !self.world.engines[e].passengers_and_mail_only))
                .max_by(|&a, &b| self.world.engines[a].year.cmp(&self.world.engines[b].year).then(a.cmp(&b)))
        };
        // (of the others when the map's own have been taken off the list)
        newest(true).or_else(|| newest(false).filter(|_| !self.rules.off[self.side(self.actor)].is_empty()))
    }

    /// Buy the newest engine on sale with `cars` (goods) and run it between two stations.
    pub fn buy_train(&mut self, from: usize, to: usize, cars: &[usize]) -> Result<usize> {
        let e = self.usual_engine().ok_or_else(|| anyhow::anyhow!("No engines on sale"))?;
        self.buy_train_with(e, from, to, cars)
    }

    /// Buy engine `e` (index into `world.engines`) with `cars` between two stations.
    pub fn buy_train_with(&mut self, e: usize, from: usize, to: usize, cars: &[usize]) -> Result<usize> {
        self.buy_train_route(e, &[from, to], cars)
    }

    /// Buy engine `e` with `cars` for a route through `stops` (2..=10, looped).
    pub fn buy_train_route(&mut self, e: usize, stops: &[usize], cars: &[usize]) -> Result<usize> {
        let plan: Vec<StopPlan> = stops.iter().map(|_| StopPlan { cars: cars.to_vec(), wait_full: false }).collect();
        self.buy_train_plan(e, stops, &plan)
    }

    /// Buy engine `e` for `stops` with a consist and "wait for full load" per stop
    /// (CREATETRAIN); its cars are added at the first stop.
    pub fn buy_train_plan(&mut self, e: usize, stops: &[usize], plan: &[StopPlan]) -> Result<usize> {
        ensure!((2..=crate::train::MAX_STOPS).contains(&stops.len()), "A route needs 2 to 10 stops");
        ensure!(plan.len() == stops.len(), "One consist per stop");
        ensure!(plan.iter().all(|p| p.cars.len() <= 8), "At most 8 cars");
        let engine = self.world.engines.get(e).cloned().ok_or_else(|| anyhow::anyhow!("No such engine"))?;
        self.check_engine(self.actor, e)?;
        ensure!(stops.iter().all(|&s| self.net.stations[s].owner == self.actor), "Trains can only stop at your stations");
        let cars = plan[0].cars.iter().map(|&g| self.new_car(&engine, g)).collect();
        let mut train = Train::with_cars(&self.net, engine, stops, cars, &self.taken_track(None))
            .ok_or_else(|| anyhow::anyhow!("The stops are not connected"))?;
        train.owner = self.actor;
        train.slot = self.free_slot(self.actor);
        train.strict = self.routing != 0;
        train.plan = plan.to_vec();
        let price = self.train_price(&train.engine);
        self.spend(format!("Train {}", train.engine.name), price)?;
        let paint = self.players[self.actor].paint;
        if paint != (None, None) {
            let look = train.look();
            train.look = Some(Look { color: paint.0.unwrap_or(look.color), logo: paint.1.unwrap_or(look.logo), ..look });
        }
        train.set_at_first_stop(&self.net);
        train.unlisted = true;
        self.trains.push(train);
        Ok(self.trains.len() - 1)
    }

    /// The trains as the original keeps them: railroad by railroad, each by its place on
    /// its railroad's list, where a new one takes the first that is free.
    pub fn trains_in_order(&self) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.trains.len()).collect();
        all.sort_by_key(|&i| (self.trains[i].owner, self.trains[i].slot));
        all
    }

    /// The first free place in the list of trains of player `p`.
    pub(crate) fn free_slot(&self, p: usize) -> usize {
        let taken: Vec<usize> = self.trains.iter().filter(|t| t.owner == p).map(|t| t.slot).collect();
        (0..).find(|n| !taken.contains(n)).unwrap_or(0)
    }

    /// Apply of the painting screen: train `i` gets `look`, all the others of its
    /// railroad its logo or colour when `all` says so; then the new ones get them too (version 1.1).
    pub fn paint_train(&mut self, i: usize, look: Look, all: [bool; 2]) {
        let owner = self.trains[i].owner;
        self.trains[i].look = Some(look);
        let paint = (all[1].then_some(look.color), all[0].then_some(look.logo));
        if paint == (None, None) {
            return;
        }
        for t in self.trains.iter_mut().filter(|t| t.owner == owner) {
            let old = t.look();
            t.look = Some(Look { color: paint.0.unwrap_or(old.color), logo: paint.1.unwrap_or(old.logo), ..old });
        }
        self.players[owner].paint = paint;
    }

    /// Maintenance due every 40 world ticks for train `i`:
    /// round(round((MaintenanceCost + 500·trunc(age/1000)) · difficulty) · patent modifier).
    pub fn train_upkeep(&self, i: usize) -> i64 {
        let t = &self.trains[i];
        upkeep_of(t, self.level_of(t.owner).train_maint as f64, self.patent_mod(t.owner, crate::events::MAINTENANCE) as f64)
    }

    /// How much a slope counts for the trains of player `p`.
    pub(crate) fn uphill(&self, p: usize) -> f32 {
        self.patent_mod(p, crate::events::SPEED_UP_HILL) * self.rules.hills
    }

    /// Load resistance of train `i`: Σ trunc(amount · weight).
    fn update_load(&mut self, i: usize) {
        let goods = &self.world.goods;
        self.trains[i].load = self.trains[i].cars.iter().map(|c| (c.amount * CAR_LOAD[goods[c.good].class.min(4) as usize]).trunc()).sum();
    }

    /// Advance the simulation by one SIM step (then).
    pub fn step(&mut self) {
        crate::ways::by_original(self.rules.old_ways == 1);
        self.part_draws();
        // the companies' worth and the producers' multiplier are counted before the date moves
        let much = crate::economy::production_multiplier(self.calendar.year.saturating_sub(self.world.first_year)) * self.rules.production;
        if self.calendar.due() {
            for p in 0..self.players.len() {
                self.players[p].worth = self.net_worth(p);
            }
        }
        #[cfg(feature = "multiplayer")]
        let before = (self.calendar.year, self.calendar.month);
        if self.calendar.step(self.waiting) {
            #[cfg(feature = "multiplayer")]
            if self.scenario_rules.is_some() && before != (self.calendar.year, self.calendar.month) {
                self.scenario_events
                    .push(crate::session::scenario::Event::CalendarChanged { year: self.calendar.year, month: self.calendar.month });
            }
            if self.level().train_table || self.unlimited {
                self.players[0].cash = TABLE_CASH;
            }
            self.ticks += 1;
            self.stock_tick();
            self.auction_tick();
            let quiet = self.level().train_table || self.world.name == "Tutorial";
            if !quiet && !self.waiting {
                self.drawing(Draws::Mayors, Self::mayor_tick);
            }
            self.patents_tick();
            self.new_month();
            let turned = self.calendar.year != self.year_seen;
            if turned {
                self.year_seen = self.calendar.year;
                self.new_year_end_check();
                self.record_prices();
                self.new_engines();
            }
            if !self.waiting {
                crate::tally::timed(|| self.ai_tick());
            }
            // world tick: producers (production & decay), trains, stations, market
            for p in 0..self.producers.len() {
                let pr = &mut self.producers[p];
                pr.tick_by(much, &mut self.markets);
                if turned {
                    pr.share[1] = std::mem::take(&mut pr.share[0]);
                }
                let x = pr.decay();
                self.ai_check_card(p);
                if x != 0.0 {
                    self.grow(p, x);
                }
            }
            // train age & maintenance every 40 world ticks
            let maint: Vec<(f64, f64)> = (0..self.players.len())
                .map(|p| (self.level_of(p).train_maint as f64, self.patent_mod(p, crate::events::MAINTENANCE) as f64))
                .collect();
            let slot = self.calendar.slot();
            let clear_stats = self.calendar.subtick == 0 && !self.waiting;
            for t in &mut self.trains {
                if clear_stats {
                    t.stats.clear(slot);
                }
                if !t.age_tick() {
                    continue;
                }
                t.maintenance_in -= 1;
                if t.maintenance_in != 0 {
                    continue;
                }
                t.maintenance_in = 40;
                t.review |= self.players[t.owner].ai && t.review_due(self.calendar.turns);
                let upkeep = upkeep_of(t, maint[t.owner].0, maint[t.owner].1);
                let p = &mut self.players[t.owner];
                p.cash -= upkeep;
                p.book(self.calendar.year, "Train Maintenance", -upkeep);
                p.month[1] += upkeep;
                p.outlay += upkeep;
                t.stats.upkeep(slot, upkeep);
                if upkeep > 0 {
                    let (at, _) = t.pose(&self.net, t.dist);
                    raise(&mut self.raised, Raised { owner: t.owner, text: paid(upkeep), at: [at[0], at[1], at[2] + 150.0], gain: false });
                }
                match p.ledger.last_mut() {
                    Some((w, a)) if w == "Maintenance" => *a -= upkeep,
                    _ => p.ledger.push(("Maintenance".into(), -upkeep)),
                }
            }
            self.stuck_tick();
            self.loading_tick();
            for m in &mut self.markets {
                m.tick(self.rules.demand);
            }
            if !quiet && !self.waiting {
                self.events_tick();
            }
            if !self.unlimited && !self.level().train_table {
                self.goals_tick();
            }
            self.tend_column();
        }
        for i in 0..self.trains.len() {
            let o = self.trains[i].owner;
            self.trains[i].mods = [
                self.patent_mod(o, crate::events::SPEED_IN_TURNS) * self.rules.curves,
                self.uphill(o),
                self.patent_mod(o, crate::events::LOCO_POWER),
            ];
        }
        // each train in turn works at its stop, looks at the blocks and moves
        if self.blocks.len() != self.net.pieces.len() {
            self.blocks = self.net.blocks();
        }
        let mut lists = self.block_lists();
        let planned = self.plans_traffic();
        if planned {
            self.dispatch();
        }
        for i in self.trains_in_order() {
            if std::mem::take(&mut self.trains[i].leaves) {
                self.let_go(i);
            }
            let lead = self.lead(i);
            if self.trains[i].check_arrival(&self.net, lead) {
                self.speed_check(i);
            }
            self.serve_stop(i);
            let lead = self.lead(i);
            self.trains[i].ask_place(&self.net, lead);
            let t = &self.trains[i];
            if t.state == TrainState::Running || (t.state == TrainState::Stopped(1) && !t.departing()) {
                if planned && t.strict {
                    self.right_of_way(i, &lists);
                } else if planned {
                    self.runs_through(i);
                } else {
                    self.block_control(i, &lists);
                }
            }
            if self.trains[i].leaves {
                self.trains[i].moved = 0.0;
            } else {
                self.trains[i].step(&self.net);
            }
            for l in &mut lists {
                l.retain(|&j| j != i);
            }
            self.occupy(&mut lists, i, |p| self.blocks[p]);
        }
    }

    /// The stop train `i` stands at, until there is nothing left to do; then it leaves as its next
    /// step begins.
    fn serve_stop(&mut self, i: usize) {
        let arrived = self.trains[i].serving.is_some() && std::mem::take(&mut self.trains[i].arrived);
        if arrived && crate::ways::smart() {
            self.trains[i].strict = self.routing != 0;
        }
        if arrived && (self.players[self.trains[i].owner].ai || self.trains[i].chooses) {
            let t = &self.trains[i];
            let leg = t.leg;
            let actor = std::mem::replace(&mut self.actor, t.owner);
            let t = &self.trains[i];
            let (mut cars, more) = self.auto_consist(leg, &t.stops, &t.engine, t.counter, &t.cars);
            // nothing to take: the list of the stop it comes from, which as a loop begins is this one
            if cars.is_empty() && t.arrivals > 0 && !t.begun {
                cars = t.plan.get((leg + t.stops.len() - 1) % t.stops.len()).map(|p| p.cars.clone()).unwrap_or_default();
            }
            self.actor = actor;
            self.trains[i].full |= more && self.calendar.months(self.trains[i].counter) > 36;
            if let Some(p) = self.trains[i].plan.get_mut(leg) {
                p.cars = cars;
            }
        }
        if !self.trains[i].departing() {
            return;
        }
        let actor = std::mem::replace(&mut self.actor, self.trains[i].owner);
        let busy = self.service(i);
        self.actor = actor;
        if busy {
            return;
        }
        if self.plans_traffic() && self.trains[i].strict && !self.plan_departure(i) {
            // nowhere to go for now: it looks again in a while
            self.trains[i].state = TrainState::Stopped(5);
            return;
        }
        self.trains[i].done_here(&self.net);
    }

    /// Train `i` leaves its stop: it turns to the next leg, or begins its next loop.
    /// Until now it stood as it had come in, so an order or a new engine in between found it so.
    fn let_go(&mut self, i: usize) {
        let gave_up = !self.trains[i].strict;
        let (routing, lead) = (self.routing, self.lead(i));
        let t = &mut self.trains[i];
        t.state = TrainState::Stopped(1);
        t.lead = lead;
        let begins = t.loop_ends() && (self.begin_anew(i) || self.trains[i].begin_loop(&self.net));
        let t = &mut self.trains[i];
        if !begins {
            t.turn_around(&self.net);
        }
        t.strict = routing != 0 && !(gave_up && crate::ways::smart());
        if !begins {
            let lead = self.lead(i);
            self.trains[i].set_lead(&self.net, lead);
            self.note_departure(i);
        }
    }

    /// Train `i` has run its loop, and new stops wait for the next one. False when there are none, or
    /// no track joins them any more.
    fn begin_anew(&mut self, i: usize) -> bool {
        let t = &self.trains[i];
        let Some((stops, plan)) = t.waiting.clone() else { return false };
        let Some(new) = Train::new(&self.net, t.engine.clone(), &stops, &[], &self.taken_track(Some(i))) else { return false };
        self.trains[i].begin_anew(&self.net, new, plan);
        true
    }

    /// A signal at every junction.
    pub fn auto_signals(&mut self) {
        for n in &mut self.net.nodes {
            if n.pieces.len() >= 3 {
                n.signal = true;
            }
        }
        self.blocks = self.net.blocks();
        self.list_anew(self.actor);
    }

    /// After new track from piece `first` on, each piece in turn as the original carries out its
    /// orders for them: it `joins` the stations it passes if it is double track or a rival's platform
    /// (with F10 all track does) and shapes the ground, whose heights change only with the next frame
    /// there, so a station that moves to it stands on the ground of before. Then the signal of a
    /// junction it makes, or if it makes none the places for those of all the player's stations. These
    /// wait for the last piece of the plan ([`Self::drop_station_signals`]).
    fn signals_after_building(&mut self, first: usize, joins: bool) {
        let own: Vec<usize> = (0..self.net.stations.len()).filter(|&s| self.net.stations[s].owner == self.actor).collect();
        for p in first..self.net.pieces.len() {
            if joins || crate::network::shaping() {
                self.net.attach_station_tracks(&[p], |q| self.world.surface_at(q).0);
            }
            self.conform_piece(p);
            let ends = [self.net.pieces[p].a, self.net.pieces[p].b];
            let forks: Vec<usize> =
                ends.into_iter().filter(|&n| self.net.nodes[n].pieces.iter().filter(|&&q| q <= p).count() >= 3).collect();
            if forks.is_empty() {
                self.find_station_signals(&own, p);
            }
            for n in forks {
                self.net.nodes[n].signal = true;
            }
        }
        self.auto_signals();
    }

    /// Where the signals of the player's stations `of` go (rivals get none), with the
    /// track up to piece `last` there: on every track of every station, towards its `b` end and then
    /// `a`, 750 out where 1000 units of track run on without junction or signal.
    fn find_station_signals(&mut self, of: &[usize], last: usize) {
        if self.players[self.actor].ai {
            return;
        }
        let ways = of.iter().flat_map(|&st| self.net.station_tracks(st).into_iter().flat_map(move |p| [(st, p, true), (st, p, false)]));
        let found: Vec<_> = ways
            .filter(|&(st, p, fwd)| self.signal_spot(st, p, fwd, 1000.0, last).is_some())
            .filter_map(|(st, p, fwd)| self.signal_spot(st, p, fwd, 750.0, last))
            .filter_map(|(p, t, fwd)| Some((p, self.off_structures(p, t, fwd)?)))
            .collect();
        self.signal_orders.extend(found);
    }

    /// Put the signals found there, one after another as the original's orders for them come: on a
    /// piece cut by an earlier one a later one stands at its share of what is left, and one found
    /// after each of the pieces of a plan comes as many times.
    pub(crate) fn drop_station_signals(&mut self) {
        for (p, t) in std::mem::take(&mut self.signal_orders) {
            self.drop_station_signal(p, t);
        }
        self.auto_signals();
    }

    /// The point `out` units of track from the stop on track `p` of station `st`, walking towards
    /// the piece's `b` end or `a`: piece, its curve's parameter there and direction.
    /// Within 150 of a piece end it is that end. None past a junction, a signal or the end of the
    /// track, of which there are the pieces up to `last`.
    fn signal_spot(&self, st: usize, p: usize, fwd: bool, out: f32, last: usize) -> Option<(usize, f32, bool)> {
        let pieces = |n: usize| self.net.nodes[n].pieces.iter().copied().filter(|&q| q <= last);
        let clear = |n: usize| !self.net.nodes[n].signal && pieces(n).count() < 3;
        let (mut p, mut fwd) = (p, fwd);
        let stop = self.net.stop_on_way(st, p);
        let mut d = if fwd { -stop } else { stop - self.net.pieces[p].curve.length };
        for _ in 0..self.net.pieces.len() {
            let piece = &self.net.pieces[p];
            let len = piece.curve.length;
            let (entry, exit) = if fwd { (piece.a, piece.b) } else { (piece.b, piece.a) };
            if d + len <= out {
                let next = pieces(exit).find(|&q| q != p)?;
                if !clear(exit) {
                    return None;
                }
                d += len;
                fwd = self.net.pieces[next].a == exit;
                p = next;
                continue;
            }
            let along = out - d;
            let along = if along < 150.0 {
                clear(entry).then_some(0.0)?
            } else if len - along < 150.0 {
                clear(exit).then_some(len)?
            } else {
                along
            };
            return Some((p, if fwd { along / len } else { 1.0 - along / len }, fwd));
        }
        None
    }

    /// A station's signal at `t` of piece `p`: on a bridge or in a tunnel, 150 short of that. (Where
    /// those stand is their arc's share of the length, which is taken for the parameter.)
    fn off_structures(&self, p: usize, t: f32, fwd: bool) -> Option<f32> {
        let piece = &self.net.pieces[p];
        let len = piece.curve.length;
        let over = piece.spans.iter().map(|s| (s.start / len, (s.start + self.world.structures.span_len(s)) / len));
        let Some((a, b)) = over.into_iter().find(|&(a, b)| (a..=b).contains(&t)) else { return Some(t) };
        let short = 150.0 / len;
        let t = if fwd { a - short } else { b + short };
        (0.0..=1.0).contains(&t).then_some(if t < short {
            0.0
        } else if t > 1.0 - short {
            1.0
        } else {
            t
        })
    }

    /// Put a station's signal at `t` of piece `p` as that is now: at one of its ends, or in a cut there.
    fn drop_station_signal(&mut self, p: usize, t: f32) {
        let piece = &self.net.pieces[p];
        let (a, b) = (piece.a, piece.b);
        let cut = piece.curve.arc_at(t);
        if t <= 0.0 {
            if self.net.nodes[a].pieces.len() >= 2 {
                self.net.nodes[a].signal = true;
            }
        } else if t >= 1.0 {
            if self.net.nodes[b].pieces.len() >= 2 {
                self.net.nodes[b].signal = true;
            }
        } else if let Ok((m, _)) = self.cut_piece(p, cut) {
            self.net.nodes[m].signal = true;
        }
    }

    /// Train `a` goes before train `b` in a block: lower panel
    /// priority, full load, passengers/mail only, faster engine, the place on its railroad's list.
    fn before(&self, a: usize, b: usize) -> bool {
        let key = |i: usize| {
            let t = &self.trains[i];
            let full = !t.cars.is_empty() && t.cars.iter().all(|c| c.amount >= 1.0);
            let pax = !t.cars.is_empty() && t.cars.iter().all(|c| self.world.goods[c.good].class < 2);
            let speed =
                crate::train::engine_speed_with(&t.engine, t.counter, t.load, 0.0, self.patent_mod(t.owner, crate::events::LOCO_POWER));
            (t.priority, !full, !pax, -speed, (t.slot, i))
        };
        let (ka, kb) = (key(a), key(b));
        (ka.0, ka.1, ka.2).cmp(&(kb.0, kb.1, kb.2)).then(ka.3.total_cmp(&kb.3)).then(ka.4.cmp(&kb.4)).is_lt()
    }

    /// Lights of the signal at node `n`: its direction, then the block it stands in
    /// and each block it leads to, `r` while a train is there and `g` when not.
    pub fn signal_lights(&self, n: NodeId, busy: &[bool]) -> Option<(f32, String)> {
        let (p, next) = self.net.signal_view(n)?;
        let light = |p: usize| if self.blocks.get(p).is_some_and(|&b| busy.get(b) == Some(&true)) { 'r' } else { 'g' };
        let mut lights: String = std::iter::once(p).chain(next).map(light).collect();
        if lights.len() < 2 {
            lights.push('g');
        }
        Some((wrap(self.net.away(p, n) + std::f32::consts::PI), lights))
    }

    /// The track in blocks where a train other than `but` is.
    fn taken_track(&self, but: Option<usize>) -> Vec<usize> {
        let busy = self.blocks_with_trains(but);
        (0..self.net.pieces.len()).filter(|&p| self.blocks.get(p).is_some_and(|&b| busy[b])).collect()
    }

    /// Which blocks have a train in them.
    pub fn busy_blocks(&self) -> Vec<bool> {
        self.blocks_with_trains(None)
    }

    fn blocks_with_trains(&self, but: Option<usize>) -> Vec<bool> {
        let mut busy = vec![false; self.blocks.iter().max().map_or(0, |m| m + 1)];
        for (_, t) in self.trains.iter().enumerate().filter(|x| Some(x.0) != but && !x.1.unlisted) {
            for (p, _) in t.pieces_between(t.dist - t.length(), t.dist) {
                if let Some(&b) = self.blocks.get(p) {
                    busy[b] = true;
                }
            }
        }
        busy
    }

    /// All trains of railroad `p` are written into their blocks anew: with every change of its
    /// track, signals and routes, when it sells a train or one is stuck for long. One just bought is
    /// among them once its first step has given it a way.
    fn list_anew(&mut self, p: usize) {
        self.trains.iter_mut().filter(|t| t.owner == p).for_each(|t| t.unlisted &= t.new);
    }

    /// Block occupancy: each train is in the blocks under its length, in
    /// the order the trains go first; a block is free for T when T is first in its list.
    pub(crate) fn block_lists(&self) -> Vec<Vec<usize>> {
        let n = self.blocks.iter().max().map_or(0, |m| m + 1);
        let mut lists = vec![Vec::new(); n];
        for i in 0..self.trains.len() {
            self.occupy(&mut lists, i, |p| self.blocks[p]);
        }
        lists
    }

    fn occupy(&self, lists: &mut [Vec<usize>], i: usize, block: impl Fn(usize) -> usize) {
        let t = &self.trains[i];
        if t.unlisted {
            return;
        }
        for (p, _) in t.pieces_between(t.dist - t.length(), t.dist) {
            let l = &mut lists[block(p)];
            if !l.contains(&i) {
                let at = l.iter().position(|&j| self.before(i, j)).unwrap_or(l.len());
                l.insert(at, i);
            }
        }
    }

    /// Entry into the blocks ahead. Strict: its own block and every
    /// one up to the platform of the next stop must be free, else it takes another way at a switch or stops short
    /// (`Train::held_at`). Lenient: strict again once they are; until then only a
    /// train that goes first and lies over it on the same track holds it, or, on the platform's
    /// piece, the same limit. No reservation ahead.
    fn block_control(&mut self, i: usize, lists: &[Vec<usize>]) {
        let blocks = &self.blocks;
        let free = |p: usize| lists[blocks[p]].first().is_none_or(|&f| f == i);
        let t = &self.trains[i];
        let may_reroute = t.reroute_in == 0 && !crate::ways::smart();
        // strict looks from the engine's origin, lenient from its front
        let at = t.route_index(if t.strict { (t.dist - t.engine.front).max(0.0) } else { t.dist });
        let mut clear = free(t.route()[at].0);
        // (the way goes on past the platform, but that track is not asked for)
        let ahead = |t: &Train, at: usize| t.route().iter().take(t.way_end(&self.net) + 1).skip(at + 1).all(|r| free(r.0));
        if clear && !ahead(t, at) {
            clear = false;
            let t = &mut self.trains[i];
            if may_reroute && let Some(changed) = t.try_reroute(&self.net, at, free) {
                t.reroute_in = t.priority as u32 * 10 + 1;
                if changed {
                    let at = t.route_index(if t.strict { (t.dist - t.engine.front).max(0.0) } else { t.dist });
                    clear = free(t.route()[at].0) && ahead(t, at);
                }
            }
        }
        let t = &self.trains[i];
        let mut passed = false;
        let limit = if clear {
            f32::INFINITY
        } else if t.strict || at == t.way_end(&self.net) {
            t.held_at(&self.net, at, blocks, free)
        } else {
            let spans = t.spans(&self.net);
            passed = lists.iter().filter(|l| l.contains(&i)).any(|l| {
                l.iter().take_while(|&&j| j != i).any(|&j| {
                    self.trains[j].spans(&self.net).iter().any(|&(q, c, d)| spans.iter().any(|&(p, a, b)| q == p && a < d && c < b))
                })
            });
            if passed { t.dist } else { f32::INFINITY }
        };
        let routing = self.routing;
        let t = &mut self.trains[i];
        (t.block_limit, t.passed) = (limit, passed);
        t.reroute_in = t.reroute_in.saturating_sub(1);
        if clear {
            t.strict = true;
        }
        if routing == 0 {
            t.strict = false;
        }
    }

    /// Immobility counter (per world tick): after 151 ticks at the block
    /// limit a train turns lenient; if it already was, the player is told once and it counts on.
    fn stuck_tick(&mut self) {
        let slot = self.calendar.slot();
        let mut through = vec![0usize; self.net.stations.len()];
        for t in &self.trains {
            let mut seen = Vec::new();
            for &s in &t.stops {
                if !seen.contains(&s) {
                    seen.push(s);
                    if let Some(n) = through.get_mut(s) {
                        *n += 1;
                    }
                }
            }
        }
        let mut anew = Vec::new();
        for t in &mut self.trains {
            let held = t.state == TrainState::Running && t.dist >= t.block_limit && t.block_limit <= t.limit || t.table.shut;
            // as the original: everything at a stop counts as moving. Attaching (bit 9)
            // counts only while it also drives, which the original's own order of actions never does
            t.stats.tick(slot, if held { 2 } else { 0 });
            if !held {
                t.stuck = 0;
                continue;
            }
            t.stuck += 1;
            if t.stuck == 37 || t.stuck == crate::train::STUCK_TICKS {
                anew.push(t.owner);
            }
            // (ours: one whose turn will come waits for it)
            if t.stuck < 6 * crate::train::STUCK_TICKS && t.strict && t.table.hope && crate::ways::smart() {
                continue;
            }
            if t.stuck >= crate::train::STUCK_TICKS && (t.strict || t.stuck == crate::train::STUCK_TICKS) {
                if t.strict {
                    t.stuck = 0;
                    t.strict = false;
                } else {
                    // the alert and its suggestion, by the number of tracks at the next station
                    let st = t.stations[1];
                    let at = match self.net.stations[st].serves {
                        Serves::City(c) => &self.world.cities[c].name,
                        Serves::Industry(i) => &self.producers[self.world.cities.len() + i].name,
                    };
                    let n = through.get(st).copied().unwrap_or(0);
                    let tip = match (self.net.station_tracks(st).len(), &self.net.stations[st].serves) {
                        (1, _) => format!("Try adding a parallel track at {at}."),
                        (2, _) => format!("Try adding another parallel track at {at}."),
                        // (the second full stop is the original's)
                        (_, Serves::City(_)) => format!("Try rerouting some of the {n} trains going through {at}.."),
                        _ => format!("Try rerouting some of the {n} trains going through {at}."),
                    };
                    if t.owner == 0 {
                        let p = t.pose(&self.net, t.dist).0;
                        self.news_at.push((self.news.len(), [p[0], p[1]]));
                        self.links.push((self.news.len(), crate::events::Link::Train(t.id)));
                        self.news.push(format!("This train has been immobile for quite some time!\n{tip}"));
                    }
                }
            }
        }
        anew.into_iter().for_each(|p| self.list_anew(p));
    }

    /// Drop a signal on piece `p` at arc length `s` (CREATESIGNAL): one per node; inside a
    /// piece it splits the piece.
    pub fn place_signal(&mut self, p: usize, s: f32) -> Result<NodeId> {
        ensure!(self.net.pieces[p].owner == self.actor, "Left-click on your track");
        let len = self.net.pieces[p].curve.length;
        let (a, b) = (self.net.pieces[p].a, self.net.pieces[p].b);
        let node = if s <= 0.0 {
            a
        } else if s >= len {
            b
        } else {
            self.cut_piece(p, s)?.0
        };
        self.net.nodes[node].signal = true;
        self.blocks = self.net.blocks();
        self.list_anew(self.actor);
        Ok(node)
    }

    /// Reshape the terrain under piece `p`.
    pub fn conform_piece(&mut self, p: usize) {
        if let Some(held) = &mut self.held {
            return held.push(p);
        }
        let curve = self.net.pieces[p].curve.clone();
        let samples = crate::structures::sample(&self.world, &self.world.structures, &curve);
        // the player's bridges and tunnels are found anew on the ground as the piece before left
        // it; a rival keeps those of its plan, and the price is the plan's
        if !self.players[self.actor].ai {
            self.net.fit_spans(&self.world, p, self.calendar.year, None);
        }
        let bridges = self.world.structures.bridged(&self.net.pieces[p].spans, curve.length);
        let r = crate::earthworks::conform(&mut self.world, &curve, &bridges, &samples, crate::earthworks::Mode::Build);
        self.terrain_dirty = crate::earthworks::union(self.terrain_dirty, r);
        // track there before gets the tunnels for one more beside it (1.1's)
        for q in self.net.beside_tunnel(&curve, &samples, self.net.pieces[p].owner, Some(p)).concat() {
            self.net.fit_spans(&self.world, q, self.calendar.year, None);
        }
        if let Some(t) = &mut self.towns {
            t.laid(&curve, &self.net.pieces[p].spans, !self.players[self.actor].ai);
        }
    }

    /// The ground as it would be with the pieces `plan` laid, shown to `look` with the rectangle changed, and put back at once.
    pub fn with_plan_ground<T>(
        &mut self,
        plan: &[(crate::network::Curve, Vec<crate::structures::Span>)],
        look: impl FnOnce(&World, Option<crate::earthworks::Rect>) -> T,
    ) -> T {
        crate::earthworks::begin(&mut self.world);
        let mut rect = None;
        for (curve, spans) in plan {
            let samples = crate::structures::sample(&self.world, &self.world.structures, curve);
            let bridges = self.world.structures.bridged(spans, curve.length);
            rect = crate::earthworks::union(
                rect,
                crate::earthworks::conform(&mut self.world, curve, &bridges, &samples, crate::earthworks::Mode::Build),
            );
        }
        let r = look(&self.world, rect);
        crate::earthworks::end(&mut self.world, true);
        r
    }

    /// Track ends may only be joined by their owner.
    fn check_node_owner(&self, n: NodeId) -> Result<()> {
        let ok = self.net.nodes[n].pieces.iter().all(|&p| self.net.pieces[p].owner == self.actor);
        ensure!(ok, "That track belongs to another railroad");
        Ok(())
    }

    /// Industry share of a delivery: credit = trunc(((L+1)·0.15+0.05)·receipt)
    /// is counted for the industry and paid to its owner, whoever brought the goods (before 1.1
    /// it went to the one who brought them).
    fn industry_credit(&mut self, p: usize, receipt: i64) {
        if !matches!(self.producers[p].owner, Owner::Industry(_)) {
            return;
        }
        let level = self.producers[p].level as f32;
        let part = self.rules.shares[self.side(self.producers[p].holder.unwrap_or(0))];
        let credit = (((level + 1.0) * 0.15 + 0.05) * receipt as f32 * part) as i64;
        if credit <= 0 {
            return;
        }
        let pr = &mut self.producers[p];
        pr.share[0] += credit;
        pr.share[2] += credit;
        if let Some(owner) = pr.holder {
            self.waiting = false;
            let what = format!("{} share", pr.name);
            let pl = &mut self.players[owner];
            pl.cash += credit;
            pl.book(self.calendar.year, "Industry shares", credit);
            pl.income += credit;
            // earnings of the running row too since 1.1
            pl.month[0] += credit;
            pl.ledger.push((what, credit));
            let at = self.seen_at(p);
            self.raise(owner, format!("+{}", money(credit)), [at[0], at[1], at[2] + 150.0], true);
        }
    }

    /// Growth score input `x` for producer `p`; applies level changes. In-city industries
    /// pass gains on to their city.
    fn grow(&mut self, p: usize, x: f32) {
        if let Owner::Industry(i) = self.producers[p].owner
            && let Some(c) = self.world.industries[i].city.filter(|_| x > 0.0)
        {
            self.grow(c, x);
        }
        let r = &self.rules;
        let x = match self.producers[p].owner {
            _ if x < 0.0 => {
                if r.shrink {
                    x
                } else {
                    0.0
                }
            }
            Owner::City(_) => x * r.growth[0],
            Owner::Industry(_) => x * r.growth[1],
        };
        let event = self.producers[p].add_growth(x, self.world.city_types.len().saturating_sub(1) as u32);
        match self.producers[p].owner {
            Owner::City(c) => match event {
                Growth::Grew => self.set_city_level(c, self.producers[p].level + 1),
                Growth::Shrank => self.set_city_level(c, self.producers[p].level - 1),
                Growth::None => {}
            },
            Owner::Industry(i) => {
                let level = self.producers[p].level;
                self.world.industries[i].level = level;
                if event != Growth::None {
                    self.resize_site(i);
                }
                let served_by_human =
                    (0..self.net.stations.len()).any(|s| self.net.stations[s].owner == 0 && self.station_producers(s).contains(&p));
                // (one that shrinks says nothing)
                if event == Growth::Grew && served_by_human {
                    let at = self.producers[p].pos;
                    self.news_at.push((self.news.len(), [at[0], at[1]]));
                    self.links.push((self.news.len(), crate::events::Link::Place(p)));
                    let line = self.growth_line(p, level);
                    self.news.push(line);
                }
            }
        }
    }

    /// The yard of a rural industry that changed its size: 4·(level + 1) models, the new ones by the game's own dice.
    pub(crate) fn resize_site(&mut self, i: usize) {
        let ind = &self.world.industries[i];
        let ty = &self.world.industry_types[ind.ty];
        if ind.city.is_some() || ty.secondary.is_none() {
            return;
        }
        let (have, want, at, ty) = (ind.site.len(), 4 * (ind.level as usize + 1), ind.pos, ty.clone());
        self.world.industries[i].site.truncate(want);
        for k in have..want {
            let e = crate::industries::SiteEntry::drawn(&ty, at, k, true, &mut |n| self.rand_int(n));
            self.world.industries[i].site.push(e);
        }
    }

    /// What an industry that grew to `level` says: its size, then what it does better.
    fn growth_line(&self, p: usize, level: u32) -> String {
        let pr = &self.producers[p];
        let size = if level == 1 { "medium" } else { "large" };
        let mut makes: Vec<&str> = Vec::new();
        for g in pr.recipes.iter().filter_map(|r| r.output) {
            let name = self.world.goods[g].name.as_str();
            if !makes.contains(&name) {
                makes.push(name);
            }
        }
        let takes = pr.recipes.iter().any(|r| r.input.is_some());
        let better = match (makes.as_slice(), pr.holder) {
            ([], Some(h)) => format!("Generates more revenue for {}.", self.players[h].name),
            ([], None) => "Generates more revenue for the owner of the industry.".into(),
            _ if takes => format!("{} converts faster and stores more.", pr.name),
            (makes, _) => format!("Produces {} faster and stores more.", makes.join(" and ")),
        };
        format!("{} grew to {size} size.\n{better}", pr.name)
    }

    /// Change a city's kind; its buildings and the reach of its
    /// stations follow. One that grows does what the new kind says beside what it did, one that shrinks starts with nothing in store.
    pub fn set_city_level(&mut self, c: usize, level: u32) {
        let old = self.producers[c].level;
        let Some(kind) = self.world.city_type(level).filter(|_| level != old).cloned() else { return };
        self.world.cities[c].level = level;
        let fresh: Vec<_> = kind.recipes.iter().filter_map(|d| crate::producers::recipe(&self.world, d, d.max)).collect();
        let p = &mut self.producers[c];
        let taken: Vec<usize> = p.recipes.iter().filter_map(|r| r.input).collect();
        if level < old {
            p.recipes.clear();
            for &g in &taken {
                if !p.took.contains(&g) {
                    p.took.push(g);
                }
            }
        }
        for r in fresh {
            match p.recipes.iter_mut().find(|o| (o.input, o.output) == (r.input, r.output)) {
                Some(o) => (o.ratio, o.max) = (r.ratio, r.max),
                None => {
                    // (the rivals are not told that the city makes it now)
                    if let Some(out) = r.output.filter(|&o| !self.makers.iter().any(|m| (m.0, m.1) == (r.input, o))) {
                        self.makers.push((r.input, out, Vec::new()));
                    }
                    p.recipes.push(r);
                }
            }
        }
        p.level = level;
        if level < old {
            return; // the original says nothing about it
        }
        let mut new: Vec<usize> = p.recipes.iter().filter_map(|r| r.input).filter(|g| !taken.contains(g)).collect();
        new.sort_unstable();
        new.dedup();
        let name = &self.world.cities[c].name;
        let sub = if new.is_empty() {
            "Growth is awesome!".into()
        } else {
            let goods: Vec<&str> = new.iter().map(|&g| self.world.goods[g].name.as_str()).collect();
            format!("{name} now demands the following goods: {}.", goods.join(", "))
        };
        self.news_at.push((self.news.len(), self.world.cities[c].pos));
        self.links.push((self.news.len(), crate::events::Link::Place(c)));
        self.news.push(format!("{name} has grown to be a {}.\n{sub}", kind.name));
    }

    /// Opening price of an industry (`industry_value`):
    /// (round(growth)·1000 + 6·mean input quote) · (L+1). Only asked for city industries,
    /// which all have inputs (rural ones would divide by zero; we use 0).
    pub fn industry_value(&self, i: usize) -> i64 {
        let p = &self.producers[self.world.cities.len() + i];
        let quotes: Vec<i32> = p.recipes.iter().filter_map(|r| r.input).map(|g| self.car_price(g)).collect();
        let mean = if quotes.is_empty() { 0 } else { quotes.iter().sum::<i32>() / quotes.len() as i32 };
        let value = (p.growth.trunc() as i64 * 1000 + 6 * mean as i64) * (p.level + 1) as i64;
        self.industry_cost(p.holder.unwrap_or(self.actor), value)
    }

    /// Put industry `i` up for auction (INDUSTRYAUCTION): the opening
    /// price is reserved from cash at once. For one run down it is below zero: cash goes up.
    pub fn start_auction(&mut self, i: usize) -> Result<i64> {
        let p = self.world.cities.len() + i;
        ensure!(i < self.world.industries.len(), "No such industry");
        ensure!(self.producers[p].in_city, "Only city industries can be bought");
        ensure!(self.producers[p].holder.is_none(), "{} is already owned", self.producers[p].name);
        let busy = self.auction.iter().chain(&self.auction_queue).any(|a| a.patent.is_none() && a.industry == i);
        ensure!(!busy, "{} is already up for auction", self.producers[p].name);
        let price = self.industry_value(i);
        ensure!(self.players[self.actor].cash >= price, "Not enough cash ({} needed)", money(price));
        self.players[self.actor].cash -= price;
        self.auction_queue.push(Auction {
            industry: i,
            bid: price,
            ticks: self.auction_ticks(),
            leader: self.actor,
            patent: None,
            led: true,
            since: 0,
        });
        Ok(price)
    }

    /// Whether industry `i` waits behind another auction (`auction_queue_contains`,
    /// but not the first): its button is off then, that of the one that runs is not.
    pub fn auction_waits(&self, i: usize) -> bool {
        self.auction.iter().chain(&self.auction_queue).position(|a| a.patent.is_none() && a.industry == i).is_some_and(|k| k > 0)
    }

    /// Raise the running bid by `step` (UI: 10 000 or 50 000); while nobody has bid
    /// the small one stands for the asked price itself (since 1.1). The bidder's cash (plus its
    /// own reservation when it leads) must cover the new bid; the previous leader gets its
    /// reservation back; the timer gets at least 15 s.
    pub fn raise_bid(&mut self, step: i64) -> Result<()> {
        ensure!(step > 0, "Bid must raise the price");
        let me = self.actor;
        let least = if self.world.name == "Tutorial" { AUCTION_EXTEND / 2 } else { AUCTION_EXTEND };
        let Some(a) = self.auction.as_mut() else { anyhow::bail!("No auction running") };
        let bid = if a.led || step > 10_000 { a.bid + step } else { a.bid };
        // compared without a sign: from below zero no bid goes to zero or past it
        ensure!(bid as u32 > a.bid as u32 || (!a.led && bid == a.bid), "Bid must raise the price");
        let own = if a.led && a.leader == me { a.bid } else { 0 };
        ensure!(self.players[me].cash + own >= bid, "Not enough cash");
        if a.led {
            self.players[a.leader].cash += a.bid;
        }
        self.players[me].cash -= bid;
        a.bid = bid;
        a.leader = me;
        a.led = true;
        a.since = self.ticks;
        a.ticks = a.ticks.max(least);
        Ok(())
    }

    /// How long an auction runs.
    pub(crate) fn auction_ticks(&self) -> i32 {
        if self.world.name == "Tutorial" { AUCTION_TICKS / 3 } else { AUCTION_TICKS }
    }

    /// What a loaded game starts anew: the auction that runs, with its bid, and what the rivals know: who
    /// makes what, what the places want and how far apart their stations are.
    pub fn begin_as_loaded(&mut self) {
        self.makers.clear();
        self.note_makers(0);
        self.known = Default::default();
        self.apart.clear();
        if let Some(a) = self.auction.take() {
            self.auction_queue.insert(0, Auction { ticks: self.auction_ticks(), ..a });
        }
    }

    /// One world tick of the auction manager (`auction_tick`).
    fn auction_tick(&mut self) {
        if self.auction.is_none() && self.auction_queue.first().is_some_and(|a| a.since < self.ticks) {
            let a = self.auction_queue.remove(0);
            self.auction = Some(Auction { since: self.ticks, ..a });
            self.waiting = false;
            return;
        }
        let Some(a) = self.auction.as_mut() else { return };
        if a.led && self.players[a.leader].out {
            a.led = false; // taken over: its bid is void
        }
        a.ticks -= 1;
        if a.ticks > 0 {
            return;
        }
        // BUYINDUSTRY: the reservation comes back, the bid is paid
        let a = self.auction.take().unwrap();
        if a.patent.is_some() {
            self.award_patent(&a);
            return;
        }
        if !a.led {
            return;
        }
        let p = &mut self.producers[self.world.cities.len() + a.industry];
        p.holder = Some(a.leader);
        p.price = a.bid;
        p.share = [0; 3];
        let name = p.name.clone();
        self.news_at.push((self.news.len(), [p.pos[0], p.pos[1]]));
        let w = &mut self.players[a.leader];
        w.ledger.push((format!("Industry {name}"), -a.bid));
        w.book(self.calendar.year, "Industries", -a.bid);
        w.outlay += a.bid;
        w.prestige += 1;
        self.links.push((self.news.len(), crate::events::Link::Won(self.world.cities.len() + a.industry)));
        self.news.push(format!("{} wins {name} auction\nWinning bid: {}", w.name, money(a.bid)));
    }

    /// Build an in-city industry type `ty` in city `c` (CREATEINDUSTRY): iCost, no auction;
    /// one type per city; 1/2/3 lots for Village/Town/City+.
    pub fn build_industry(&mut self, c: usize, ty: usize) -> Result<usize> {
        #[cfg(feature = "multiplayer")]
        if let Some(rules) = &self.scenario_rules {
            ensure!(rules.allows(ty as u32), "Industry locked by scenario");
        }
        let t = self.world.industry_types.get(ty).ok_or_else(|| anyhow::anyhow!("No such industry type"))?;
        ensure!(t.in_city && t.cost >= 0, "Can't build {} here", t.name);
        let cost = self.industry_cost(self.actor, t.cost);
        let here: Vec<usize> = (0..self.world.industries.len()).filter(|&i| self.world.industries[i].city == Some(c)).collect();
        ensure!(!here.iter().any(|&i| self.world.industries[i].ty == ty), "Industry already exists");
        let lots = [1, 2, 3, 3][self.producers[c].level.min(3) as usize];
        ensure!(here.len() < lots, "The city is too small");
        let name = format!("{} {}", self.world.cities[c].name, t.name);
        self.spend(format!("Industry {name}"), cost)?;
        let cp = self.world.cities[c].pos;
        self.world.industries.push(crate::industries::Industry {
            ty,
            pos: [cp[0] + 250.0, cp[1]],
            yaw: 0.0,
            level: 0,
            city: Some(c),
            site: Vec::new(),
            lot: None,
            called: 0,
        });
        let i = self.world.industries.len() - 1;
        let mut p = crate::producers::industry_producer(&self.world, i);
        p.holder = Some(self.actor);
        p.price = cost;
        self.producers.push(p);
        self.note_makers(self.producers.len() - 1);
        self.ai_tear_card(self.producers.len() - 1);
        Ok(i)
    }

    /// Upgrade a city station one level (UPGRADEDEPOT): Depot → Station
    /// → Terminal for the full BuildCost of the new level.
    pub fn upgrade_station(&mut self, s: usize) -> Result<()> {
        let st = &self.net.stations[s];
        ensure!(st.owner == self.actor, "That is not your station");
        ensure!(matches!(st.serves, Serves::City(_)), "Annexes cannot be upgraded");
        let Some(next) = self.world.depots.sized(st.size + 1).cloned() else { bail!("{} is already a {}", st.name, st.def.name) };
        let cost = self.station_cost(self.actor, next.build_cost);
        self.spend(format!("{} to {}", st.name, next.name), cost)?;
        self.net.stations[s].become_kind(next);
        self.raise(self.actor, paid(cost), self.station_xyz(s), false);
        Ok(())
    }

    pub fn city(&self, name: &str) -> Option<[f32; 2]> {
        self.world.cities.iter().find(|c| c.name == name).map(|c| c.pos)
    }

    /// Scripted setup used by `--demo` and tests: stations at two cities,
    /// joined by a single track piece between the facing station ends.
    pub fn demo(&mut self, a: &str, b: &str) -> Result<()> {
        let (pa, pb) =
            (self.city(a).ok_or_else(|| anyhow::anyhow!("no city {a}"))?, self.city(b).ok_or_else(|| anyhow::anyhow!("no city {b}"))?);
        self.line(pa, pb, 500.0, 500.0).map(|_| ())
    }

    /// Scripted bridge: a Wilmington station and track east across the water.
    pub fn demo_bridge(&mut self) -> Result<NodeId> {
        let a = self.city("Wilmington").ok_or_else(|| anyhow::anyhow!("no Wilmington"))?;
        let s = self.build_station([a[0], a[1] - 500.0], 0.0)?;
        let from = self.net.pieces[self.net.stations[s].piece].b;
        let start = self.net.nodes[from].pos;
        let mut wet = false;
        for k in 1..60 {
            let p = [start[0] + k as f32 * 80.0, start[1]];
            if self.world.is_wet_at(p) {
                wet = true;
            } else if wet {
                return self.build_track(from, Target::Point([p[0] + 200.0, p[1]]));
            }
        }
        anyhow::bail!("no water east of Wilmington")
    }

    /// Scripted tunnel: track that runs down under level ground and on through it.
    pub fn demo_tunnel(&mut self) -> Result<NodeId> {
        let (a, d) = self.dry_line(3_000.0).ok_or_else(|| anyhow::anyhow!("no level ground"))?;
        self.players[0].cash += 1_000_000;
        let at = |k: f32| [a[0] + d[0] * k, a[1] + d[1] * k];
        // deeper than the 300 from which ground is bored through
        let z = self.world.height_at(at(1_500.0)) - 400.0;
        let n = self.build_track_free(a, Target::At(at(1_500.0), z))?;
        self.build_track(n, Target::Point(at(3_000.0)))
    }

    /// Scripted freight line: the shortest buildable annex-to-city line where the city
    /// station (city + in-city industries) accepts a good of the rural industry.
    /// Returns (annex station, city station, good).
    pub fn demo_freight(&mut self, of: Option<&str>) -> Result<(usize, usize, usize)> {
        let n = self.world.cities.len();
        let mut pairs = Vec::new();
        for (k, ind) in self.world.industries.iter().enumerate().filter(|(_, i)| i.city.is_none()) {
            for g in
                self.producers[n + k].recipes.iter().filter_map(|r| r.output).filter(|&g| of.is_none_or(|o| self.world.goods[g].name == o))
            {
                for (c, city) in self.world.cities.iter().enumerate() {
                    let takes = self.producers[c].accepts(g)
                        || (0..self.world.industries.len())
                            .any(|j| self.world.industries[j].city == Some(c) && self.producers[n + j].accepts(g));
                    let d = ((city.pos[0] - ind.pos[0]).powi(2) + (city.pos[1] - ind.pos[1]).powi(2)).sqrt();
                    if takes && (d < 5500.0 || of.is_some()) {
                        pairs.push((d, k, c, g));
                    }
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, k, c, g) in pairs {
            let (net, cash, ledger) = (self.net.clone(), self.players[self.actor].cash, self.players[self.actor].ledger.clone());
            let ind = &self.world.industries[k];
            let h = self.world.industry_types[ind.ty].half_diag;
            let (pi, pc) = (ind.pos, self.world.cities[c].pos);
            match self.line(pi, pc, (h * h + 400.0 * 400.0).sqrt(), 500.0) {
                Ok((a, b)) => return Ok((a, b, g)),
                Err(_) => (self.net, self.players[self.actor].cash, self.players[self.actor].ledger) = (net, cash, ledger),
            }
        }
        anyhow::bail!("No buildable annex-to-city line")
    }

    /// Stations `ka` from `pa` toward `pb` and `kb` from `pb` toward `pa`, joined by one
    /// track piece between their facing ends.
    pub fn line(&mut self, pa: [f32; 2], pb: [f32; 2], ka: f32, kb: f32) -> Result<(usize, usize)> {
        let h = wrap((pb[1] - pa[1]).atan2(pb[0] - pa[0]));
        let dir = [h.cos(), h.sin()];
        let near = |p: [f32; 2], k: f32| [p[0] + dir[0] * k, p[1] + dir[1] * k];
        let sa = self.build_station(near(pa, ka), h)?;
        let sb = self.build_station(near(pb, -kb), h)?;
        // facing ends: b-end of station A (points toward B), a-end of station B
        let from = self.net.pieces[self.net.stations[sa].piece].b;
        let to = self.net.pieces[self.net.stations[sb].piece].a;
        self.build_track(from, Target::Node(to))?;
        Ok((sa, sb))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::network::START_CASH;
    use crate::world::install_dir;

    #[test]
    #[ignore = "needs the original game"]
    fn wilmington_dover_line_on_game_data() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let track: i64 = g.players[0].ledger.iter().filter(|l| l.0 == "Track").map(|l| -l.1).sum();
        eprintln!("Wilmington-Dover track ${track}, cash left ${}", g.players[0].cash);
        // Original game charged 83k-97k for its Dover-Wilmington lines.
        assert!((40_000..=200_000).contains(&track), "track cost {track}");
        assert_eq!(g.players[0].cash, START_CASH - 2 * 50_000 - track);
        assert!(g.net.route(0, 1).is_some());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn passenger_platforms_follow_cargo_class() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let station = 0;
        let people = g.people(station);
        assert!(people.1 > 0);
        let passenger = g.world.goods.iter_mut().find(|g| g.name == "Passengers").unwrap();
        passenger.name = "Elves".into();
        assert_eq!(g.people(station), people);
        assert!(!g.world.goods.iter().find(|g| g.name == "Mail").unwrap().is_passenger());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn route_and_upgrade_an_existing_train() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let pax0 = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        g.buy_train_route(g.engines_for_sale()[0], &[0, 1], &[pax0]).unwrap();
        // the same two stops the other way round, passengers only
        let pax = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        let plan = vec![StopPlan { cars: vec![pax], wait_full: false }; 2];
        assert_eq!(g.transfer_cost(0, &[1, 0]), 0, "track joins them: no transfer fee");
        g.set_route(0, &[1, 0], &plan).unwrap();
        let before = g.trains[0].arrivals;
        for _ in 0..6000 {
            g.step();
        }
        assert!(g.trains[0].arrivals > before, "the re-routed train keeps serving its stops");
        assert_eq!(g.trains[0].stops, vec![1, 0]);
        // a newer engine for it costs the price less the trade-in
        g.calendar.year = 1850;
        let old = g.trains[0].engine.name.clone();
        let e = g.engines_for_sale().into_iter().find(|&e| g.world.engines[e].name != old).unwrap();
        let cash = g.players[0].cash;
        let colour = g.trains[0].look().color;
        assert_eq!(colour, g.world.engines.iter().find(|x| x.name == old).unwrap().color, "rgbDefaultColor");
        let cost = g.upgrade_train(0, e).unwrap();
        assert_eq!(g.trains[0].look().color, colour, "the colour survives the engine swap");
        assert!(cost < g.train_price(&g.world.engines[e]));
        assert_eq!(g.trains[0].counter, 0, "age restarts");
        assert_eq!(g.players[0].cash, cash - cost);
        assert_eq!(g.trains[0].engine.name, g.world.engines[e].name);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_logo_for_all_trains_stays_for_the_new_ones() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let buy = |g: &mut Game| g.buy_train_route(g.engines_for_sale()[0], &[0, 1], &[]).unwrap();
        assert_eq!(buy(&mut g), 0);
        let old = buy(&mut g);
        let was = g.trains[old].look();
        let look = Look { color: [1, 2, 3], skin: 1, logo: 7 };
        g.paint_train(0, look, [true, false]);
        assert_eq!(g.trains[0].look(), look);
        assert_eq!(g.trains[old].look(), Look { logo: 7, ..was }, "only the logo was for all");
        let new = buy(&mut g);
        assert_eq!(g.trains[new].look(), Look { logo: 7, ..was });
        g.paint_train(0, look, [false; 2]);
        assert_eq!(g.players[0].paint, (None, Some(7)), "a train painted alone changes nothing for the rest");
    }

    /// As in a saved game of the original, where old cars (`_v1`, shorter) ride behind a Mikado and
    /// a P5a next to newer ones.
    #[test]
    #[ignore = "needs the original game"]
    fn cars_stay_as_built_behind_a_new_engine() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let coal = g.world.goods.iter().position(|x| x.name == "Coal").unwrap();
        let find = |n: &str| g.world.engines.iter().position(|e| e.name.contains(n)).unwrap();
        let (old, new) = (find("Consolidation"), find("Mikado"));
        g.buy_train(0, 1, &[]).unwrap();
        g.calendar.year = 1950;
        g.upgrade_train(0, old).unwrap();
        g.trains[0].cars = vec![g.world.engines[old].new_car(coal), crate::economy::Car::empty(coal)];
        g.upgrade_train(0, new).unwrap();
        let t = &mut g.trains[0];
        t.cars.push(t.engine.new_car(coal));
        let cars: Vec<_> = t.cars.iter().map(|c| (c.body.as_ref().unwrap().style.as_str(), t.car_len(c).round())).collect();
        assert_eq!(cars, [("_v1", 189.0), ("_v1", 189.0), ("_v2", 211.0)]);
        assert!((t.length() - t.engine_len() - 588.31).abs() < 0.05, "{}", t.length() - t.engine_len());
    }

    /// As a train is done at a stop, where it halts at the next is settled by its length: another
    /// engine before it moves does not change that any more.
    #[test]
    #[ignore = "needs the original game"]
    fn an_engine_changed_as_a_train_leaves_does_not_move_its_next_halt() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.players[0].cash = 5_000_000;
        let cars = g.default_consist(0, 1);
        g.buy_train(0, 1, &cars).unwrap();
        while !(g.trains[0].leaves && g.trains[0].leg == 1) {
            g.step();
        }
        let long = g.trains[0].length();
        for e in g.engines_for_sale() {
            if g.trains[0].length() == long {
                g.upgrade_train(0, e).unwrap();
            }
        }
        let new = g.trains[0].length();
        assert!((new - long).abs() > 1.0);
        while g.trains[0].leg == 1 {
            g.step();
        }
        assert_eq!(g.trains[0].long, long);
        // from the stop after that on it counts as long as it is
        while !(g.trains[0].leaves && g.trains[0].leg == 0) {
            g.step();
        }
        assert_eq!(g.trains[0].long, g.trains[0].length());
    }

    /// Another engine at a stop moves the place where the train stands there: it goes there first, and
    /// only then turns and loads.
    #[test]
    #[ignore = "needs the original game"]
    fn an_engine_changed_at_a_stop_sends_the_train_to_its_place_first() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.players[0].cash = 5_000_000;
        let cars = g.default_consist(0, 1);
        g.buy_train(0, 1, &cars).unwrap();
        while !(g.trains[0].leg == 1 && g.trains[0].serving.is_some()) {
            g.step();
        }
        let loaded = |g: &Game| g.trains[0].cars.iter().any(|c| c.amount > 0.0);
        while loaded(&g) {
            g.step();
        }
        assert!(!g.trains[0].leaves && g.trains[0].first_move == 0.0);
        for e in g.engines_for_sale() {
            if g.trains[0].first_move.abs() <= 1.0 {
                g.upgrade_train(0, e).unwrap();
            }
        }
        let (route, at) = (g.trains[0].route().to_vec(), g.trains[0].dist + g.trains[0].first_move);
        assert!((at - g.trains[0].dist).abs() > 1.0);
        while g.trains[0].first_move != 0.0 || g.trains[0].state == TrainState::Running {
            assert_eq!(g.trains[0].route(), route);
            g.step();
        }
        assert!((g.trains[0].dist - at).abs() < 0.01 && !loaded(&g));
        assert_eq!(g.trains[0].route(), route);
        while g.trains[0].leg == 1 && !loaded(&g) {
            g.step();
        }
        assert!(loaded(&g));
    }

    /// Another engine takes the place of the old one by the origins of their models.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_engine_takes_the_place_of_the_old() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 1 && t.under_way() && t.dist > 1500.0);
        let new = g.world.engines.iter().position(|e| e.name.contains("Mikado")).unwrap();
        g.calendar.year = 1950;
        let origin = |t: &Train| t.dist - t.engine.front;
        let (at, nose, long) = (origin(&g.trains[0]), g.trains[0].engine.front, g.trains[0].length());
        g.upgrade_train(0, new).unwrap();
        // it halts by the length noted when it set out, and by its own on the next way
        assert!(g.trains[0].long == long && (g.trains[0].length() - long).abs() > 10.0);
        let mut later = Game {
            world: g.world.clone(),
            net: g.net.clone(),
            trains: g.trains.clone(),
            blocks: g.blocks.clone(),
            ..Game::new(g.world.clone())
        };
        steps_until(&mut later, |t| t.stations[1] == 0 && t.under_way());
        assert_eq!(later.trains[0].long, later.trains[0].length());
        let t = &g.trains[0];
        assert!((t.engine.front - nose).abs() > 10.0 && (origin(t) - at).abs() < 0.01, "{at} -> {}", origin(t));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_changed_route_takes_effect_on_the_way() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let pax = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        let plan = vec![StopPlan { cars: vec![pax], wait_full: false }; 2];
        for _ in 0..200 {
            g.step();
        }
        g.buy_train(0, 1, &[pax]).unwrap();
        while !(g.trains[0].stations[1] == 1 && g.trains[0].state == TrainState::Running && g.trains[0].dist > 1500.0) {
            g.step();
        }
        let head = |g: &Game| g.trains[0].pose(&g.net, g.trains[0].dist).0;
        let tail = |g: &Game| g.trains[0].pose(&g.net, g.trains[0].dist - g.trains[0].length()).0;
        let near = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1.0;
        // the same stops: only the consists change
        let at = head(&g);
        assert_eq!(g.set_route(0, &[0, 1], &plan).unwrap(), 0);
        assert!(near(at, head(&g)));
        assert_eq!(g.trains[0].stations[1], 1);
        // heading for the new first stop, which is never picked: back to the other one at once
        let engine = |g: &Game| g.trains[0].pose(&g.net, g.trains[0].dist - g.trains[0].engine.front).0;
        let (h, t, before) = (head(&g), tail(&g), engine(&g));
        let cars = g.trains[0].cars.len();
        assert_eq!(g.set_route(0, &[1, 0], &plan).unwrap(), 0);
        assert_eq!(g.trains[0].stations[1], 0);
        assert!(near(before, engine(&g)), "the engine turns on the spot");
        let apart = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
        assert!(apart(tail(&g), t) > 1.9 * apart(tail(&g), h), "its cars are on its other side");
        assert_eq!(g.trains[0].cars.len(), cars);
        assert!(crate::health::check(&g).is_empty());
        // and once more, close to the end of the line: there is no room for the cars beyond
        while g.trains[0].limit - g.trains[0].dist > 100.0 {
            g.step();
        }
        let (h, t) = (head(&g), tail(&g));
        assert_eq!(g.set_route(0, &[0, 1], &plan).unwrap(), 0);
        assert_eq!(g.trains[0].stations[1], 1);
        assert!(near(h, tail(&g)) && near(t, head(&g)), "the end is the head now");
        assert_eq!(g.set_route(0, &[1, 0], &plan).unwrap(), 0);
        for _ in 0..4000 {
            g.step();
        }
        assert!(g.trains[0].arrivals >= 2, "keeps serving its stops");
        // a line of its own elsewhere: the train is moved there with its cars, at half its price, and
        // is paid nothing for the cargo aboard until it reaches the next stop
        g.players[0].cash = 10_000_000;
        g.demo("Baltimore", "Washington").unwrap();
        let (a, b) = (g.net.stations.len() - 2, g.net.stations.len() - 1);
        assert!(g.net.route(1, a).is_none() && g.net.route(a, b).is_some());
        let (cost, cash, cars) = (g.transfer_cost(0, &[a, b]), g.players[0].cash, g.trains[0].cars.len());
        assert_eq!(cost, g.train_price(&g.trains[0].engine) / 2);
        let from = g.trains[0].stations[1];
        (g.trains[0].cars[0].amount, g.trains[0].cars[0].source) = (1.0, Some(from));
        assert_eq!(g.set_route(0, &[a, b], &plan).unwrap(), cost);
        assert_eq!((g.players[0].cash, g.trains[0].cars.len()), (cash - cost, cars));
        assert_eq!(g.trains[0].stations[1], a);
        let income = g.players[0].income;
        while g.trains[0].stations[1] == a {
            g.step();
            assert_eq!(g.players[0].income, income);
        }
        for _ in 0..4000 {
            g.step();
        }
        assert!(g.trains[0].arrivals > 1 && g.players[0].income > income);
    }

    /// A new engine and a route that has to be paid for at once: the question named half the old
    /// engine's price, and that is what goes. Trains, engines and transfers are bought into debt too.
    #[test]
    #[ignore = "needs the original game"]
    fn a_transfer_costs_what_was_asked() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.demo("Baltimore", "Washington").unwrap();
        g.players[0].cash = 0;
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.under_way());
        let far = [g.net.stations.len() - 2, g.net.stations.len() - 1];
        let plan = vec![StopPlan { cars: vec![], wait_full: false }; 2];
        g.calendar.year = 1950;
        let asked = g.transfer_cost(0, &far);
        assert_eq!(asked, g.train_price(&g.trains[0].engine) / 2);
        let e = g.engines_for_sale().into_iter().max_by_key(|&e| g.train_price(&g.world.engines[e])).unwrap();
        g.upgrade_train(0, e).unwrap();
        assert!(g.transfer_cost(0, &far) > asked);
        let cash = g.players[0].cash;
        assert!(cash < 0);
        assert_eq!(g.set_route_for(0, &far, &plan, Some(asked)).unwrap(), asked);
        assert_eq!((g.players[0].cash, g.trains[0].stops.as_slice()), (cash - asked, &far[..]));
    }

    /// Since 1.1: another route from the same first stop does not send off a train still loading there.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_at_its_first_stop_goes_on_loading() {
        let (mut g, far) = line_of_three();
        let pax = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        for _ in 0..200 {
            g.step();
        }
        g.buy_train(0, 1, &[pax, pax]).unwrap();
        while g.trains[0].cars.is_empty() {
            g.step();
        }
        assert!(g.trains[0].at_first_stop());
        let plan = vec![StopPlan { cars: vec![pax, pax], wait_full: false }; 2];
        let place = g.trains[0].pose(&g.net, g.trains[0].dist).0;
        assert_eq!(g.set_route(0, &[0, far], &plan).unwrap(), 0);
        let t = &g.trains[0];
        assert_eq!((t.leg, t.stations[1], t.serving.is_some()), (0, 0, true));
        let at = t.pose(&g.net, t.dist).0;
        assert!((at[0] - place[0]).hypot(at[1] - place[1]) < 0.01);
        while g.trains[0].leg == 0 {
            g.step();
        }
        let t = &g.trains[0];
        assert_eq!((t.stations, t.cars.len()), ([0, far], 2));
        assert!(t.cars.iter().any(|c| c.amount > 0.0), "loaded before it left");
        while g.trains[0].leg == 1 {
            g.step();
        }
        assert!(g.players[0].income > 0);
        assert!(crate::health::check(&g).is_empty());
    }

    /// One that has turned for its next loop, but not come in again yet, stands short of its stop. A
    /// new first stop near the end of the track has no room for that: it stands on the stop point.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_first_stop_never_puts_a_train_before_its_track() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let engine = World::load_us_east(&install).unwrap().engines[0].clone();
        let mut net = Network::default();
        let at = |x: f32| [x, 0.0, 0.0];
        let n: Vec<_> = (0..4).map(|k| net.add_node(at(k as f32 * 1000.0), 0.0)).collect();
        for k in 0..3 {
            net.add_piece(
                n[k],
                n[k + 1],
                crate::network::Curve::new(at(k as f32 * 1000.0), 0.0, at(k as f32 * 1000.0 + 1000.0), 0.0).unwrap(),
            );
        }
        for (piece, x) in [(0, 30.0), (2, 2_500.0)] {
            net.stations.push(crate::network::Station::new("", piece, Serves::City(0)));
            net.stations.last_mut().unwrap().moved = Some(at(x));
        }
        let mut t = Train::new(&net, engine.clone(), &[1, 0], &[], &[]).unwrap();
        t.set_at_first_stop(&net);
        t.dist -= 200.0;
        t.limit = t.dist;
        let new = Train::new(&net, engine, &[0, 1], &[], &[]).unwrap();
        let t = t.starts_over(&net, new);
        assert_eq!((t.route()[0], t.stations[1]), ((0, true), 0));
        assert_eq!((t.dist, t.limit), (net.stop_on_way(0, 0), net.stop_on_way(0, 0)));
    }

    /// Steps until `done` says so of the first train.
    fn steps_until(g: &mut Game, done: impl Fn(&Train) -> bool) -> usize {
        for steps in 0..20_000 {
            if done(&g.trains[0]) {
                return steps;
            }
            g.step();
        }
        panic!("still not: {:?}", g.trains[0]);
    }

    /// Since 1.1 a train whose loop has not set out yet begins a new route where that route does,
    /// for nothing; one still unloading at its loop's end leaves at once for another stop.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_route_begins_at_its_first_stop() {
        let (mut g, far) = line_of_three();
        let pax = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        let plan = vec![StopPlan { cars: vec![pax], wait_full: false }; 2];
        g.buy_train(0, 1, &[pax]).unwrap();
        steps_until(&mut g, |t| !t.cars.is_empty());
        assert_eq!(g.set_route(0, &[far, 1], &plan).unwrap(), 0);
        let t = &g.trains[0];
        assert_eq!((t.leg, t.stations[1], t.cars.len(), t.serving.is_some()), (0, far, 1, true));
        let (at, c) = (t.pose(&g.net, t.dist).0, g.net.station_centre(far));
        assert!((at[0] - c[0]).hypot(at[1] - c[1]) < 150.0, "{at:?} at {c:?}");
        steps_until(&mut g, |t| t.arrivals == 2);
        assert!(g.trains[0].loop_ends() && !g.trains[0].under_way());
        assert_eq!(g.set_route(0, &[far, 0], &plan).unwrap(), 0);
        let t = &g.trains[0];
        assert!(t.stations[1] == 0 && t.under_way() && t.diverted);
        assert!(crate::health::check(&g).is_empty());
    }

    /// Whether a train turns at its next stop is settled as it leaves the one before
    /// and stays so when its route is changed under way; it stops with the speed it came in with
    /// and only turning takes that away.
    #[test]
    #[ignore = "needs the original game"]
    fn a_stop_is_left_as_the_route_before_wanted() {
        let (mut g, far) = line_of_three();
        g.buy_train(0, 1, &[]).unwrap();
        let plan = |n: usize| vec![StopPlan::default(); n];
        g.set_route(0, &[0, 1, far], &plan(3)).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 1 && t.under_way());
        assert_eq!(g.trains[0].turns, Some(false));
        let mut other = Game {
            world: g.world.clone(),
            net: g.net.clone(),
            trains: g.trains.clone(),
            blocks: g.blocks.clone(),
            ..Game::new(g.world.clone())
        };
        steps_until(&mut g, |t| t.arrivals == 1);
        let t = &g.trains[0];
        let (at, face) = (t.pose(&g.net, t.dist).0, t.route()[t.route().len() - 1].1);
        assert!(t.speed > 0.0, "it keeps its speed");
        steps_until(&mut g, |t| t.stations[1] == far);
        assert!(g.trains[0].speed < 10.0, "and leaves from none");
        // the shorter route would have it turn here, the one it left with did not
        other.players[0].cash = 10_000_000;
        other.set_route(0, &[0, 1], &plan(2)).unwrap();
        assert_eq!((other.trains[0].stations[1], other.trains[0].turns), (1, Some(false)));
        steps_until(&mut other, |t| t.arrivals == 1);
        steps_until(&mut other, |t| t.stations[1] == 0 && t.under_way());
        let t = &other.trains[0];
        assert!(t.turns.is_some() && t.route()[0].1 != face, "it leaves the way it came");
        let now = t.pose(&other.net, t.dist).0;
        assert!((now[0] - at[0]).hypot(now[1] - at[1]) > 100.0, "its head is on the other side of the stop");
    }

    /// What a way leads on over past its platform is settled as the loop is planned:
    /// track laid there later counts from the next loop on.
    #[test]
    #[ignore = "needs the original game"]
    fn track_laid_past_a_platform_counts_from_the_next_loop() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 1 && t.under_way());
        let home = g.net.stations[0].piece;
        let end = [g.net.pieces[home].a, g.net.pieces[home].b].into_iter().find(|&n| g.net.nodes[n].pieces.len() == 1).unwrap();
        let (p, h) = (g.net.nodes[end].pos, g.net.nodes[end].out);
        let far = [p[0] + 1500.0 * h.cos(), p[1] + 1500.0 * h.sin(), p[2]];
        let beyond = g.net.add_node(far, h);
        let new = g.net.add_piece(end, beyond, crate::network::Curve::new(p, h, far, h).unwrap());
        g.blocks = g.net.blocks();
        for last in [home, new] {
            steps_until(&mut g, |t| t.stations[1] == 0 && t.under_way());
            assert_eq!(g.trains[0].route().last().unwrap().0, last);
            steps_until(&mut g, |t| t.stations[1] == 1 && t.under_way());
        }
        assert!(crate::health::check(&g).is_empty());
    }

    /// With more stops after the old ones a train goes on to the one ahead, by a way planned anew from
    /// the piece after the one under its engine to a platform that is free, and the new
    /// ones come after it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_route_grows_while_its_train_is_under_way() {
        let (mut g, far) = line_of_three();
        let plan = |n: usize| vec![StopPlan::default(); n];
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 1 && t.under_way());
        let mut other = g.trains[0].clone();
        assert_eq!(g.set_route(0, &[0, 1, far], &plan(3)).unwrap(), 0);
        let t = &g.trains[0];
        assert_eq!((t.leg, t.stations[1], t.diverted), (1, 1, false));
        assert_eq!(t.loop_plan.iter().map(|x| x.0).collect::<Vec<_>>(), [2, 0]);
        for stop in [far, 0, 1, far] {
            steps_until(&mut g, |t| t.stations[1] == stop && t.under_way());
        }
        assert!(crate::health::check(&g).is_empty());

        let mut net = Network::default();
        let at = |k: usize| [k as f32 * 1000.0, 0.0, 0.0];
        let n: Vec<_> = (0..5).map(|k| net.add_node(at(k), 0.0)).collect();
        for (a, bow) in [(0, 0.0), (1, 0.0), (2, 0.0), (3, 0.0), (3, 0.3)] {
            net.add_piece(n[a], n[a + 1], crate::network::Curve::new(at(a), bow, at(a + 1), -bow).unwrap());
        }
        net.stations.push(crate::network::Station::new("", 0, Serves::City(0)));
        net.stations.push(crate::network::Station { extra: vec![4], ..crate::network::Station::new("", 3, Serves::City(0)) });
        other.route_for_test(vec![(0, true), (1, true), (2, true), (3, true)], &net);
        other.dist = 500.0 + other.engine.front;
        for (taken, to) in [(vec![], 3), (vec![3], 4)] {
            let mut t = other.clone();
            assert!(t.go_on(&net, |p| !taken.contains(&p)));
            assert_eq!(t.route(), [0, 1, 2, to].map(|p| (p, true)), "{taken:?} taken");
        }
        assert!(!other.go_on(&net, |p| p < 3), "with both taken it is a changed route");
    }

    /// How far past the stop point of station `s`, on its way, train 0 stands.
    fn past_stop(g: &Game, s: usize) -> f32 {
        let (t, net) = (&g.trains[0], &g.net);
        let k = t.route().iter().position(|r| net.station_tracks(s).contains(&r.0)).unwrap();
        let (p, on) = t.route()[k];
        let (at, long) = (net.stop_on_way(s, p), net.pieces[p].curve.length);
        t.dist - t.route()[..k].iter().map(|r| net.pieces[r.0].curve.length).sum::<f32>() - if on { at } else { long - at }
    }

    /// A long train that the end of the track held back at its stop goes on to its place, before it
    /// drops another car, once a new route leads on from there.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_at_a_stop_goes_to_its_place_when_the_track_leads_on() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0; 8]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 1 && t.serving.is_some());
        let (held, half) = (past_stop(&g, 1), g.trains[0].length() * 0.5);
        assert!(held < half - 20.0, "{held} of {half}");
        let far = on_to_a_third(&mut g);
        assert_eq!(g.set_route(0, &[0, 1, far, 1], &vec![StopPlan::default(); 4]).unwrap(), 0);
        assert_eq!(past_stop(&g, 1), held);
        let cars = g.trains[0].cars.len();
        steps_until(&mut g, |t| t.first_move == 0.0 && t.dist == t.limit);
        let (now, t) = (past_stop(&g, 1), &g.trains[0]);
        assert!(now > held + 20.0 && t.cars.len() == cars && t.stations[1] == 1, "{now} {held}, {} cars", t.cars.len());
        steps_until(&mut g, |t| t.cars.is_empty());
        assert_eq!(past_stop(&g, 1), now, "it stays there however long it is");
        for stop in [far, 1, 0, 1, far] {
            steps_until(&mut g, |t| t.stations[1] == stop && t.under_way());
        }
        assert!(crate::health::check(&g).is_empty());
    }

    /// A train just bought is on the list of no block until it first moves, or until its
    /// railroad's lists are made anew.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_train_takes_no_block_until_it_moves() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let busy = |g: &Game| g.busy_blocks().contains(&true);
        g.buy_train(0, 1, &[0]).unwrap();
        let (at, mut steps) = (g.trains[0].dist, 0);
        while g.trains[0].dist == at && g.trains[0].cars.is_empty() {
            assert!(!busy(&g));
            g.step();
            steps += 1;
        }
        assert!(busy(&g) && steps > 3, "{steps}");
        g.trains.clear();
        g.buy_train(0, 1, &[0]).unwrap();
        // (its way comes with its first step)
        g.list_anew(0);
        assert!(!busy(&g));
        g.step();
        assert!(!busy(&g));
        let p = g.net.stations[1].piece;
        g.place_signal(p, 300.0).unwrap();
        assert!(busy(&g));
    }

    /// A train served at its stop stands there as it came in until its next step. Turned a step
    /// early it would stand on other blocks and hold up its neighbours.
    #[test]
    #[ignore = "needs the original game"]
    fn a_served_train_turns_only_in_its_next_step() {
        let (mut g, _) = line_of_three();
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.leg == 1 && t.serving.is_some());
        let (way, at) = (g.trains[0].route().to_vec(), g.trains[0].dist);
        steps_until(&mut g, |t| t.leaves);
        let t = &g.trains[0];
        assert_eq!((t.leg, t.route(), t.dist, t.serving.is_some(), t.moved), (1, &way[..], at, true, 0.0));
        g.step();
        let t = &g.trains[0];
        assert_eq!((t.leg, t.serving, t.leaves, t.under_way(), t.moved > 0.0), (0, None, false, true, true));
    }

    /// Stops added just as a train is let go from the last one it had come before the way back
    /// to the first: only the next step carries that out.
    #[test]
    #[ignore = "needs the original game"]
    fn new_stops_come_first_as_a_train_leaves_its_last() {
        let (mut g, far) = line_of_three();
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.leg == 1 && t.leaves);
        let stood = past_stop(&g, 1);
        assert_eq!(g.set_route(0, &[0, 1, far, 1], &vec![StopPlan::default(); 4]).unwrap(), 0);
        let t = &g.trains[0];
        assert_eq!((t.leg, t.stations, t.waiting.is_none()), (1, [0, 1], true));
        assert!((past_stop(&g, 1) - stood).abs() < 0.1, "{} {stood}", past_stop(&g, 1));
        for stop in [far, 1, 0, 1, far] {
            steps_until(&mut g, |t| t.stations[1] == stop && t.under_way());
        }
        assert!(crate::health::check(&g).is_empty());
    }

    /// Stops added while a train stands at a later stop, turned round to go on, make its plan one longer, until
    /// the next loop. On its way they do not.
    #[test]
    #[ignore = "needs the original game"]
    fn a_plan_made_at_a_stop_is_one_longer() {
        let plan = vec![StopPlan::default(); 4];
        let (mut g, far) = line_of_three();
        g.buy_train(0, 1, &[]).unwrap();
        assert_eq!(g.trains[0].round(), [0, 1, 0]);
        steps_until(&mut g, |t| t.leg == 1 && t.under_way());
        g.set_route(0, &[0, 1, far, 1], &plan).unwrap();
        assert_eq!(g.trains[0].round(), [0, 1, far, 1, 0]);
        let (mut g, far) = line_of_three();
        g.buy_train(0, 1, &[0]).unwrap();
        steps_until(&mut g, |t| t.leg == 1 && t.turned);
        g.set_route(0, &[0, 1, far, 1], &plan).unwrap();
        assert_eq!(g.trains[0].round(), [0, 1, far, 1, 0, 1]);
        steps_until(&mut g, |t| t.leg == 0 && t.under_way());
        assert_eq!(g.trains[0].round(), [0, 1, far, 1, 0, 1]);
        steps_until(&mut g, |t| t.begun);
        assert_eq!(g.trains[0].round(), [0, 1, far, 1, 0]);
    }

    /// Stops added while a train is on its way back to its first one wait for the next loop. The player sees
    /// them at once.
    #[test]
    #[ignore = "needs the original game"]
    fn new_stops_wait_while_a_train_returns_to_its_first() {
        let (mut g, far) = line_of_three();
        let plan = |n: usize| vec![StopPlan::default(); n];
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 0 && t.under_way());
        let way = g.trains[0].route().to_vec();
        assert_eq!(g.set_route(0, &[0, 1, far], &plan(3)).unwrap(), 0);
        let t = &g.trains[0];
        assert_eq!((&t.stops[..], t.ordered().0, t.route()), (&[0, 1][..], &[0, 1, far][..], &way[..]));
        // given back its old stops nothing waits any more
        assert_eq!(g.set_route(0, &[0, 1], &plan(2)).unwrap(), 0);
        assert!(g.trains[0].waiting.is_none());
        assert_eq!(g.set_route(0, &[0, 1, far], &plan(3)).unwrap(), 0);
        steps_until(&mut g, |t| t.waiting.is_none());
        let t = &g.trains[0];
        assert!(t.stops == [0, 1, far] && t.plan.len() == 3 && t.begun && t.arrivals == 2);
        for stop in [1, far, 0, 1] {
            steps_until(&mut g, |t| t.stations[1] == stop && t.under_way());
        }
        assert!(crate::health::check(&g).is_empty());
    }

    /// Sent back to the platform it is just leaving a train runs the way that was laid, and never twice over
    /// the same piece.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_on_the_platform_of_its_new_stop_runs_as_it_was_laid() {
        let (mut g, _) = line_of_three();
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 1 && t.under_way());
        let home = g.net.stations[0].piece;
        g.set_route(0, &[1, 0], &vec![StopPlan::default(); 2]).unwrap();
        let t = &g.trains[0];
        assert_eq!(t.stations[1], 0);
        assert!(t.route().contains(&(home, true)), "{:?}", t.route());
        assert!(t.route().windows(2).all(|r| r[0].0 != r[1].0));
        assert!(crate::health::check(&g).is_empty());
        // (the stop point lay behind it: it is back at its place there, and arrives with the next step)
        let (on, s) = t.locate(&g.net, t.dist);
        assert_eq!((on, t.dist), (home, t.limit));
        assert!((s - g.net.stop_on_way(0, home) - t.length() * 0.5).abs() < 60.0, "at {s}");
        g.step();
        assert_eq!(g.trains[0].arrivals, 1);
    }

    /// One that plans its way (ours) turns on the spot instead and runs back to the stop.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_with_a_plan_turns_to_the_stop_it_has_passed() {
        let _smart = crate::ways::Smart::on();
        let (mut g, _) = line_of_three();
        g.buy_train(0, 1, &[]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == 1 && t.under_way());
        (0..12).for_each(|_| g.step());
        let engine = |g: &Game| g.trains[0].pose(&g.net, g.trains[0].dist - g.trains[0].engine.front).0;
        let was = engine(&g);
        g.set_route(0, &[1, 0], &vec![StopPlan::default(); 2]).unwrap();
        let (now, t) = (engine(&g), &g.trains[0]);
        assert!((now[0] - was[0]).hypot(now[1] - was[1]) < 5.0, "from {was:?} to {now:?}");
        assert!(t.stations[1] == 0 && t.limit > t.dist, "{} of {}", t.dist, t.limit);
        assert!(crate::health::check(&g).is_empty());
        steps_until(&mut g, |t| t.arrivals == 1);
        assert!(crate::health::check(&g).is_empty());
    }

    /// At the end of its loop a train is only unloaded. The next loop then begins, and it takes on
    /// cargo once the way to the second stop is free, or after 151 world ticks.
    #[test]
    #[ignore = "needs the original game"]
    fn a_loop_begins_when_the_way_is_free() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        g.buy_train(0, 1, &[pass]).unwrap();
        steps_until(&mut g, |t| t.arrivals == 2);
        // the next block begins 40 behind it, where it will go, and another train stands in there
        let (t, long) = (&g.trains[0], |p: usize| g.net.pieces[p].curve.length);
        let mut at = t.dist - t.length() - 40.0;
        let &(p, fwd) = t
            .route()
            .iter()
            .find(|r| {
                at -= long(r.0);
                at < 0.0
            })
            .unwrap();
        let s = if fwd { long(p) + at } else { -at };
        g.place_signal(p, s).unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        let (ahead, other) = (g.trains[0].length() + 240.0, &mut g.trains[1]);
        (other.dist, other.serving, other.state) = (other.dist + ahead, None, TrainState::Stopped(u32::MAX));
        other.unlisted = false;
        steps_until(&mut g, |t| t.begun && t.state == TrainState::Running);
        let t = &g.trains[0];
        assert!(t.cars.iter().all(|c| c.amount == 0.0) && t.dist >= t.block_limit && !t.under_way(), "unloaded, waits: {t:?}");
        let waits = steps_until(&mut g, |t| t.serving.is_some());
        assert!((150..160).contains(&waits) && !g.trains[0].strict, "{waits}: {:?}", g.trains[0]);
        assert_eq!(g.trains[0].arrivals, 2, "no second arrival");
    }

    /// Track taken away behind a train leaves its way alone (since 1.1), here the longer branch.
    #[test]
    #[ignore = "needs the original game"]
    fn track_gone_behind_a_train_changes_nothing() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        let mut net = Network::default();
        let at = |k: usize| [k as f32 * 1000.0, 0.0, 0.0];
        let n: Vec<_> = (0..6).map(|k| net.add_node(at(k), 0.0)).collect();
        for (a, bow) in [(0, 0.0), (1, 0.0), (2, 0.0), (3, 0.0), (3, 0.3), (4, 0.0)] {
            net.add_piece(n[a], n[a + 1], crate::network::Curve::new(at(a), bow, at(a + 1), -bow).unwrap());
        }
        for piece in [0, 5] {
            net.stations.push(crate::network::Station::new("", piece, Serves::City(0)));
        }
        let mut t = g.trains[0].clone();
        t.route_for_test(vec![(0, true), (1, true), (2, true), (4, true), (5, true)], &net);
        t.dist = 2001.0 + t.length();
        let moved = net.remove_piece(1);
        assert!(t.after_removal(&net, 1, moved, |_| true));
        assert_eq!(t.route(), [(2, true), (4, true), (1, true)]);
    }

    /// The last cars of a train that has turned may stand behind the platform its way starts on.
    #[test]
    #[ignore = "needs the original game"]
    fn track_under_the_last_cars_stays() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        let mut net = Network::default();
        let at = |k: usize| [k as f32 * 1000.0, 0.0, 0.0];
        let n: Vec<_> = (0..6).map(|k| net.add_node(at(k), if k == 0 { std::f32::consts::PI } else { 0.0 })).collect();
        for k in 0..5 {
            net.add_piece(n[k], n[k + 1], crate::network::Curve::new(at(k), 0.0, at(k + 1), 0.0).unwrap());
        }
        for piece in [2, 4] {
            net.stations.push(crate::network::Station::new("", piece, Serves::City(0)));
        }
        g.trains[0].route_for_test(vec![(2, true), (3, true), (4, true)], &net);
        (g.blocks, g.net) = (net.blocks(), net);
        g.trains[0].dist = g.trains[0].length() - 50.0;
        assert_eq!(g.delete_track(1).unwrap_err().to_string(), "A train is on this track");
        assert!(!g.trains[0].hangs_over(&g.net, 0), "farther back than its last car");
        g.trains[0].dist += 100.0;
        assert!(g.delete_track(1).is_ok());
    }

    /// An engine longer than all the track there is stands with its middle on the stop, its ends
    /// past those of the track, and that is no fault.
    #[test]
    #[ignore = "needs the original game"]
    fn an_engine_may_be_longer_than_its_track() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        let mut net = Network::default();
        let at = |x: f32| [x, 0.0, 0.0];
        let n = [(0.0, std::f32::consts::PI), (80.0, 0.0), (200.0, 0.0)].map(|(x, out)| net.add_node(at(x), out));
        for (k, x) in [(0, [0.0, 80.0]), (1, [80.0, 200.0])] {
            net.add_piece(n[k], n[k + 1], crate::network::Curve::new(at(x[0]), 0.0, at(x[1]), 0.0).unwrap());
            net.stations.push(crate::network::Station::new("", k, Serves::City(k)));
        }
        let engine = g.world.engines.iter().max_by(|a, b| a.front.total_cmp(&b.front)).unwrap().clone();
        assert!(engine.loco_len > 200.0);
        let mut t = Train::new(&net, engine, &[0, 1], &[], &[]).unwrap();
        t.set_at_first_stop(&net);
        let place = |d: f32| t.locate_past(&net, d).map(|(p, s)| net.pieces[p].curve.point_past(s)[0]).unwrap();
        for x in [-90.0, 0.0, 40.0, 80.0, 130.0, 200.0, 290.0] {
            assert!((place(x) - x).abs() < 0.1, "{x} -> {}", place(x));
        }
        let stop = net.pieces[0].curve.point_at(net.stop_on_way(0, 0))[0];
        assert!((place(t.dist - t.engine.front) - stop).abs() < 0.1 && t.dist > t.total());
        (g.blocks, g.net) = (net.blocks(), net);
        g.trains.push(t);
        for _ in 0..2000 {
            let off = crate::health::check(&g).into_iter().find(|p| p.what.contains("off its route"));
            assert!(off.is_none(), "tick {}: {}", g.ticks, off.unwrap().what);
            g.step();
        }
        assert!(g.trains[0].arrivals > 2);
    }

    /// Coming in at the end of its loop a train holds all the track of it until the next is planned.
    #[test]
    #[ignore = "needs the original game"]
    fn track_of_a_loop_stays_while_a_train_ends_it() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        let line: Vec<_> = (0..g.net.pieces.len()).filter(|&q| !g.net.is_station_piece(q)).collect();
        let p = *line.iter().max_by(|&&a, &&b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length)).unwrap();
        // another track beside it, so that there is a way without it
        let (a, b, curve) = (g.net.pieces[p].a, g.net.pieces[p].b, g.net.pieces[p].curve.clone());
        let other = g.net.add_piece(a, b, curve);
        g.blocks = g.net.blocks();
        let mut refused = 0;
        loop {
            g.step();
            assert!(g.ticks < 20_000);
            let t = &g.trains[0];
            if t.leg != 0 || t.arrivals < 2 && !t.ends_loop_over(&g.net, p) && !t.ends_loop_over(&g.net, other) {
                continue;
            }
            let used = if t.ran.contains(&p) { p } else { other };
            assert!(t.ran.contains(&used));
            if t.pieces_between(t.dist - t.length(), t.dist).any(|x| x.0 == used) {
                continue;
            }
            if t.begun {
                break g.delete_track(used).map(|_| ()).unwrap();
            }
            assert_eq!(g.delete_track(used).unwrap_err().to_string(), "Can't delete this piece of track.");
            refused += 1;
        }
        assert!(refused > 0);
    }

    /// With track ahead of it gone a train goes to the nearest free platform, or with none of them
    /// free to the nearest; the piece after the one it is on stays on its way.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_way_leads_to_a_free_platform() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        let mut net = Network::default();
        let at = |k: usize| [k as f32 * 1000.0, 0.0, 0.0];
        let n: Vec<_> = (0..5).map(|k| net.add_node(at(k), 0.0)).collect();
        for (a, bow) in [(0, 0.0), (1, 0.0), (2, 0.0), (2, 0.3), (3, 0.0), (3, 0.3), (3, -0.4)] {
            net.add_piece(n[a], n[a + 1], crate::network::Curve::new(at(a), bow, at(a + 1), -bow).unwrap());
        }
        let extra = vec![5, 6];
        net.stations.push(crate::network::Station::new("", 0, Serves::City(0)));
        net.stations.push(crate::network::Station { extra, ..crate::network::Station::new("", 4, Serves::City(0)) });
        let mut t = g.trains[0].clone();
        t.route_for_test(vec![(0, true), (1, true), (2, true), (4, true)], &net);
        t.dist = 500.0 + t.engine.front;
        let moved = net.remove_piece(2);
        assert_eq!(moved, 6);
        for (taken, to) in [(vec![], 4), (vec![4], 5), (vec![4, 5], 2), (vec![2, 4, 5], 4)] {
            let mut t = t.clone();
            assert!(t.after_removal(&net, 2, moved, |p| !taken.contains(&p)));
            assert_eq!(t.route(), [0, 1, 3, to].map(|p| (p, true)), "{taken:?} taken");
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn free_parallel_track_joins_another_mid_piece() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = signalled_line(World::load_us_east(&install).unwrap());
        let p = (0..g.net.pieces.len())
            .filter(|&p| !g.net.is_station_piece(p))
            .max_by(|&a, &b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length))
            .unwrap();
        let c = g.net.pieces[p].curve.clone();
        assert!(c.length > 600.0, "longest piece {}", c.length);
        // a parallel track 150 units to the side over the first third of the piece
        let side = |s: f32| {
            let t = c.t_at(s);
            let (q, h) = (c.point(t), c.heading(t));
            [q[0] - h.sin() * 150.0, q[1] + h.cos() * 150.0]
        };
        let pieces = g.net.pieces.len();
        let end = g.build_track_free(side(50.0), Target::Point(side(c.length * 0.3))).unwrap();
        assert_eq!(g.net.pieces.len(), pieces + 1);
        assert!(g.net.is_open(end));
        // then onto the middle of the original piece: split into a Y junction
        let s = c.length * 0.9;
        let j = g.build_track(end, Target::Piece(p, s)).unwrap();
        assert_eq!(g.net.nodes[j].pieces.len(), 3, "junction node has trunk + 2 branches");
        let joined = g.net.nodes[j].pieces[2];
        let a = g.net.away(joined, j);
        let along = g.net.nodes[j].pieces[..2].iter().any(|&q| crate::network::turn(g.net.away(q, j), a) < 0.05);
        assert!(along, "the new track arrives tangent to the piece");
        // a train route from the parallel track's free start reaches the stations' line
        assert!(g.net.route(0, 1).is_some());
    }

    /// A rival's train whose route changes at a stop leaves it empty in the original, as nobody makes
    /// its list of cars for the new route; a smarter rival makes one.
    #[test]
    #[ignore = "needs the original game"]
    fn a_smarter_rival_loads_at_the_stop_where_its_route_changes() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let listed = |smart: bool| {
            let _smart = smart.then(crate::ways::Smart::on);
            let mut g = Game::new(World::load_us_east(&install).unwrap());
            g.add_ai(1);
            g.actor = 1;
            g.players[1].cash = 5_000_000;
            g.demo("Wilmington", "Dover").unwrap();
            let cars = g.default_consist(0, 1);
            let i = g.buy_train(0, 1, &cars).unwrap();
            while g.trains[i].serving.is_none() || g.trains[i].leg != 1 {
                g.step();
            }
            for _ in 0..4 {
                g.step();
            }
            g.producers.iter_mut().flat_map(|p| &mut p.recipes).filter(|r| r.output.is_some()).for_each(|r| r.stock_out = 2.0);
            g.actor = 1;
            g.set_route(i, &[1, 0, 1, 0], &vec![super::StopPlan::default(); 4]).unwrap();
            g.step();
            g.trains[i].plan[2].cars.len()
        };
        assert_eq!(listed(false), 0);
        assert!(listed(true) > 0);
    }

    /// A new route that calls at the stop where a train stands does not send it in again: it goes on
    /// unloading and leaves for the stop after that.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_at_a_stop_goes_on_with_its_work_when_its_route_changes() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.players[0].cash = 5_000_000;
        let cars = g.default_consist(0, 1);
        assert!(cars.len() > 1);
        let i = g.buy_train(0, 1, &cars).unwrap();
        while g.trains[i].serving.is_none() || g.trains[i].leg != 1 {
            g.step();
        }
        // a car or two are done
        for _ in 0..4 {
            g.step();
        }
        let at = |g: &Game| {
            let t = &g.trains[i];
            (t.arrivals, t.serving, t.state, t.speed, t.cars.len())
        };
        let was = at(&g);
        assert!(was.1.is_some() && !g.trains[i].leaves);
        let plan = vec![super::StopPlan { cars: cars.clone(), ..Default::default() }; 4];
        assert_eq!(g.set_route(i, &[1, 0, 1, 0], &plan).unwrap(), 0);
        assert_eq!((at(&g), g.trains[i].leg), (was, 2));
        while g.trains[i].leg == 2 {
            assert_eq!(g.trains[i].arrivals, was.0);
            g.step();
        }
        assert_eq!(g.trains[i].leg, 3);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn consist_changes_per_stop_and_waits_for_full_load() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let good = |n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        let (pass, mail) = (good("Passengers"), good("Mail"));
        let plan = vec![StopPlan { cars: vec![pass, mail], wait_full: false }, StopPlan { cars: vec![pass, pass], wait_full: true }];
        let e = *g.engines_for_sale().last().unwrap();
        let t = g.buy_train_plan(e, &[0, 1], &plan).unwrap();
        assert!(g.trains[t].cars.is_empty(), "the engine is bought alone");
        // run until the first arrival at Dover: the mail car is swapped for a passenger car
        let mut steps = 0;
        while g.trains[t].arrivals == 0 {
            g.step();
            steps += 1;
            assert!(steps < 5000, "never arrived");
        }
        let goods = |g: &Game| g.trains[t].cars.iter().map(|c| c.good).collect::<Vec<_>>();
        assert_eq!(goods(&g), vec![pass, mail], "cars change one by one, after the arrival");
        // with Dover's passenger stock emptied the train holds until both cars are full
        g.producers.iter_mut().flat_map(|p| &mut p.recipes).for_each(|r| r.stock_out = 0.0);
        for _ in 0..40 {
            g.step();
        }
        assert_eq!(goods(&g), vec![pass, pass]);
        let (at, mut held) = (g.trains[t].stations[1], 0);
        while g.trains[t].stations[1] == at {
            g.step();
            held += 1;
            assert!(held < 4000, "never left");
        }
        assert!(held > 100, "held for {held} ticks only");
        eprintln!("held at Dover {held} ticks, cars {:?}", g.trains[t].cars.iter().map(|c| c.amount).collect::<Vec<_>>());
        assert!(g.trains[t].cars.iter().all(|c| c.amount >= 1.0), "left before full");
    }

    /// A second platform beside a terminus: a dead-end track 150 to the side from past the
    /// station's open end, joining the line 450 out on the other side.
    pub(crate) fn add_siding(g: &mut Game, s: usize) -> Result<()> {
        siding(g, s, true)
    }

    /// The same laid as double track, which joins the station, or as ordinary track.
    fn siding(g: &mut Game, s: usize, double: bool) -> Result<()> {
        let sp = g.net.stations[s].piece;
        let c = g.net.pieces[sp].curve.clone();
        let (m, h) = (c.point(0.5), c.heading(0.5));
        let (a, b) = (g.net.pieces[sp].a, g.net.pieces[sp].b);
        let (line, sign) = if g.net.nodes[b].pieces.len() > 1 { (b, -1.0) } else { (a, 1.0) };
        let beside = [m[0] - h.sin() * 150.0 + h.cos() * 300.0 * sign, m[1] + h.cos() * 150.0 + h.sin() * 300.0 * sign];
        let q = *g.net.nodes[line].pieces.iter().find(|&&q| q != sp).ok_or_else(|| anyhow::anyhow!("terminus has no line"))?;
        let len = g.net.pieces[q].curve.length;
        let at = 450f32.min(len - 70.0);
        let to = Target::Piece(q, if g.net.pieces[q].a == line { at } else { len - at });
        if double {
            g.build_free(to, None, true, |g, to| g.quote_free(beside, to))?;
            g.drop_station_signals();
        } else {
            g.build_track_free(beside, to)?;
        }
        Ok(())
    }

    /// Ordinary track beside a station is no platform of it, double track is; with F10 both are.
    #[test]
    #[ignore = "needs the original game"]
    fn only_double_track_joins_a_station_it_passes() {
        let world = World::load_us_east(&install_dir()).unwrap();
        for (double, ours) in [(false, false), (true, false), (false, true)] {
            crate::network::set_shaping(ours);
            let mut g = Game::new(world.clone());
            g.players[0].cash = 10_000_000;
            g.demo("Wilmington", "Dover").unwrap();
            siding(&mut g, 1, double).unwrap();
            assert_eq!(g.net.stations[1].extra.len(), (double || ours) as usize, "double {double}, F10 {ours}");
        }
        crate::network::set_shaping(false);
    }

    /// A changed route goes past a platform of the second stop that another train stands at, as a new
    /// train's first way does.
    #[test]
    #[ignore = "needs the original game"]
    fn a_changed_route_leads_to_a_free_platform() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        add_siding(&mut g, 1).unwrap();
        let e = *g.engines_for_sale().last().unwrap();
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        // the first one stands at Dover's own platform for a full load
        let hold = [StopPlan::default(), StopPlan { cars: vec![pass; 3], wait_full: true }];
        g.buy_train_plan(e, &[0, 1], &hold).unwrap();
        while !(g.trains[0].stations[1] == 1 && g.trains[0].arrived) {
            g.step();
        }
        let held = g.trains[0].platform(&g.net);
        // the other one is on the way from Dover when its two stops change places
        g.buy_train(1, 0, &[pass]).unwrap();
        while g.trains[1].leg != 0 || g.trains[1].at_first_stop() {
            g.step();
        }
        let free = g.net.station_tracks(1).into_iter().find(|&p| p != held).unwrap();
        let t = g.rerouted(1, &[0, 1]).unwrap();
        assert_eq!((t.leg, t.platform(&g.net)), (1, free));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn two_track_station_takes_two_trains_at_once() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        add_siding(&mut g, 1).unwrap();
        assert_eq!(g.net.stations[1].extra.len(), 1, "the siding is Dover's second platform");
        let siding = g.net.stations[1].extra[0];
        let r = g.net.whole_loop_past(&[0, 1], &[g.net.stations[1].piece]).unwrap();
        assert_eq!(r[0].last().unwrap().0, siding, "busy main platform → the siding");
        // two trains on the line: at some point both stand at Dover, one per platform
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        // the first waits at Dover for a full load, holding a platform
        let e = *g.engines_for_sale().last().unwrap();
        let hold = vec![StopPlan { cars: vec![pass; 3], wait_full: false }, StopPlan { cars: vec![pass; 3], wait_full: true }];
        g.buy_train_plan(e, &[0, 1], &hold).unwrap();
        for _ in 0..30 {
            g.step();
        }
        g.buy_train(0, 1, &[pass]).unwrap();
        let mut both = false;
        for _ in 0..3000 {
            g.step();
            let at: Vec<_> = g.trains.iter().filter(|t| t.stations[1] == 1 && t.dist >= t.limit).map(|t| t.platform(&g.net)).collect();
            if at.len() == 2 && at[0] != at[1] {
                both = true;
                break;
            }
        }
        assert!(both, "trains never shared Dover");
    }

    /// At Dover, with a train between it and Wilmington whose list for it is `goods`, waiting there for
    /// a full load of each.
    fn waits_at_dover(install: &std::path::Path, goods: &[&str]) -> (Game, Vec<usize>) {
        let mut g = Game::new(World::load_us_east(install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let cars: Vec<usize> = goods.iter().map(|n| g.world.goods.iter().position(|x| x.name == *n).unwrap()).collect();
        let e = *g.engines_for_sale().last().unwrap();
        g.buy_train_plan(
            e,
            &[0, 1],
            &[StopPlan { cars: cars.clone(), wait_full: false }, StopPlan { cars: cars.clone(), wait_full: true }],
        )
        .unwrap();
        (g, cars)
    }

    /// `much` of each of the `goods` waits at station 1.
    fn stock_at_dover(g: &mut Game, goods: &[usize], much: &[f32]) {
        for (&good, &much) in goods.iter().zip(much) {
            let mut left = much;
            for p in g.station_producers(1) {
                for r in g.producers[p].recipes.iter_mut().filter(|r| r.output == Some(good)) {
                    r.stock_out = std::mem::take(&mut left);
                }
            }
        }
    }

    /// Whether a car waits for a full load is settled as it joins the queue: one there
    /// goes on waiting when the train's orders change.
    #[test]
    #[ignore = "needs the original game"]
    fn a_car_in_line_for_a_full_load_waits_on_after_new_orders() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let (mut g, goods) = waits_at_dover(&install, &["Passengers"]);
        assert!((0..8000).any(|_| {
            stock_at_dover(&mut g, &goods, &[0.5]);
            g.step();
            !g.trains[0].queued.is_empty() && g.trains[0].stations[1] == 1
        }));
        let (i, full) = (g.trains[0].queued[0].car, g.trains[0].queued[0].full);
        assert_eq!((full, g.trains[0].cars[i].amount), (true, 0.0));
        g.set_route(0, &[0, 1], &vec![StopPlan { cars: goods.clone(), wait_full: false }; 2]).unwrap();
        for _ in 0..40 {
            stock_at_dover(&mut g, &goods, &[0.5]);
            g.step();
            assert_eq!((g.trains[0].stations[1], g.trains[0].cars[i].amount), (1, 0.0), "it was filled with what there is");
        }
        stock_at_dover(&mut g, &goods, &[2.0]);
        assert!((0..20).any(|_| {
            g.step();
            g.trains[0].cars[i].amount == 1.0
        }));
        // a car that comes in line later goes by the new orders
        assert!((0..8000).any(|_| {
            stock_at_dover(&mut g, &goods, &[0.5]);
            g.step();
            g.trains[0].stations[1] == 1 && g.trains[0].cars.iter().any(|c| c.amount > 0.0 && c.amount < 1.0)
        }));
    }

    /// Several cars of one train wait in the queue at once: the first of which there is
    /// a full load is loaded, whichever came first.
    #[test]
    #[ignore = "needs the original game"]
    fn a_car_does_not_wait_for_the_one_before_it() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let (mut g, goods) = waits_at_dover(&install, &["Mail", "Passengers"]);
        // nobody at Dover writes letters until the people are in line
        let post = |g: &mut Game, from: Option<usize>, to: Option<usize>| {
            for p in g.station_producers(1) {
                g.producers[p].recipes.iter_mut().filter(|r| r.output == from && r.input.is_none()).for_each(|r| r.output = to);
            }
        };
        post(&mut g, Some(goods[0]), None);
        assert!((0..8000).any(|_| {
            stock_at_dover(&mut g, &goods, &[0.0, 0.5]);
            g.step();
            !g.trains[0].queued.is_empty() && g.trains[0].stations[1] == 1
        }));
        let line = |g: &Game| g.trains[0].queued.iter().map(|q| g.trains[0].cars[q.car].good).collect::<Vec<_>>();
        let amounts = |g: &Game| goods.iter().map(|&x| g.trains[0].cars.iter().find(|c| c.good == x).unwrap().amount).collect::<Vec<_>>();
        assert_eq!((line(&g), amounts(&g)), (vec![goods[1]], vec![0.0, 0.0]));
        post(&mut g, None, Some(goods[0]));
        assert!((0..20).any(|_| {
            stock_at_dover(&mut g, &goods, &[0.5, 0.5]);
            g.step();
            line(&g) == [goods[1], goods[0]]
        }));
        assert!((0..20).any(|_| {
            stock_at_dover(&mut g, &goods, &[2.0, 0.5]);
            g.step();
            amounts(&g)[0] == 1.0
        }));
        assert_eq!((amounts(&g)[1], line(&g), g.trains[0].stations[1]), (0.0, vec![goods[1]], 1));
        assert!((0..20).any(|_| {
            stock_at_dover(&mut g, &goods, &[2.0, 2.0]);
            g.step();
            amounts(&g) == [1.0, 1.0]
        }));
    }

    /// Another engine right as a train comes in moves the place where it halts: it has not arrived
    /// until it gets there, and does no work before.
    #[test]
    #[ignore = "needs the original game"]
    fn an_engine_changed_as_a_train_comes_in_sends_it_on_to_its_place() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.players[0].cash = 5_000_000;
        let cars = g.default_consist(0, 1);
        g.buy_train(0, 1, &cars).unwrap();
        // a new one stands at its first stop and has arrived nowhere yet
        let same = g.world.engines.iter().position(|e| e.name == g.trains[0].engine.name).unwrap();
        for e in g.engines_for_sale().into_iter().chain([same]) {
            g.upgrade_train(0, e).unwrap();
            assert_eq!(g.trains[0].arrivals, 0);
        }
        while !(g.trains[0].leg == 1 && g.trains[0].arrived) {
            g.step();
        }
        let (at, was) = (g.trains[0].dist, g.trains[0].arrivals);
        for e in g.engines_for_sale() {
            if g.trains[0].arrived {
                g.upgrade_train(0, e).unwrap();
            }
        }
        let t = &g.trains[0];
        assert!(!t.arrived && t.serving.is_none() && t.state == TrainState::Running && t.arrivals == was - 1);
        let to = t.limit;
        assert!((to - at).abs() > 1.0);
        while !g.trains[0].arrived {
            assert!(g.trains[0].serving.is_none());
            g.step();
        }
        assert_eq!((g.trains[0].dist, g.trains[0].arrivals), (to, was));
        assert!((0..40).any(|_| {
            g.step();
            g.trains[0].turned
        }));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_train_takes_the_other_platform_when_its_own_is_removed() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        add_siding(&mut g, 1).unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        let left = (0..1000).any(|_| {
            g.step();
            g.trains[0].stations[1] == 1 && g.trains[0].speed > 1.0
        });
        assert!(left, "it never set out");
        let to = g.trains[0].platform(&g.net);
        assert!(g.net.station_tracks(1).contains(&to));
        g.delete_track(to).unwrap();
        assert_eq!(g.net.station_tracks(1), [g.trains[0].platform(&g.net)]);
        let before = g.trains[0].arrivals;
        assert!((0..8000).any(|_| {
            g.step();
            g.trains[0].arrivals > before
        }));
    }

    #[test]
    #[ignore = "needs the original game with patch 1.1"]
    fn difficulty_scales_costs_cash_and_earnings() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let names: Vec<String> = World::load_us_east(&install).unwrap().difficulties.iter().map(|d| d.name.clone()).collect();
        assert_eq!(names.len(), 6, "{names:?}");
        let run = |d: usize| {
            let mut g = Game::new(World::load_us_east(&install).unwrap());
            g.set_difficulty(d);
            g.add_ai(1);
            let cash = (g.players[0].cash, g.players[1].cash, g.companies[0].held[0]);
            g.players[0].cash = 10_000_000;
            g.demo("Wilmington", "Dover").unwrap();
            let track: i64 = g.players[0].ledger.iter().filter(|l| l.0 == "Track").map(|l| -l.1).sum();
            let e = *g.engines_for_sale().last().unwrap();
            (cash, track, g.train_price(&g.world.engines[e]), g.level())
        };
        let (c1, t1, p1, l1) = run(1);
        let (c3, t3, p3, l3) = run(3);
        eprintln!("{}: {c1:?} track {t1} train {p1}; {}: {c3:?} track {t3} train {p3}", l1.name, l3.name);
        assert_eq!(c1, (l1.starting_cash, l1.starting_cash, l1.starting_stock));
        assert_eq!(c3, (l3.starting_cash, l3.starting_cash, l3.starting_stock));
        assert!(l3.track_cost > 1.0 && t3 > t1 && p3 > p1);
        // a rival pays as a Financier on any level
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.set_difficulty(4);
        let (tycoon, financier) = (g.level_of(0), g.level_of(1));
        assert_eq!((tycoon.train_cost, tycoon.delivery_earn), (1.3, 0.9));
        assert_eq!((financier.train_cost, financier.track_cost, financier.train_maint, financier.delivery_earn), (1.1, 1.1, 1.1, 1.0));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn deleting_track_refunds_and_keeps_trains_routed() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        g.buy_train(0, 1, &[pass]).unwrap();
        for _ in 0..10 {
            g.step();
        }
        // a spur onto the middle of the longest piece
        let p = (0..g.net.pieces.len())
            .filter(|&p| !g.net.is_station_piece(p))
            .max_by(|&a, &b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length))
            .unwrap();
        let c = g.net.pieces[p].curve.clone();
        let t = c.t_at(c.length * 0.5);
        let (m, h) = (c.point(t), c.heading(t));
        let cash = g.players[0].cash;
        g.build_track_free(
            [m[0] - h.sin() * 600.0 + h.cos() * 600.0, m[1] + h.cos() * 600.0 + h.sin() * 600.0],
            Target::Piece(p, c.length * 0.5),
        )
        .unwrap();
        let spur = g.players[0].last_piece.unwrap();
        let v = g.net.pieces[spur].value;
        assert!(v > 0 && v <= cash - g.players[0].cash, "spur value {v}");
        // the most recent piece comes back in full
        let before = g.players[0].cash;
        assert_eq!(g.delete_track(spur).unwrap(), v);
        assert_eq!(g.players[0].cash, before + v);
        // a line piece the train needs: no other way
        let body: Vec<_> = g.trains[0].pieces_between(g.trains[0].dist - g.trains[0].length(), g.trains[0].dist).map(|x| x.0).collect();
        let q = (0..g.net.pieces.len())
            .find(|&q| !g.net.is_station_piece(q) && !body.contains(&q) && g.trains[0].route().iter().any(|r| r.0 == q))
            .unwrap();
        let err = g.delete_track(q).unwrap_err().to_string();
        assert!(err.contains("no other way"), "{err}");
        // nor can a station on a train's route go, whichever way the train is heading
        for s in 0..2 {
            assert!(g.delete_track(g.net.stations[s].piece).is_err());
        }
        // sold: half of 25/(months+25) of its price
        let months = (g.trains[0].counter / 16) as i64;
        let price = g.train_price(&g.trains[0].engine);
        assert_eq!(g.sell_train(0).unwrap(), price * 25 / (months + 25) / 2);
        let vq = g.net.pieces[q].value;
        assert_eq!(g.delete_track(q).unwrap(), vq / 2);
        assert!(g.net.route(0, 1).is_none());
        // a station goes with its track, for half the value of both
        let (sp, sv) = (g.net.stations[1].piece, g.net.stations[1].value);
        let track = g.net.pieces[sp].value;
        assert_eq!(g.delete_track(sp).unwrap(), sv / 2 + track / 2);
        assert_eq!(g.net.stations.len(), 1);
        // references stay consistent after the swap-remove
        for (k, piece) in g.net.pieces.iter().enumerate() {
            for n in [piece.a, piece.b] {
                assert!(g.net.nodes[n].pieces.contains(&k));
            }
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn crossing_track_gets_an_overpass() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = signalled_line(World::load_us_east(&install).unwrap());
        // the longest piece of the line, crossed at right angles through its middle
        let p = (0..g.net.pieces.len())
            .filter(|&p| !g.net.is_station_piece(p))
            .max_by(|&a, &b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length))
            .unwrap();
        let c = g.net.pieces[p].curve.clone();
        let t = c.t_at(c.length * 0.5);
        let (m, h) = (c.point(t), c.heading(t));
        let side = |k: f32| [m[0] - h.sin() * k, m[1] + h.cos() * k];
        let pieces = g.net.pieces.len();
        let q = g.quote_free(side(1800.0), Target::Point(side(-1800.0))).unwrap();
        assert_eq!(q.plan.len(), 3, "approach, overpass, approach");
        assert!(q.plan.iter().all(|p| p.overlap), "the ramps take the same bridges");
        let names: Vec<&str> = q.plan[1].spans.iter().map(|s| g.world.structures.bridges[s.ty].name.as_str()).collect();
        eprintln!("overpass {:.0} long, bridges {names:?}, quote {}", q.plan[1].curve.length, q.total);
        assert!((q.plan[1].curve.length - 200.0).abs() < 5.0, "half-length 500·|cos 90°| + 100 = 100, got {}", q.plan[1].curve.length);
        assert!(names.contains(&"Stone01 Overlap"));
        let z = q.plan[1].curve.point(0.5)[2];
        assert!((z - m[2] - 230.0).abs() < 25.0, "overpass at {z}, track at {}", m[2]);
        g.build_track_free(side(1800.0), Target::Point(side(-1800.0))).unwrap();
        assert_eq!(g.net.pieces.len(), pieces + 3);
        assert!(g.net.pieces[pieces + 1].overlap);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn track_with_waypoint_connects_stations() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        let (a, b) = (g.city("Wilmington").unwrap(), g.city("Dover").unwrap());
        let h = wrap((b[1] - a[1]).atan2(b[0] - a[0]));
        let sa = g.build_station([a[0], a[1] - 500.0], h).unwrap();
        let sb = g.build_station([b[0], b[1] + 500.0], h).unwrap();
        let from = g.net.pieces[g.net.stations[sa].piece].b;
        let mid = [(a[0] + b[0]) * 0.5 - 300.0, (a[1] + b[1]) * 0.5];
        let free = g.build_track(from, Target::Point(mid)).unwrap();
        assert!(g.net.is_open(free));
        let to = g.net.pieces[g.net.stations[sb].piece].a;
        g.build_track(free, Target::Node(to)).unwrap();
        let route = g.net.route(sa, sb).unwrap();
        // two stations, two pieces, plus the pieces split off by the station signals
        let signals = g.net.nodes.iter().filter(|n| n.signal).count();
        assert_eq!(route.len(), 4 + signals, "{route:?}");
        assert!(route.iter().all(|r| r.1));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn grasshopper_shuttles_between_stations() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        // nothing to carry yet, for the speed of empty cars
        g.producers.iter_mut().flat_map(|p| &mut p.recipes).for_each(|r| r.stock_out = 0.0);
        g.demo("Wilmington", "Dover").unwrap();
        let cash = g.players[0].cash;
        let cars = g.default_consist(0, 1);
        assert!(cars.starts_with(&[0, 1]), "passengers and mail first: {cars:?}");
        g.buy_train(0, 1, &cars).unwrap();
        assert_eq!(g.trains[0].engine.name, "Grasshopper");
        assert_eq!(g.players[0].cash, cash - 20_000);
        let (mut top, mut first_arrival) = (0.0f32, None);
        for step in 0..20_000 {
            g.step();
            let t = &g.trains[0];
            top = top.max(t.speed);
            assert!(t.dist <= t.limit + 1e-3);
            if first_arrival.is_none() && t.arrivals == 1 {
                first_arrival = Some(step);
            }
            if t.arrivals == 2 {
                break;
            }
        }
        let t = &g.trains[0];
        eprintln!("first arrival after {first_arrival:?} steps, top speed {top:.2}");
        assert!((29.0..=30.0).contains(&top), "top speed {top}");
        assert_eq!(t.arrivals, 2, "train should come back");
        assert_eq!(t.stations[1], 0, "second arrival is back at the first station");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn delivery_pays_on_arrival() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        // a quarter of the storage is full at the start: one car of passengers of four and
        // half a car of mail of two; let Wilmington fill the mail car first
        let town = &g.producers[g.station_producers(0)[0]];
        assert_eq!((town.available(0), town.available(1)), (1.0, 0.5));
        for _ in 0..400 {
            g.step();
        }
        g.buy_train(0, 1, &[0, 1]).unwrap();
        // the first stop's service adds and fills one car after the other
        let mut seen = vec![0];
        while g.trains[0].stations[1] == 0 {
            g.step();
            let n = g.trains[0].cars.len();
            if n != seen[seen.len() - 1] {
                seen.push(n);
            }
        }
        assert_eq!(seen, [0, 1, 2], "cars are added one at a time");
        assert_eq!(g.trains[0].cars[0].amount, 1.0, "full passenger car");
        assert_eq!(g.trains[0].cars[1].amount, 1.0, "full mail car");
        let cash = g.players[0].cash;
        while g.trains[0].arrivals == 0 || g.trains[0].stations[1] == 1 {
            g.step();
        }
        let paid = g.players[0].cash - cash;
        let pax = g.players[0].ledger.iter().find(|l| l.0 == "Passengers to Dover").unwrap().1;
        eprintln!("first run paid ${paid} (passengers ${pax}), {}", g.calendar.label());
        let upkeep: i64 = g.players[0].ledger.iter().filter(|l| l.0 == "Maintenance").map(|l| -l.1).sum();
        assert_eq!(paid, g.players[0].income - upkeep, "income minus maintenance");
        // observed single-car payments in the original: 18k-42k
        assert!((18_000..=42_000).contains(&pax), "passenger receipt {pax}");
        // the train reloads at Dover for the way back
        assert!(g.trains[0].cars[0].amount > 0.0);
        assert_eq!(g.trains[0].cars[0].source, Some(1));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn freight_from_an_annex_reaches_a_city_industry() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut game = Game::new(World::load_us_east(&install).unwrap());
        let (sa, sb, g) = game.demo_freight(None).unwrap();
        assert!(matches!(game.net.stations[sa].serves, Serves::Industry(_)));
        assert!(matches!(game.net.stations[sb].serves, Serves::City(_)));
        let cars = game.default_consist(sa, sb);
        eprintln!("consist {:?}", cars.iter().map(|&c| &game.world.goods[c].name).collect::<Vec<_>>());
        assert!(cars.contains(&g), "{cars:?} lacks good {g}");
        game.buy_train(sa, sb, &cars).unwrap();
        let mut stocked = false;
        for _ in 0..20_000 {
            game.step();
            stocked |= game.producers.iter().any(|p| p.recipes.iter().any(|r| r.input == Some(g) && r.stock_in > 0.0));
            if game.trains[0].arrivals >= 3 && game.players[0].income > 0 && stocked {
                break;
            }
        }
        let name = &game.world.goods[g].name;
        let paid: Vec<_> = game.players[0].ledger.iter().filter(|l| l.0.starts_with(name.as_str())).collect();
        eprintln!("{} -> {}: {paid:?}, {}", game.net.stations[0].name, game.net.stations[1].name, game.calendar.label());
        assert!(!paid.is_empty(), "{name} delivery paid");
        assert!(stocked, "consumer stocked");
    }

    /// At an annex each car in turn is pulled under the loader, a train that turns
    /// there stands with its engine on the stop point first.
    #[test]
    #[ignore = "needs the original game"]
    fn annex_loads_car_by_car() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut game = Game::new(World::load_us_east(&install).unwrap());
        let (sa, sb, g) = game.demo_freight(None).unwrap();
        game.buy_train(sb, sa, &[g; 3]).unwrap();
        while game.trains[0].arrivals == 0 {
            game.step();
            let p = game.station_producers(sa)[0];
            game.producers[p].recipes.iter_mut().filter(|r| r.output == Some(g)).for_each(|r| r.stock_out = 5.0);
        }
        let mut at = Vec::new();
        let mut full = 0;
        while game.trains[0].stations[1] == sa {
            game.step();
            let t = &game.trains[0];
            if t.serving.is_none() {
                break;
            }
            let n = t.cars.iter().filter(|c| c.amount >= 1.0).count();
            if n > full {
                full = n;
                at.push(t.dist);
            }
        }
        let t = &game.trains[0];
        let len = t.car_len(&t.engine.new_car(g));
        eprintln!("loaded at {at:?}, car {len}");
        assert_eq!(at.len(), 3, "all three cars loaded");
        for w in at.windows(2) {
            assert!((w[1] - w[0] - len).abs() < 0.5, "one car length on: {at:?}");
        }
    }

    /// The stop point of an annex may lie at the very end of its track: a train halts short of it
    /// and turns there without leaving the track.
    #[test]
    #[ignore = "needs the original game"]
    fn an_annex_at_the_end_of_its_track_is_reached() {
        for loads in [false, true] {
            let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
            let (sa, sb, good) = g.demo_freight(None).unwrap();
            let piece = g.net.stations[sa].piece;
            g.net.stations[sa].stands = vec![crate::network::Stand { piece, t: 0.0, at: g.net.pieces[piece].curve.point(0.0) }];
            g.buy_train(sb, sa, &vec![good; if loads { 2 } else { 0 }]).unwrap();
            let mut there = 0;
            while g.trains[0].arrivals < 3 {
                g.step();
                let wrong: Vec<_> = crate::health::check(&g).into_iter().map(|p| p.what).collect();
                assert!(wrong.is_empty(), "{wrong:?}");
                there += u32::from(g.trains[0].arrivals == 1);
                assert!(there < 5000);
            }
        }
    }

    /// The place at an annex is asked for again before every car: with the one ahead of the first to
    /// load dropped, that one has to stand under the loader, so the train goes back.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_at_an_annex_goes_back_for_a_shorter_list() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        let (sa, sb, good) = g.demo_freight(None).unwrap();
        let mill = g.station_producers(sa)[0];
        let other = (0..g.world.goods.len()).find(|&x| x != good && !g.producers[mill].accepts(x) && !g.producers[mill].makes(x)).unwrap();
        g.buy_train(sb, sa, &[other, good]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == sa && t.under_way());
        g.trains[0].turns = Some(false);
        g.trains[0].cars[0].amount = 1.0;
        steps_until(&mut g, |t| t.arrivals == 1);
        let place = g.trains[0].dist;
        g.trains[0].plan[1].cars = vec![good];
        steps_until(&mut g, |t| t.arrivals == 1 && t.cars.len() == 1 && t.dist < place - 20.0);
    }

    /// A list of cars that comes only after the train has: it pulls up to its new place before the
    /// next car is dropped there, as slowly as it comes to any stop.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_at_an_annex_pulls_up_before_it_drops_a_car() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        let (sa, sb, good) = g.demo_freight(None).unwrap();
        g.buy_train(sb, sa, &[good; 3]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == sa && t.under_way());
        g.trains[0].turns = Some(false);
        g.trains[0].cars = (0..3).map(|_| g.trains[0].engine.new_car(good)).collect();
        g.trains[0].plan[1].cars.clear();
        steps_until(&mut g, |t| t.arrivals == 1 && t.cars.len() == 2);
        let place = g.trains[0].dist;
        g.trains[0].plan[1].cars = vec![good];
        let mut last = 0.0;
        while g.trains[0].cars.len() == 2 {
            let was = g.trains[0].dist;
            g.step();
            let t = &g.trains[0];
            if t.dist > was {
                last = t.target;
            }
        }
        assert!(g.trains[0].dist > place + 40.0, "{} {place}", g.trains[0].dist);
        assert!(last > 0.0 && last < 8.0, "{last}");
    }

    /// Where a train halts at an annex goes by the list of cars as it is in every step,
    /// not as it was when it set out.
    #[test]
    #[ignore = "needs the original game"]
    fn an_annex_is_reached_by_the_cars_as_they_are_now() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        let (sa, sb, good) = g.demo_freight(None).unwrap();
        g.buy_train(sb, sa, &[good; 3]).unwrap();
        steps_until(&mut g, |t| t.stations[1] == sa && t.under_way());
        // (one that turns there halts with its engine at the stop, whatever its cars)
        g.trains[0].turns = Some(false);
        steps_until(&mut g, |t| t.limit - t.dist < 1000.0);
        let with = g.trains[0].limit;
        // with no cars to load it halts with the engine at the stop
        let list = std::mem::take(&mut g.trains[0].plan[1].cars);
        g.step();
        let without = g.trains[0].limit;
        assert!(with - without > 40.0, "{with} {without}");
        g.trains[0].plan[1].cars = list;
        g.step();
        assert!((with - g.trains[0].limit).abs() < 0.01);
        // an arrival counts a step later, at the place asked for then
        steps_until(&mut g, |t| t.arrivals == 1);
        g.trains[0].plan[1].cars.clear();
        g.step();
        let t = &g.trains[0];
        assert!(t.arrivals == 1 && (without - t.dist).abs() < 0.01, "{without} {} {}", t.dist, t.arrivals);
        assert!(crate::health::check(&g).is_empty());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn track_keeps_clear_of_industries() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let g = Game::new(World::load_us_east(&install).unwrap());
        let w = &g.world;
        let mut blocked = 0;
        for i in w.industries.iter().filter(|i| i.city.is_none()) {
            let b = w.industry_types[i.ty].bounds;
            assert!(b[2] - b[0] > 50.0 && b[3] - b[1] > 50.0, "{}: {b:?}", w.industry_types[i.ty].name);
            let (y0, y1) = (i.pos[1] - 900.0, i.pos[1] + 900.0);
            let through = g.net.quote_free(w, [i.pos[0], y0], crate::network::Target::Point([i.pos[0], y1]), 1830, 1);
            if through.is_ok_and(|q| q.through == Some("Intersects Industry")) {
                blocked += 1;
            }
        }
        // the rest are too steep or turned away from their model's origin
        assert!(blocked * 2 > w.industries.iter().filter(|i| i.city.is_none()).count(), "{blocked}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_station_track_is_switched_into_the_line() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 50_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let base = g.net.stations[0].piece;
        let c = g.net.pieces[base].curve.clone();
        let (m, h) = (c.point(0.5), c.heading(0.5));
        // whichever side is free of the building
        let st = [1.0f32, -1.0]
            .into_iter()
            .find_map(|k| crate::parallel::pick(&g, [m[0] - h.sin() * 90.0 * k, m[1] + h.cos() * 90.0 * k]))
            .unwrap();
        let pts = [(0.0, c.point(1.0)), (c.length, c.point(0.0))]
            .into_iter()
            .find_map(|(s, far)| {
                let pts = crate::parallel::points(&g, crate::parallel::Start { s, ..st }, [far[0], far[1]])?;
                g.parallel_quotes(&pts).ok().map(|_| pts)
            })
            .unwrap();
        g.build_parallel(&pts).unwrap();
        assert!(!g.net.stations[0].extra.is_empty());
    }

    /// The way back is planned when the loop starts; a track beside the station joins it by its
    /// reach (300 for a Depot), sideways only.
    #[test]
    #[ignore = "needs the original game"]
    fn loops_are_planned_whole_and_stations_reach_300() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 50_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        g.buy_train(0, 1, &[pass]).unwrap();
        let mut seen = 0;
        for _ in 0..6000 {
            g.step();
            let t = &g.trains[0];
            if t.leg == 1 && t.arrivals > 0 && matches!(t.state, TrainState::Running) {
                assert_eq!(t.loop_plan.len(), 1);
                assert_eq!(t.loop_plan[0].1.last().unwrap().0, g.net.stations[t.stops[0]].piece);
                seen += 1;
            }
            assert!(t.leg == 1 || t.begun || t.arrivals == 0 || t.loop_plan.is_empty());
        }
        assert!(seen > 0);

        let c = g.net.pieces[g.net.stations[0].piece].curve.clone();
        let (m, h) = (c.point(0.5), c.heading(0.5));
        for (aside, joins) in [(290.0, true), (310.0, false)] {
            let mut net = g.net.clone();
            net.builder = 0;
            let at = |k: f32| [m[0] - h.sin() * aside + h.cos() * k, m[1] + h.cos() * aside + h.sin() * k, m[2]];
            let (a, b) = (net.add_node(at(-400.0), h + std::f32::consts::PI), net.add_node(at(400.0), h));
            let p = net.add_piece(a, b, crate::network::Curve::new(at(-400.0), h, at(400.0), h).unwrap());
            net.attach_station_tracks(&[p], |_| 0.0);
            assert_eq!(net.stations[0].extra.contains(&p), joins, "{aside}");
            // on the building's side the station goes over to the new track
            assert_eq!(net.stations[0].moved.is_some(), joins && net.stations[0].flip, "{aside}");
        }
        // one built there takes the track in front of it that is not far below, not that behind
        for (aside, z, flip, joins) in [
            (290.0, 0.0, false, true),
            (310.0, 0.0, false, false),
            (290.0, 0.0, true, false),
            (-290.0, 0.0, true, true),
            (290.0, 15.0, false, true),
            (290.0, -5.0, false, true),
            (250.0, -80.0, false, true),
            (250.0, -100.0, false, false),
        ] {
            let mut net = g.net.clone();
            (net.builder, net.stations[0].flip) = (0, flip);
            let at = |k: f32| [m[0] - h.sin() * aside + h.cos() * k, m[1] + h.cos() * aside + h.sin() * k, m[2] + z];
            let (a, b) = (net.add_node(at(-400.0), h + std::f32::consts::PI), net.add_node(at(400.0), h));
            let p = net.add_piece(a, b, crate::network::Curve::new(at(-400.0), h, at(400.0), h).unwrap());
            net.attach_new_station(0);
            assert_eq!(net.station_tracks(0).contains(&p), joins, "{aside} {z} {flip}");
        }
    }

    /// The player's depot on a bridge stands below it, 60 over the ground, with one of the two tracks up
    /// there, or with the track down in front of it alone.
    #[test]
    #[ignore = "needs the original game"]
    fn a_depot_on_a_bridge_stands_below_it() {
        use crate::network::Curve;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let [x, y] = world.cities.iter().find(|c| c.name == "Dover").unwrap().pos;
        let ground = world.sample_height([x, y]);
        let mut g = Game::new(world);
        g.players[0].cash = 10_000_000;
        let lay = |g: &mut Game, aside: f32, z: f32| {
            let ends = [-500.0, 500.0].map(|k| [x + k, y + aside, z]);
            let (a, b) = (g.net.add_node(ends[0], std::f32::consts::PI), g.net.add_node(ends[1], 0.0));
            g.net.add_piece(a, b, Curve::new(ends[0], 0.0, ends[1], 0.0).unwrap())
        };
        let up = [0.0, 97.5].map(|aside| lay(&mut g, aside, ground + 300.0));
        for low in [None, Some(ground + 20.0)] {
            let mut g = Game { net: g.net.clone(), ..Game::new(g.world.clone()) };
            g.players[0].cash = 10_000_000;
            let down = low.map(|z| lay(&mut g, 250.0, z));
            let spot = g.station_spot([x, y - 10.0]).unwrap();
            assert_eq!(spot.piece, up[0]);
            let s = g.build_station_at(&spot).unwrap();
            assert!((g.net.station_centre(s)[2] - g.world.sample_height(spot.at) - 60.0).abs() < 0.01);
            assert_eq!(g.net.station_tracks(s), [down.unwrap_or(up[0])]);
            assert_eq!(g.net.stations[s].stands.len(), 1);
        }
    }

    /// A depot has room for three tracks, an annex too, a bigger station for four (1.1's).
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_takes_so_many_tracks() {
        use crate::network::{Curve, Station};
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let w = World::load_us_east(&install).unwrap();
        let mine = w.industries.iter().position(|i| i.city.is_none()).unwrap();
        let sized = |n: u32| w.depots.sized(n).unwrap().clone();
        for (serves, kind, room) in [
            (Serves::City(0), sized(1), 3),
            (Serves::City(0), sized(2), 4),
            (Serves::City(0), sized(3), 4),
            (Serves::Industry(mine), w.new_station(Serves::Industry(mine), 0), 3),
        ] {
            let mut net = Network::default();
            let lay = |net: &mut Network, y: f32| {
                let ends = [[0.0, y, 900.0], [2000.0, y, 900.0]];
                let (a, b) = (net.add_node(ends[0], std::f32::consts::PI), net.add_node(ends[1], 0.0));
                net.add_piece(a, b, Curve::new(ends[0], 0.0, ends[1], 0.0).unwrap())
            };
            let first = lay(&mut net, 0.0);
            net.stations.push(Station::new("", first, serves));
            net.stations[0].become_kind(kind);
            for (k, y) in [97.5, -97.5, 195.0, -195.0].into_iter().enumerate() {
                let p = lay(&mut net, y);
                net.attach_station_tracks(&[p], |_| 0.0);
                assert_eq!(net.station_tracks(0).len(), (k + 2).min(room), "{serves:?}");
            }
        }
    }

    /// The nearest platform is a dead end, so a loop that goes on there is planned over the other
    /// one. A loop ends on the nearest platform, not on the one it began on.
    #[test]
    fn a_loop_avoids_a_platform_with_no_way_on() {
        use crate::network::Curve;
        use std::f32::consts::PI;
        let mut net = Network::default();
        let mut n = |x: f32, y: f32, out: f32| net.add_node([x, y, 0.0], out);
        let nodes = [
            n(-1000.0, 0.0, PI),
            n(-600.0, 0.0, 0.0),
            n(0.0, 0.0, 0.0),
            n(1000.0, 0.0, 0.0),
            n(600.0, 200.0, 0.0),
            n(1200.0, 200.0, 0.0),
            n(1800.0, 200.0, 0.0),
        ];
        let mut lay = |a: usize, b: usize| {
            let (p, q) = (net.nodes[nodes[a]].pos, net.nodes[nodes[b]].pos);
            net.add_piece(nodes[a], nodes[b], Curve::new(p, 0.0, q, 0.0).unwrap())
        };
        let a = lay(0, 1);
        lay(1, 2);
        let dead_end = lay(2, 3);
        lay(2, 4);
        let through = lay(4, 5);
        let c = lay(5, 6);
        for (piece, extra) in [(a, vec![]), (dead_end, vec![through]), (c, vec![])] {
            net.stations.push(crate::network::Station { extra, ..crate::network::Station::new("", piece, Serves::City(0)) });
        }
        let ends =
            |stops: &[usize]| -> Vec<usize> { net.plan_stops(0, a, stops, &[]).unwrap().iter().map(|r| r.last().unwrap().0).collect() };
        assert_eq!(ends(&[1, 0]), [dead_end, a]);
        assert_eq!(ends(&[1, 2, 0]), [through, c, a]);
        let back = |stops: &[usize]| net.plan_stops(1, through, stops, &[]).unwrap()[1].last().unwrap().0;
        assert_eq!(back(&[0, 1, 0]), dead_end);
        assert_eq!(back(&[0, 1, 2]), through);
    }

    /// With a second platform the station's first track can go: the station stays, and trains
    /// use the other one.
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_outlives_its_first_track() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        add_siding(&mut g, 1).unwrap();
        let (old, at, pieces) = (g.net.stations[1].piece, g.net.station_centre(1), g.net.pieces.len());
        g.net.pieces[old].value = 10_000;
        assert_eq!(g.delete_track(old).unwrap(), 5_000, "half its price, nothing for the station");
        assert!(g.net.pieces.len() <= pieces + 1 && g.net.stations.len() == 2);
        let st = g.net.stations[1].clone();
        // it goes over to the track left
        let now = g.net.station_centre(1);
        assert!((60.0..130.0).contains(&(now[0] - at[0]).hypot(now[1] - at[1])), "{at:?} {now:?}");
        assert!(st.extra.iter().all(|&e| e != st.piece && !g.net.is_station_piece(e)));
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        g.buy_train(0, 1, &[pass]).unwrap();
        for _ in 0..6000 {
            g.step();
        }
        assert!(g.trains[0].arrivals >= 3, "{}", g.trains[0].arrivals);
    }

    /// A track high above the ground is taken where it is seen, not where the ground behind it
    /// is; the signal tool takes the nearest track from anywhere, and its end within 100.
    #[test]
    #[ignore = "needs the original game"]
    fn track_is_picked_as_seen() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 50_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let k = (0..g.net.pieces.len()).max_by(|&a, &b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length)).unwrap();
        let c = g.net.pieces[k].curve.clone();
        let s = c.length * 0.5;
        let p = c.point_at(s);
        // from 1000 above and 1000 aside, so 200 lower down the ray is 200 past the track
        let h = c.heading(c.t_at(s));
        let o = [p[0] - h.sin() * 1000.0, p[1] + h.cos() * 1000.0, p[2] + 1000.0];
        let d = [0, 1, 2].map(|a| (p[a] - o[a]) / 2f32.sqrt() / 1000.0);
        let (q, at, _) = g.net.under_ray(o, d, 0).unwrap();
        assert_eq!(q, k);
        assert!((at - s).abs() < 60.0, "{at} {s}");
        assert!(g.net.under_ray(o, d, 1).is_none());

        // seen up to a rail's length from an end, new track starts at that end: a cut there left a
        // stub with a buffer stop
        for (s, node) in [(c.length - 5.0, g.net.pieces[k].b), (60.0, g.net.pieces[k].a)] {
            let p = c.point_at(s);
            let (q, at, _) = g.net.under_ray([p[0], p[1], p[2] + 1000.0], [1e-6, 1e-6, -1.0], 0).unwrap();
            if q == k {
                assert_eq!(g.net.start_at(q, at), (g.net.nodes[node].pieces.len() < 3).then_some(Target::Node(node)));
            }
        }

        let (q, at) = g.signal_at_cursor([p[0] - h.sin() * 400.0, p[1] + h.cos() * 400.0]).unwrap();
        assert!(q == k && (at - s).abs() < 60.0);
        let e = c.point_at(45.0);
        assert_eq!(g.signal_at_cursor([e[0], e[1]]).unwrap().1, 0.0);
    }

    /// The start of saved games of the original: the first terminal at Dover, and one piece of track
    /// from its end.
    fn dover() -> Option<Game> {
        let install = install_dir();
        if !install.exists() {
            return None;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        let home = g.world.cities.iter().position(|c| (c.pos[0] + 1182.5).hypot(c.pos[1] + 5952.9) < 700.0);
        g.start_cities(home);
        let from = g.net.nodes.iter().position(|n| (n.pos[0] + 1363.964).hypot(n.pos[1] + 5225.181) < 1.0).unwrap();
        g.build_track(from, Target::Point([-860.188, -2671.988])).unwrap();
        assert_eq!(g.net.pieces.len(), 2);
        assert!(matches!(&signals(&g)[..], [s] if *s == g.net.nodes[from].pos), "{:?}", signals(&g));
        Some(g)
    }

    /// The line of `demo` with all the signals its stations will ever want, so that track laid
    /// later brings no more of them.
    fn signalled_line(world: World) -> Game {
        let mut g = Game::new(world);
        g.demo("Wilmington", "Dover").unwrap();
        for _ in 0..9 {
            g.find_station_signals(&[0, 1], usize::MAX);
            g.drop_station_signals();
        }
        g
    }

    fn signals(g: &Game) -> Vec<[f32; 3]> {
        g.net.nodes.iter().filter(|n| n.signal).map(|n| n.pos).collect()
    }

    /// Those games from before and after the player built a depot on that track: it gets a signal
    /// 750 short of the depot, though no track was laid after it. (They are of 1.0, whose depot goes to
    /// one of the points every 50 units of the track.)
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_station_gets_its_signals_at_once() {
        let Some(mut g) = dover() else { return };
        let spot = g.station_spot([-944.366, -2847.090]).unwrap();
        g.build_station_at(&spot).unwrap();
        let at = signals(&g)[1];
        assert!((at[0] + 1229.595).hypot(at[1] + 3554.432) < 25.0 && signals(&g).len() == 2, "{:?}", signals(&g));
        let (first, new) = (&g.net.pieces[1].curve, &g.net.pieces[2].curve);
        assert!((first.heading(1.0) - 1.257_095).abs() < 0.01 && (new.heading(1.0) - 1.100_351).abs() < 1e-3);
        assert!((g.net.stations[1].stands[0].t - 7.0 / 9.0).abs() < 0.03 && g.net.stations[1].piece == 2);
    }

    /// The places on both sides of a station are found before the first signal cuts its piece, and
    /// the second stands at its share of the half that is left.
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_signal_stands_at_its_share_of_cut_track() {
        let Some(mut g) = dover() else { return };
        let c = g.net.pieces[1].curve.clone();
        let m = c.point(0.5);
        let i = (0..g.world.industries.len()).find(|&i| g.world.industries[i].city.is_none()).unwrap();
        (g.world.industries[i].pos, g.world.industries[i].lot) = ([m[0] + 150.0, m[1]], None);
        let spot = g.station_spot([m[0], m[1]]).unwrap();
        g.build_station_at(&spot).unwrap();
        assert_eq!((spot.piece, g.net.pieces.len()), (1, 4));
        let (t, out) = (c.t_at(spot.arc), 750.0 / c.length);
        let at: Vec<_> = signals(&g)[1..].iter().map(|s| crate::network::closest_arc(&c, [s[0], s[1]])).collect();
        let first = c.arc_at(t + out);
        assert!((at[0].0 - first).abs() < 1.0 && (at[1].0 - (t - out) * first).abs() < 40.0, "{at:?} of {}, {first}", c.length);
        assert!((at[1].0 - c.arc_at(t - out)).abs() > 100.0);
    }

    /// Places for them are looked for after each piece of a plan, and the signals come after the
    /// last: one that the first of two pieces has room for comes twice, the second time at its share
    /// of what the first time left. A piece that makes a junction brings none, the others do.
    #[test]
    #[ignore = "needs the original game"]
    fn signals_of_a_plan_come_after_its_last_piece() {
        let lines = [false, true].map(|fork| {
            let mut g = dover()?;
            let spot = g.station_spot([-944.366, -2847.090]).unwrap();
            g.build_station_at(&spot).unwrap();
            let stop = g.net.stop_on_way(1, 2);
            let end = g.net.pieces[2].b;
            let (at, h) = (g.net.nodes[end].pos, g.net.nodes[end].out);
            if fork {
                g.build_track(end, Target::Point([at[0] + (h - 0.5).cos() * 700.0, at[1] + (h - 0.5).sin() * 700.0])).unwrap();
            }
            let had = signals(&g).len();
            let first = g.net.pieces.len();
            let ahead = |k: f32| Target::Point([at[0] + h.cos() * k, at[1] + h.sin() * k]);
            let n = g.lay_track(end, ahead(1500.0), None).unwrap();
            let c = g.net.pieces[first].curve.clone();
            g.lay_track(n, ahead(2200.0), None).unwrap();
            assert_eq!(signals(&g).len(), had + usize::from(fork));
            g.drop_station_signals();
            let left = g.net.pieces[2].curve.length - stop;
            let new: Vec<f32> = signals(&g)[had..].iter().map(|s| crate::network::closest_arc(&c, [s[0], s[1]]).0).collect();
            Some((new, c.arc_at((750.0 - left) / c.length), c.length))
        });
        let [Some((new, at, long)), Some((forked, ..))] = &lines else { return };
        assert!(new.len() == 2 && (new[0] - at).abs() < 1.0 && (new[1] - at * at / long).abs() < 1.0, "{new:?} {at} of {long}");
        assert_eq!(forked.len(), 1, "only that of the junction, past which nothing is looked for");
    }

    /// New track between stations gets a signal 750 out where there is room for one.
    #[test]
    #[ignore = "needs the original game"]
    fn new_track_gets_station_signals() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 50_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let mut found = 0;
        for n in g.net.nodes.iter().filter(|n| n.signal && n.pieces.len() == 2) {
            found += 1;
            let near = g.net.stations.iter().map(|s| {
                let c = g.net.pieces[s.piece].curve.point(0.5);
                (c[0] - n.pos[0]).hypot(c[1] - n.pos[1])
            });
            assert!(near.fold(f32::MAX, f32::min) < 905.0);
        }
        assert!(found >= 1);
    }

    /// Loading by the station's queue: one car every 10 steps at an
    /// annex, one train at a time; a trickle goes into one car only; a train that waits for a
    /// full load takes whole cars.
    #[test]
    #[ignore = "needs the original game"]
    fn stations_load_one_car_at_a_time() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 5_000_000;
        let (sa, sb, good) = g.demo_freight(None).unwrap();
        let p = g.station_producers(sa)[0];
        let stock =
            |g: &mut Game, x: f32| g.producers[p].recipes.iter_mut().filter(|r| r.output == Some(good)).for_each(|r| r.stock_out = x);
        for wait_full in [false, true] {
            for _ in 0..2 {
                g.buy_train(sb, sa, &[good; 3]).unwrap();
            }
            for t in &mut g.trains {
                t.plan = vec![StopPlan { cars: vec![good; 3], wait_full }; 2];
            }
            let mut at: Vec<(u32, usize)> = Vec::new();
            let mut first = None;
            for _ in 0..20_000 {
                let here = |g: &Game, i: usize| g.trains[i].arrivals > 0 && g.trains[i].stations[1] == sa;
                if first.is_none() && (here(&g, 0) || here(&g, 1)) {
                    first = Some(if here(&g, 0) { 0 } else { 1 });
                }
                stock(&mut g, if wait_full { 0.9 } else { 0.3 });
                let before: Vec<f32> = g.trains.iter().flat_map(|t| t.cars.iter().map(|c| c.amount)).collect();
                g.step();
                assert!(g.trains.iter().filter(|t| t.loading.is_some() && t.stations[1] == sa).count() <= 1, "one train at a time");
                let after: Vec<f32> = g.trains.iter().flat_map(|t| t.cars.iter().map(|c| c.amount)).collect();
                if before.len() == after.len() && before.iter().zip(&after).any(|(a, b)| b > a) {
                    at.push((g.ticks as u32, after.iter().filter(|&&a| a > 0.0).count()));
                }
                if first.is_some_and(|f| !here(&g, f)) || at.len() > 3 {
                    break;
                }
                if wait_full && first.is_some() && at.is_empty() && g.trains.iter().any(|t| !t.queued.is_empty()) {
                    assert!(after.iter().all(|&a| a == 0.0), "0.9 is not enough for a whole car");
                    for _ in 0..50 {
                        stock(&mut g, 0.9);
                        g.step();
                    }
                    assert!(g.trains[first.unwrap()].cars.iter().all(|c| c.amount == 0.0), "still waiting");
                    stock(&mut g, 5.0);
                    g.step();
                    g.step();
                    assert_eq!(g.trains.iter().flat_map(|t| &t.cars).filter(|c| c.amount == 1.0).count(), 1, "a whole car");
                    at.push((0, 1));
                    break;
                }
            }
            let f = first.expect("a train came to the annex");
            eprintln!("wait {wait_full}: {at:?}");
            if !wait_full {
                let some = g.trains[f].cars.iter().filter(|c| c.amount > 0.0).count();
                assert_eq!(some, 1, "only one car takes the trickle");
            } else {
                assert!(!at.is_empty(), "waited for a whole car");
            }
            g.trains.clear();
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn owned_industry_pays_a_share_and_stations_upgrade() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut game = Game::new(World::load_us_east(&install).unwrap());
        game.players[0].cash = 5_000_000;
        let (sa, sb, g) = game.demo_freight(None).unwrap();
        // buy the city industry that takes the good: auction for 30 s, the player wins
        let n = game.world.cities.len();
        let i = (0..game.world.industries.len())
            .find(|&i| game.station_producers(sb).contains(&(n + i)) && game.producers[n + i].accepts(g))
            .unwrap();
        let (cash, outlay) = (game.players[0].cash, game.players[0].outlay);
        let price = game.start_auction(i).unwrap();
        assert!(game.start_auction(i).is_err(), "one auction per industry");
        assert_eq!(game.players[0].cash, cash - price, "opening price reserved");
        while game.producers[n + i].holder.is_none() {
            game.step();
        }
        game.raise_bid(10_000).unwrap_err();
        assert_eq!((game.players[0].cash, game.players[0].outlay), (cash - price, outlay + price));
        assert_eq!(game.players[0].ledger.last().unwrap(), &(format!("Industry {}", game.producers[n + i].name), -price));
        // Depot -> Station -> Terminal at the city
        let before = game.players[0].cash;
        game.upgrade_station(sb).unwrap();
        game.upgrade_station(sb).unwrap();
        assert!(game.upgrade_station(sb).is_err());
        assert!(game.upgrade_station(sa).is_err(), "annexes cannot be upgraded");
        assert_eq!(before - game.players[0].cash, 250_000);
        assert_eq!(game.net.stations[sb].def.turn_time, 1);
        let cars = game.default_consist(sa, sb);
        game.buy_train(sa, sb, &cars).unwrap();
        let name = game.producers[n + i].name.clone();
        for _ in 0..30_000 {
            game.step();
            if game.players[0].ledger.iter().any(|l| l.0 == format!("{name} share")) {
                break;
            }
        }
        let good = &game.world.goods[g].name;
        let paid = game.players[0].ledger.iter().find(|l| l.0 == format!("{good} to {name}")).unwrap().1;
        let share = game.players[0].ledger.iter().find(|l| l.0 == format!("{name} share")).unwrap().1;
        eprintln!("{good}: ${paid}, owner share ${share}");
        assert_eq!(share, (0.2 * paid as f32) as i64, "L 0: 20 %");
        assert_eq!(game.producers[n + i].share[2], share);
        // the owner gets it whoever brings the goods
        game.add_ai(1);
        game.producers[n + i].holder = Some(1);
        let (mine, theirs) = (game.players[0].cash, game.players[1].cash);
        game.industry_credit(n + i, 100_000);
        assert_eq!((game.players[0].cash, game.players[1].cash > theirs), (mine, true));
        assert!(game.producers[n + i].growth > 0.0 || game.producers[n + i].level > 0);
    }

    /// Its bid is void, and an industry nobody leads for goes to nobody.
    #[test]
    #[ignore = "needs the original game"]
    fn a_company_taken_over_wins_no_auction() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        for out in [true, false] {
            (g.players[1].cash, g.players[1].out, g.actor) = (5_000_000, false, 1);
            g.start_auction(0).unwrap();
            g.actor = 0;
            while !g.auction_queue.is_empty() {
                g.step();
            }
            g.players[1].out = out;
            while g.auction.is_some() {
                g.step();
            }
            assert_eq!(g.producers[g.world.cities.len()].holder, (!out).then_some(1));
        }
    }

    /// The button of a lot is off while its auction waits behind another, not while it runs.
    /// A patent drawn in one tick is up for auction two ticks later: the order is carried out after the
    /// next tick, and the auctions have their turn before that.
    #[test]
    #[ignore = "needs the original game"]
    fn a_patent_comes_up_two_ticks_after_its_draw() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.offer_patent();
        let begun = [1, 1, 1].map(|n| {
            g.ticks += n;
            g.auction_tick();
            g.auction.is_some()
        });
        assert_eq!(begun, [false, true, true]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_second_auction_waits_for_the_first() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 50_000_000;
        let n = g.world.cities.len();
        let lots: Vec<usize> = (0..g.world.industries.len()).filter(|&i| g.producers[n + i].in_city).take(2).collect();
        let waits = |g: &Game| [g.auction_waits(lots[0]), g.auction_waits(lots[1])];
        assert_eq!(waits(&g), [false, false]);
        lots.iter().for_each(|&i| _ = g.start_auction(i).unwrap());
        assert_eq!(waits(&g), [false, true]);
        g.step();
        assert_eq!((g.auction.as_ref().unwrap().industry, waits(&g)), (lots[0], [false, true]));
        while g.producers[n + lots[0]].holder.is_none() {
            g.step();
        }
        assert_eq!(waits(&g), [false, false]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn who_auctions_an_industry_run_down_is_paid() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        let n = g.world.cities.len();
        let i = (0..g.world.industries.len()).find(|&i| g.producers[n + i].in_city).unwrap();
        g.producers[n + i].growth = -1000.0;
        let cash = g.players[0].cash;
        let price = g.start_auction(i).unwrap();
        assert!(price < -10_000);
        assert_eq!(g.players[0].cash, cash - price);
        while g.auction.is_none() {
            g.step();
        }
        g.actor = 1;
        while g.raise_bid(10_000).is_ok() {}
        assert!((-10_000..0).contains(&g.auction.as_ref().unwrap().bid));
        assert_eq!(g.players[0].cash, cash);
    }

    /// Track longer than a third of the map is laid in pieces that go on from each other.
    #[test]
    #[ignore = "needs the original game"]
    fn long_track_is_laid_in_pieces() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 100_000_000;
        let (mut whole, mut cut) = (0, None);
        for a in 0..g.world.cities.len() {
            for b in a + 1..g.world.cities.len() {
                let (p, q) = (g.world.cities[a].pos, g.world.cities[b].pos);
                let Ok(quote) = g.quote_free([p[0], p[1]], Target::Point([q[0], q[1]])) else { continue };
                let far = (p[0] - q[0]).hypot(p[1] - q[1]);
                if far < 9_400.0 {
                    assert_eq!(quote.plan.len(), 1);
                    whole += 1;
                } else if far > 9_500.0 {
                    assert!(quote.plan.len() > 1, "{far}");
                    cut = Some(([p[0], p[1]], [q[0], q[1]], quote));
                }
            }
        }
        let (a, b, quote) = cut.expect("two cities far apart");
        assert!(whole > 0);
        assert!(quote.plan.iter().all(|p| p.curve.length < 9_460.0));
        // cut at that share of t, which is not quite the length
        assert!((quote.plan[0].curve.length - 8_960.0).abs() < 300.0, "{}", quote.plan[0].curve.length);
        for w in quote.plan.windows(2) {
            let (end, start) = (w[0].curve.point(1.0), w[1].curve.point(0.0));
            assert!((0..3).all(|k| (end[k] - start[k]).abs() < 1.0));
            assert!(crate::network::turn(w[0].curve.heading(1.0), w[1].curve.heading(0.0)) < 1e-3);
        }
        assert_eq!(quote.total, quote.plan.iter().flat_map(|p| p.parts).sum::<i64>());
        let n = g.build_track_free(a, Target::Point(b)).unwrap();
        assert_eq!(g.net.pieces.len(), quote.plan.len());
        assert!((g.net.nodes[n].pos[0] - b[0]).hypot(g.net.nodes[n].pos[1] - b[1]) < 1.0);
    }

    /// The pieces of track that has to turn round for an end far behind its start may have no end: it is
    /// refused, on the map too, whichever way it is laid.
    #[test]
    #[ignore = "needs the original game"]
    fn track_to_an_end_far_behind_is_refused() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        for size in [0, 2] {
            an_end_far_behind_is_refused_on(World::load_layout(&install, "US_East", Layout { size, ..Layout::default() }).unwrap());
        }
    }

    fn an_end_far_behind_is_refused_on(world: World) {
        let k = world.spread();
        let far = |p: [f32; 2]| p.map(|x| x * k);
        let mut g = Game::new(world);
        g.players[0].cash = 100_000_000;
        let ground = |g: &Game, p: [f32; 2]| [p[0], p[1], crate::structures::surface(&g.world, p).0];
        let refused = |g: &Game, q: Result<Quote>| {
            let e = q.err().expect("no end to it");
            // which of the two comes first is up to the last digits, which differ between machines
            assert!(["Turn too sharp", "Overlaps Bridge"].contains(&e.to_string().as_str()), "{e}");
            assert!(!g.refused_plan(&e).is_empty());
        };
        for (start, h, end) in
            [([12_094.0, -12_464.0], -45.0f32, [-13_044.0, 12_265.0]), ([-12_971.0, -11_990.0], -129.0, [13_489.0, 18_571.0])]
        {
            refused(&g, g.quote_headed(ground(&g, far(start)), wrap(h.to_radians()), Target::Point(far(end))));
        }
        // on from the end of a line, back over all of the map
        let (a, b) = (far([11_000.0, -11_370.0]), far([12_094.0, -12_464.0]));
        let n = g.build_track_free(a, Target::Point(b)).unwrap();
        let end = [b[0] - 25_000.0 * k, b[1] + 25_000.0 * k];
        refused(&g, g.quote(n, Target::Point(end)));
        refused(&g, g.quote(n, Target::At(end, 300.0)));
        // the other way it goes straight there
        assert!(g.quote_free(b, Target::Point(end)).is_ok_and(|q| q.plan.len() == 5));
        // and to ends far off the map everything has an answer
        for i in 0..400 {
            let (h, far) = (i as f32 * 2.399, 3_000.0 * k * 1.012f32.powi(i));
            let to = Target::Point([far * h.cos(), far * h.sin()]);
            let _ = (g.quote(n, to), g.quote_free(a, to), g.quote_cut(0, 700.0, to), g.quote_headed(ground(&g, a), wrap(h * 1.7), to));
        }
    }

    /// A curve may turn less than 90° between any two samples ten apart.
    #[test]
    #[ignore = "needs the original game"]
    fn a_turn_needs_room() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let g = Game::new(World::load_us_east(&install).unwrap());
        let (start, dir) = g.dry_line(3_000.0).expect("dry ground");
        let h = dir[1].atan2(dir[0]);
        let z = crate::structures::surface(&g.world, start).0;
        let turn_back = |wide: f32| {
            let end = [start[0] - h.sin() * wide, start[1] + h.cos() * wide];
            g.net.quote_headed(&g.world, [start[0], start[1], z], h, Target::Turned(end, z, wrap(h + std::f32::consts::PI)), 1850, 0)
        };
        let sharp = turn_back(400.0).unwrap_err();
        assert_eq!(sharp.to_string(), "Turn too sharp");
        // what it would cost is known, and said when there is less in cash
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        assert!(g.too_dear(&sharp).is_none());
        let price = g.with_price(Err(sharp));
        g.players[0].cash = 1_000;
        assert!(price.is_err_and(|e| g.too_dear(&e).is_some_and(|q| matches!(q, [q] if q.total > 1_000 && q.plan.len() == 1))));
        assert_eq!(turn_back(480.0).unwrap().plan.len(), 1);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn track_over_water_gets_a_bridge() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        let a = g.city("Wilmington").unwrap();
        let s = g.build_station([a[0], a[1] - 500.0], 0.0).unwrap();
        let from = g.net.pieces[g.net.stations[s].piece].b;
        let start = g.net.nodes[from].pos;
        // straight ahead (east) until a dry point beyond water
        let mut target = None;
        let mut wet = false;
        for k in 1..60 {
            let p = [start[0] + k as f32 * 80.0, start[1]];
            if g.world.is_wet_at(p) {
                wet = true;
            } else if wet {
                target = Some([p[0] + 200.0, p[1]]);
                break;
            }
        }
        let target = target.expect("water east of Wilmington");
        let q = g.quote(from, Target::Point(target)).unwrap();
        eprintln!(
            "bridge quote: track {} earth {} bridges {} tunnels {} spans {:?}",
            q.track,
            q.earthworks,
            q.bridges,
            q.tunnels,
            q.plan[0].spans.iter().map(|s| (g.world.structures.bridges[s.ty].name.clone(), s.pieces.len(), s.cost)).collect::<Vec<_>>()
        );
        assert!(q.bridges > 0 && !q.plan[0].spans.is_empty());
        assert_eq!(q.total, q.track + q.earthworks + q.bridges + q.tunnels);
        // the Pratt patent: bridges at half their price
        let pratt = g.world.patents.iter().position(|p| p.kind == crate::events::BRIDGE_COST).unwrap();
        g.events.held.push(crate::events::Held { patent: pratt, owner: 0, left: 1 });
        let half = g.quote(from, Target::Point(target)).unwrap();
        assert_eq!((half.track, half.bridges), (q.track, (q.bridges / 2 + 999) / 1000 * 1000));
        g.events.held.clear();
        g.build_track(from, Target::Point(target)).unwrap();
        assert!(!g.net.pieces.last().unwrap().spans.is_empty());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn track_deep_underground_gets_a_tunnel() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        use crate::network::{Target, free_end_height, raise};
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        let (start, dir) = g.dry_line(3_000.0).expect("dry ground");
        let end = |k: f32| [start[0] + dir[0] * k, start[1] + dir[1] * k];
        // down, along and up again, each end lowered key press by key press
        let lower = |g: &Game, p: [f32; 2], depth: f32| {
            let ground = free_end_height(&g.world, p, None);
            let mut z = None;
            while z.unwrap_or(ground) > ground - depth {
                let next = raise(&g.world, p, z, -20.0);
                if z == Some(next) {
                    break;
                }
                z = Some(next);
            }
            z.unwrap()
        };
        let flat = g.quote_free(start, Target::Point(end(1_500.0))).unwrap();
        assert_eq!(flat.tunnels, 0);
        let z = lower(&g, end(1_500.0), 400.0);
        let deep = Target::At(end(1_500.0), z);
        let q = g.quote_free(start, deep).unwrap();
        assert!(q.tunnels > 0, "{q:?}");
        assert_eq!(q.total, q.track + q.earthworks + q.bridges + q.tunnels);
        let n = g.build_track_free(start, deep).unwrap();
        assert!((g.net.nodes[n].pos[2] - z).abs() < 1.0, "the next piece starts at that height");
        assert!(g.net.pieces.last().unwrap().spans.iter().any(|s| s.kind == crate::structures::Kind::Tunnel));
        // without a new height the next piece comes back to the ground
        let n = g.build_track(n, Target::Point(end(3_000.0))).unwrap();
        assert!((g.net.nodes[n].pos[2] - crate::structures::surface(&g.world, end(3_000.0)).0).abs() < 30.0);
        // far up in the air: a bridge
        let p = end(3_000.0);
        let up = raise(&g.world, p, None, 400.0);
        let q = g.quote_free(end(1_800.0), Target::At(p, up)).unwrap();
        assert!(q.bridges > 0, "{q:?}");
        // too steep
        let far = raise(&g.world, end(200.0), None, 400.0);
        assert!(g.quote_free(start, Target::At(end(200.0), far)).is_err());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_held_track_end_turns_with_the_disk() {
        use crate::network::disk_heading;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        let (a, d) = g.dry_line(1_500.0).expect("ground");
        let at = |k: f32| [a[0] + d[0] * k, a[1] + d[1] * k];
        let end = at(1_000.0);
        assert_eq!(disk_heading(end, [end[0] + 250.0, end[1]]), None, "outside the disk");
        for (off, want) in [([100.0, 0.0], 0.0), ([0.0, 100.0], 0.25), ([-100.0, 1.0], 0.5), ([0.0, -100.0], 0.75)] {
            let h = disk_heading(end, [end[0] + off[0], end[1] + off[1]]).unwrap() / std::f32::consts::TAU;
            assert!((h - want).abs() < 0.01, "{off:?}: {h}");
        }
        let h = d[1].atan2(d[0]) + 0.5;
        let z = g.world.height_at(end);
        let n = g.build_track_free(a, Target::Turned(end, z, h)).unwrap();
        let turn = (g.net.nodes[n].out - h).rem_euclid(std::f32::consts::TAU);
        assert!(turn < 0.01 || turn > 6.27, "the next piece goes on in the chosen direction");
        assert_eq!(g.net.open_ends(0).len(), 2);
        assert!(g.net.open_ends(1).is_empty());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_held_train_takes_the_free_branch() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        while !(g.trains[0].stations[1] == 1 && g.trains[0].state == TrainState::Running) {
            g.step();
        }
        // a passing loop: a switch, two ways of about the same length, a switch
        let dest = g.trains[0].stations[1];
        let route: Vec<_> = g.trains[0].route().to_vec();
        let long = (1..route.len() - 1)
            .max_by(|&a, &b| g.net.pieces[route[a].0].curve.length.total_cmp(&g.net.pieces[route[b].0].curve.length))
            .unwrap();
        let p = route[long].0;
        let (a, b, curve) = (g.net.pieces[p].a, g.net.pieces[p].b, g.net.pieces[p].curve.clone());
        let loop_piece = g.net.add_piece(a, b, curve);
        let t = &mut g.trains[0];
        assert!(t.clone().try_reroute(&g.net, 0, |_| true).is_none(), "nothing in the way");
        assert!(t.clone().try_reroute(&g.net, 0, |q| q != p && q != loop_piece) == Some(false), "both ways taken");
        assert!(t.try_reroute(&g.net, 0, |q| q != p) == Some(true));
        assert!(t.route().iter().any(|r| r.0 == loop_piece) && t.route().iter().all(|r| r.0 != p));
        assert_eq!(t.platform(&g.net), g.net.stations[dest].piece);
    }

    /// Round a ring of track a train goes again while the way out is taken, but it never has more
    /// than one such round ahead: every try to go another way added one.
    #[test]
    #[ignore = "needs the original game"]
    fn a_held_train_plans_one_round_at_a_time() {
        use crate::network::Curve;
        use std::f32::consts::PI;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        while !(g.trains[0].stations[1] == 1 && g.trains[0].state == TrainState::Running) {
            g.step();
        }
        let length = |g: &Game, r: (usize, bool)| g.net.pieces[r.0].curve.length;
        let route = g.trains[0].route().to_vec();
        let long = route[1..route.len() - 1].iter().copied().max_by(|&a, &b| length(&g, a).total_cmp(&length(&g, b))).unwrap();
        let node = g.split_track(long.0, length(&g, long) * 0.5).unwrap();
        // the piece up to the cut, the one after it, and a ring from the cut back to the start of the first
        let route = g.trains[0].route().to_vec();
        let end = |g: &Game, r: (usize, bool)| if r.1 { g.net.pieces[r.0].b } else { g.net.pieces[r.0].a };
        let k = route.iter().position(|&r| end(&g, r) == node).unwrap();
        let (into, out) = (route[k], route[k + 1]);
        let from = if into.1 { g.net.pieces[into.0].a } else { g.net.pieces[into.0].b };
        let along = |g: &Game, r: (usize, bool), t: f32| {
            if r.1 { g.net.pieces[r.0].curve.heading(t) } else { g.net.pieces[r.0].curve.heading(1.0 - t) + PI }
        };
        let (h0, h1, a, b) = (along(&g, into, 0.0), along(&g, into, 1.0), g.net.nodes[from].pos, g.net.nodes[node].pos);
        let back = h1 + PI;
        let far = [(a[0] + b[0]) / 2.0 - h1.sin() * 3_000.0, (a[1] + b[1]) / 2.0 + h1.cos() * 3_000.0, b[2]];
        let turn = g.net.add_node(far, back);
        let there = g.net.add_piece(node, turn, Curve::new(b, h1, far, back).unwrap());
        let home = g.net.add_piece(turn, from, Curve::new(far, back, a, h0).unwrap());
        let rounds = |g: &Game| g.trains[0].route().iter().filter(|r| r.0 == there).count();
        let try_it = |g: &mut Game, at: usize| {
            let net = &g.net;
            g.trains[0].try_reroute(net, at, |q| q != out.0)
        };
        let at = g.trains[0].route_index(g.trains[0].dist);
        assert!(at < k);
        for (ahead, changed) in [(1, true), (1, false), (1, false)] {
            assert!(try_it(&mut g, at) == Some(changed));
            assert_eq!(rounds(&g), ahead);
        }
        // on that round it may plan the next one
        let on = g.trains[0].route().iter().position(|r| r.0 == home).unwrap();
        for (all, changed) in [(2, true), (2, false)] {
            assert!(try_it(&mut g, on) == Some(changed));
            assert_eq!(rounds(&g), all);
        }
        // and once the way out is free it goes as planned
        assert!(g.trains[0].clone().try_reroute(&g.net, on, |_| true).is_none());
    }

    /// A new train goes to its place at its first stop only when there is something to take on; at
    /// the next one it is in its place already.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_train_without_cars_takes_them_on_where_it_halts() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        g.trains[0].plan[1].cars = vec![0, 0];
        steps_until(&mut g, |t| t.arrivals > 0 && t.turned && t.speed == 0.0);
        let at = g.trains[0].dist;
        steps_until(&mut g, |t| t.cars.len() == 2);
        assert_eq!(g.trains[0].dist, at);
    }

    /// A new engine is put down facing north, and its first step feels the whole turn from there.
    #[test]
    #[ignore = "needs the original game"]
    fn a_new_train_turns_from_the_north() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        steps_until(&mut g, |t| t.speed > 0.0);
        let t = &g.trains[0];
        let off = (t.heading.unwrap() - std::f32::consts::FRAC_PI_2).rem_euclid(std::f32::consts::TAU);
        let turn = off.min(std::f32::consts::TAU - off);
        assert!(turn > 0.1 && (t.turning - turn * 0.008).abs() < 1e-4, "{} after a turn of {turn}", t.turning);
    }

    /// London's river is no place for a depot, not even on a bridge (version 1.1).
    #[test]
    #[ignore = "needs the original game"]
    fn no_depot_in_the_water_by_london() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let w = World::load_layout(&install, "UK", Default::default()).unwrap();
        let c = w.cities.iter().position(|c| c.name == "London").unwrap();
        let (at, net) = (w.cities[c].pos, Network::default());
        let (mut wet, mut dry) = (0, 0);
        for k in 0..400 {
            let p = [at[0] + ((k % 20) as f32 - 9.5) * 100.0, at[1] + ((k / 20) as f32 - 9.5) * 100.0];
            let r = net.check_serves(&w, p, 0);
            if w.in_water(p) {
                assert_eq!(r.unwrap_err().to_string(), "Cannot place in the water.");
                wet += 1;
            } else if r.is_ok_and(|s| s == Serves::City(c)) {
                dry += 1;
            }
        }
        assert!(wet > 0 && dry > 0, "{wet} places in the water, {dry} on land");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_station_snaps_to_the_track_and_trains_stop_there() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        let a = g.city("Dover").unwrap();
        assert!(g.station_spot(a).is_none(), "the first station stands free");
        g.demo("Wilmington", "Dover").unwrap();
        // a third city's station cannot be put there: the line only reaches the two
        let spot = g.station_spot(a).unwrap();
        assert!(g.check_station_spot(&spot).is_err(), "Dover has its depot");
        // an annex on the line, where one is near enough
        let (pieces, n) = (g.net.pieces.len(), g.world.industries.len());
        let line = (0..g.net.pieces.len()).find(|&p| !g.net.is_station_piece(p)).unwrap();
        let m = g.net.pieces[line].curve.point(0.5);
        let i = (0..n)
            .find(|&i| g.world.industries[i].city.is_none() && g.world.industry_types[g.world.industries[i].ty].name == "Coal Mine")
            .unwrap();
        g.world.industries[i].pos = [m[0] + 150.0, m[1]];
        g.buy_train(0, 1, &[0, 1]).unwrap();
        let spot = g.station_spot([m[0], m[1]]).unwrap();
        assert_eq!(g.check_station_spot(&spot).unwrap(), Serves::Industry(i));
        let s = g.build_station_at(&spot).unwrap();
        assert_eq!(g.net.pieces.len(), pieces, "the station is a point on the line, which stays whole");
        let near = crate::network::nearest_point(&g.net.pieces[line].curve, [m[0], m[1]]).0;
        let (spot, m) = (g.net.pieces[line].curve.point(near), g.net.station_centre(s));
        assert!((spot[0] - m[0]).hypot(spot[1] - m[1]) < 1.0, "at the nearest place of the track: {spot:?}, {m:?}");
        assert!(g.net.route(0, 1).is_some() && g.net.route(0, s).is_some() && g.net.route(s, 1).is_some());
        for _ in 0..3000 {
            g.step();
        }
        assert!(g.trains[0].arrivals >= 2, "the line still runs through the new station");
        let coal = g.world.goods.iter().position(|x| x.name == "Coal").unwrap();
        g.buy_train(0, s, &[coal]).unwrap();
        for _ in 0..3000 {
            g.step();
        }
        assert!(g.trains[1].arrivals >= 2, "trains stop at the new station");
        // the line is cut beside the station, on both sides and as trains come and go: the
        // station stays where it is, no train jumps and both go on
        for _ in 0..4 {
            for side in [-1.0, 1.0] {
                let p = g.net.stations[s].piece;
                let (arc, len) = (g.net.stop_arc(s, p), g.net.pieces[p].curve.length);
                let at = arc + side * 70.0;
                if at > 64.0 && at < len - 64.0 {
                    let was: Vec<_> = g.trains.iter().map(|t| t.pose(&g.net, t.dist).0).collect();
                    g.split_track(p, at).unwrap();
                    for (t, w) in g.trains.iter().zip(was) {
                        let q = t.pose(&g.net, t.dist).0;
                        assert!((q[0] - w[0]).hypot(q[1] - w[1]) < 40.0, "{w:?} -> {q:?}");
                    }
                }
                let c = g.net.station_centre(s);
                assert!((c[0] - m[0]).hypot(c[1] - m[1]) < 1.0);
                for _ in 0..37 {
                    g.step();
                }
            }
        }
        let before: Vec<_> = g.trains.iter().map(|t| t.arrivals).collect();
        for _ in 0..2000 {
            g.step();
        }
        assert!(g.trains[1].arrivals >= before[1] + 2);
        // the short shuttle hardly ever leaves the block; without it the other train runs on
        g.trains.remove(1);
        for _ in 0..4000 {
            g.step();
        }
        assert!(g.trains[0].arrivals >= before[0] + 2);
    }

    /// Two annexes dropped on one piece of a line: it stays whole and serves both. Trains run along
    /// it from one stop to the other and past them, also when it is cut between them, and it takes
    /// both annexes with it.
    #[test]
    #[ignore = "needs the original game"]
    fn one_track_serves_several_stations() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let set_up = || {
            let mut g = Game::new(World::load_us_east(&install).unwrap());
            g.players[0].cash = 10_000_000;
            g.demo("Wilmington", "Dover").unwrap();
            let line =
                (0..g.net.pieces.len()).max_by(|&a, &b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length)).unwrap();
            let (curve, pieces) = (g.net.pieces[line].curve.clone(), g.net.pieces.len());
            let rural: Vec<usize> = (0..g.world.industries.len()).filter(|&i| g.world.industries[i].city.is_none()).collect();
            for &i in &rural {
                (g.world.industries[i].pos, g.world.industries[i].lot) = ([-13_000.0; 2], None);
            }
            // (a second train halts 1.5 engine lengths short of the track's end while another goes first)
            let s = [(0.3, 0.15, rural[0]), (0.7, 0.85, rural[1])].map(|(t, by, i)| {
                let (m, by) = (curve.point(t), curve.point(by));
                g.world.industries[i].pos = [by[0] + 150.0, by[1]];
                let spot = g.station_spot([m[0], m[1]]).unwrap();
                let (serves, at) = (g.check_station_spot(&spot).unwrap(), curve.point_at(spot.arc));
                // (without the signals of a player's station, which cut the line)
                let s = g.station_on(spot.piece, at, serves, spot.flip).unwrap();
                g.station_added(s);
                s
            });
            assert_eq!((g.net.pieces.len(), g.net.stations_on(line)), (pieces, s.to_vec()));
            assert_eq!(g.net.pieces[line].curve.point(0.5), curve.point(0.5), "its shape stays");
            (g, line, s)
        };
        let (mut g, line, s) = set_up();
        assert_eq!(g.net.route(s[0], s[1]).unwrap(), [(line, true)]);
        assert_eq!(g.net.route(s[1], s[0]).unwrap(), [(line, false)]);
        let e = g.usual_engine().unwrap();
        g.buy_train_route(e.clone(), &s, &[]).unwrap();
        let long = g.net.pieces[line].curve.length;
        let run = |g: &mut Game, cut: bool| {
            let before: Vec<u32> = g.trains.iter().map(|t| t.arrivals).collect();
            for _ in 0..12_000 {
                g.step();
                for t in g.trains.iter().filter(|t| t.serving.is_some() && !t.turned) {
                    // with no cars to load at an annex its engine stands on the stop point, which is
                    // as far off the building as the curve's parameter is off the arc, and keeps its
                    // share of the first half of cut track
                    let to = t.stations[1];
                    let annex = matches!(g.net.stations[to].serves, Serves::Industry(_));
                    let (back, near) = if annex { (t.engine.front, 0.024 * long) } else { (t.length() * 0.5, 150.0) };
                    let on = g.net.stations[to].piece;
                    let c = if annex { g.net.pieces[on].curve.point_at(g.net.stop_arc(to, on)) } else { g.net.station_centre(to) };
                    let m = g.net.station_centre(to);
                    assert!(cut || (c[0] - m[0]).hypot(c[1] - m[1]) < 10.0 || !annex);
                    let q = t.pose(&g.net, t.dist - back).0;
                    assert!((q[0] - c[0]).hypot(q[1] - c[1]) < near, "{q:?} at {c:?}, stops {:?}", t.stations);
                }
            }
            g.trains.iter().zip(before).map(|(t, b)| t.arrivals - b).collect::<Vec<_>>()
        };
        let calls = run(&mut g, false);
        assert!(calls[0] >= 4, "{calls:?}");
        // (one that shuttles between them never leaves the block to another)
        g.trains.clear();
        g.buy_train_route(e, &[0, s[0], s[1], 1, s[1], s[0]], &[]).unwrap();
        let calls = run(&mut g, false);
        assert!(calls[0] >= 4, "{calls:?}");
        let new = g.net.pieces.len();
        g.split_track(line, g.net.pieces[line].curve.length * 0.5).unwrap();
        assert_eq!(s.map(|s| g.net.stations[s].piece), [line, new]);
        assert_eq!(g.net.stations_on(line), [s[0]]);
        let calls = run(&mut g, true);
        assert!(calls[0] >= 4, "{calls:?}");
        // with no trains the line can go
        let (mut g, line, _) = set_up();
        let (back, cash) = (g.track_refund(line), g.players[0].cash);
        assert_eq!(g.delete_track(line).unwrap(), back);
        assert_eq!((g.net.stations.len(), g.players[0].cash), (2, cash + back));
    }

    /// Ten stops with three platforms each and no way to the last: given up quickly.
    #[test]
    fn a_long_loop_with_no_way_is_given_up_quickly() {
        use crate::network::Curve;
        let mut net = Network::default();
        let mut x = 0.0;
        let mut node = net.add_node([0.0; 3], 0.0);
        for s in 0..10 {
            // the tenth stands apart
            if s == 9 {
                node = net.add_node([x, 9000.0, 0.0], 0.0);
            }
            let y0 = net.nodes[node].pos[1];
            let end = net.add_node([x + 1500.0, y0, 0.0], 0.0);
            let tracks: Vec<usize> = [0.0, 1.0, 2.0]
                .iter()
                .map(|&k| net.add_piece(node, end, Curve::new([x, y0, k], 0.0, [x + 1500.0, y0, k], 0.0).unwrap()))
                .collect();
            net.stations.push(crate::network::Station {
                extra: tracks[1..].to_vec(),
                ..crate::network::Station::new("", tracks[0], Serves::City(0))
            });
            (x, node) = (x + 1500.0, end);
        }
        let t0 = std::time::Instant::now();
        let stops: Vec<usize> = (1..10).chain([0]).collect();
        assert!(net.plan_stops(0, net.stations[0].piece, &stops, &[]).is_none());
        assert!(net.plan_stops(0, net.stations[0].piece, &[1, 2, 3, 4, 5, 6, 7, 8, 0], &[]).is_some());
        assert!(t0.elapsed().as_millis() < 500, "{:?}", t0.elapsed());
    }

    /// A train longer than 320 stops with its middle on a station that has enough track past it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_long_train_stops_centred_on_the_station() {
        use crate::network::Curve;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        let mut t = {
            g.buy_train(0, 1, &[pass; 8]).unwrap();
            g.trains[0].clone()
        };
        while t.cars.len() < 8 {
            g.step();
            t = g.trains[0].clone();
            assert!(g.ticks < 3000, "{} cars", t.cars.len());
        }
        let mut net = Network::default();
        let n = [0.0, 3000.0, 8000.0].map(|x| net.add_node([x, 0.0, 0.0], 0.0));
        let far = |a: f32, b: f32| Curve::new([a, 0.0, 0.0], 0.0, [b, 0.0, 0.0], 0.0).unwrap();
        let a = net.add_piece(n[0], n[1], far(0.0, 3000.0));
        let b = net.add_piece(n[1], n[2], far(3000.0, 8000.0));
        for (piece, x) in [(a, 1000.0), (b, 6000.0)] {
            net.stations
                .push(crate::network::Station { moved: Some([x, 0.0, 0.0]), ..crate::network::Station::new("", piece, Serves::City(0)) });
        }
        let (mut net2, len) = (net, t.length());
        assert!(len > 400.0, "{len}");
        let (ahead, left) = {
            t.route_for_test(vec![(a, true), (b, true)], &net2);
            (t.limit, t.total())
        };
        let by = 3000.0 + net2.stop_arc(1, b);
        assert!((by - 6000.0).abs() < 30.0, "by the station, {by}");
        let at = 3000.0 + net2.stop_on_way(1, b);
        assert!(
            (ahead - len * 0.5 - (2.0 * t.engine.front - t.engine.loco_len) - at).abs() < 5.0,
            "head {ahead}, train {len}, track {left}"
        );
        // the same where that piece of track ends soon and another goes on from it, but not past a signal
        let n = net2.add_node([6100.0, 0.0, 0.0], 0.0);
        net2.nodes[net2.pieces[b].b].pieces.clear();
        net2.nodes[n].pieces.push(b);
        (net2.pieces[b].b, net2.pieces[b].curve) = (n, far(3000.0, 6100.0));
        let end = net2.add_node([8000.0, 0.0, 0.0], 0.0);
        let c = net2.add_piece(n, end, far(6100.0, 8000.0));
        t.route_for_test(vec![(a, true), (b, true)], &net2);
        assert_eq!((t.route().last(), t.platform(&net2)), (Some(&(c, true)), b));
        assert!((t.limit - ahead).abs() < 60.0, "head {} for {ahead}", t.limit);
        net2.nodes[n].signal = true;
        t.route_for_test(vec![(a, true), (b, true)], &net2);
        assert_eq!(t.route().len(), 2);
        assert!((t.limit - 6050.0).abs() < 60.0, "{}", t.limit);
        // but past it when the next leg leads that way, over 2000 of its track
        let mut on = vec![end];
        for x in [8200.0, 8400.0, 12000.0] {
            let next = net2.add_node([x, 0.0, 0.0], 0.0);
            let from = net2.nodes[on[on.len() - 1]].pos[0];
            net2.add_piece(on[on.len() - 1], next, far(from, x));
            on.push(next);
        }
        on.iter().for_each(|&n| net2.nodes[n].signal = true);
        net2.stations
            .push(crate::network::Station { moved: Some([10000.0, 0.0, 0.0]), ..crate::network::Station::new("", c + 3, Serves::City(0)) });
        (t.stops, t.leg) = (vec![0, 1, 2], 1);
        t.loop_plan.clear();
        t.route_for_test(vec![(a, true), (b, true)], &net2);
        assert_eq!(t.route(), [a, b, c, c + 1].map(|p| (p, true)));
        assert_eq!((t.platform(&net2), t.way_end(&net2)), (b, 1));
        assert!((t.limit - ahead).abs() < 60.0, "head {} for {ahead}", t.limit);
        let same = (t.route().to_vec(), t.limit);
        t.measure(&net2);
        assert_eq!((t.route().to_vec(), t.limit), same);
        // not where it turns, nor at the end of its loop
        for (stops, leg) in [(vec![2, 1, 0], 1), (vec![1, 2, 0], 0)] {
            (t.stops, t.leg) = (stops, leg);
            t.loop_plan.clear();
            t.route_for_test(vec![(a, true), (b, true)], &net2);
            assert_eq!(t.route().len(), 2, "leg {leg}");
        }
        // under way to where it turned: a stop beyond that one, then none again with the head short of the signal
        (t.stops, t.leg, t.plan) = (vec![0, 1], 1, vec![StopPlan::default(); 2]);
        t.loop_plan.clear();
        t.route_for_test(vec![(a, true), (b, true)], &net2);
        t.dist = 4000.0;
        t.state = crate::train::TrainState::Running;
        assert!((t.limit - 6050.0).abs() < 60.0, "{}", t.limit);
        (g.net, g.trains) = (net2, vec![t]);
        assert_eq!(g.set_route(0, &[0, 1, 2], &vec![StopPlan::default(); 3]).unwrap(), 0);
        let t = &mut g.trains[0];
        assert_eq!((t.route(), t.limit, t.dist), (&same.0[..], same.1, 4000.0));
        t.dist = 6099.0;
        assert_eq!(g.set_route(0, &[0, 1], &vec![StopPlan::default(); 2]).unwrap(), 0);
        let t = &g.trains[0];
        assert_eq!((t.route().len(), t.dist), (2, t.limit), "put back to its place");
        assert!((t.limit - 6050.0).abs() < 60.0, "{}", t.limit);
    }

    /// A train of a saved game of the original: a 2-8-0 with two oil cars that has left
    /// them at the refinery and turned there, 745.4736 on at 48.1181.
    #[test]
    #[ignore = "needs the original game"]
    fn a_saved_train_sets_off_as_in_the_original() {
        use crate::network::Curve;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let w = World::load_us_east(&install).unwrap();
        let mut net = Network::default();
        let ends: [([f32; 3], f32, [f32; 3], f32); 4] = [
            ([-3254.989, -4257.481, 778.445], 5.776551, [-2936.281, -4495.577, 774.302], 5.513795),
            ([-3987.639, -3676.949, 780.000], 5.498363, [-3254.989, -4257.481, 778.445], 5.776551),
            ([-3987.639, -3676.949, 780.000], 2.356771, [-4423.466, -3366.604, 831.604], 2.646199),
            ([-4423.466, -3366.604, 831.604], 2.646199, [-5176.555, -3063.997, 924.000], 2.857904),
        ];
        for &(a, h, b, h1) in &ends {
            let (n0, n1) = (net.add_node(a, h), net.add_node(b, h1));
            net.add_piece(n0, n1, Curve::new(a, h, b, h1).unwrap());
        }
        for piece in [3, 1] {
            net.stations.push(crate::network::Station::new("", piece, Serves::City(0)));
        }
        let lens: Vec<f32> = net.pieces.iter().map(|p| p.curve.length).collect();
        assert!((lens[0] - 398.678).abs() < 0.01 && (lens[1] - 937.073).abs() < 0.01, "{lens:?}");
        let mut g = Game::new(w);
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let oil = g.world.goods.iter().position(|x| x.name == "Oil").unwrap();
        let heavy = g.world.engines.iter().position(|e| e.name.contains("Consolidation")).unwrap();
        g.buy_train(0, 1, &[oil; 2]).unwrap();
        let mut t = g.trains[0].clone();
        t.engine = g.world.engines[heavy].clone();
        t.cars = vec![crate::economy::Car::empty(oil); 2];
        let stop = 729.409;
        let (total, past) = (lens.iter().sum::<f32>(), t.length() * 0.5 - (t.engine.loco_len - t.engine.front));
        t.replay_for_test(
            &net,
            [vec![(3, false), (2, false), (1, true), (0, true)], vec![(0, false), (1, false), (2, true), (3, true)]],
            total - stop + past,
        );
        (t.counter, t.mods) = (12_213, [0.75; 3]);
        let (mut best, start) = ((f32::MAX, 0.0), stop + t.engine.front);
        for _ in 0..30 {
            t.step(&net);
            let off = (t.dist - start - 745.4736).abs();
            if off < best.0 {
                best = (off, t.speed);
            }
        }
        assert!(best.0 < 0.01 && (best.1 - 48.1181).abs() < 0.001, "{best:?}");
    }

    /// A game of the original played over again, with four of its saves to go by: one Passengers car
    /// from Dover to Wilmington and back, bought in April 1831. Cash, price of the shares, date and
    /// the train's place and speed are the saves' own. (They are of version 1.0, which puts the
    /// stop points on other samples of the track and starts the platform at slightly other heights.)
    #[test]
    #[ignore = "needs the original game"]
    fn a_game_of_the_original_goes_the_same_way_again() {
        use crate::network::{Curve, Stand};
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let layout = crate::landscape::Layout::original(0x29E1_300E);
        let mut g = Game::new(World::load_layout(&install, "US_East", layout).unwrap());
        g.set_difficulty(1);
        g.start_cities(g.world.cities.iter().position(|c| c.name == "Dover"));
        g.wait_for_player();
        for _ in 0..10 {
            g.step();
        }
        let ends = [
            ([-1363.964f32, -5225.181, 702.069], 1.815111),
            ([-1229.595, -3554.432, 695.191], 1.257095),
            ([-860.188, -2671.988, 692.319], 1.100351),
        ];
        let off = |n: &crate::network::Node| (n.pos[0] - ends[0].0[0]).hypot(n.pos[1] - ends[0].0[1]);
        let mut from = (0..g.net.nodes.len()).min_by(|&a, &b| off(&g.net.nodes[a]).total_cmp(&off(&g.net.nodes[b]))).unwrap();
        assert!(off(&g.net.nodes[from]) < 0.01);
        let mut line = 0;
        for w in ends.windows(2) {
            let to = g.net.add_node(w[1].0, w[1].1);
            line = g.net.add_piece(from, to, Curve::new(w[0].0, w[0].1, w[1].0, w[1].1).unwrap());
            from = to;
        }
        g.spend("Track".into(), 91_000).unwrap();
        let stop = 744.590 / 957.330;
        let curve = &g.net.pieces[line].curve;
        let at = curve.point(stop);
        let spot = StationSpot { piece: line, arc: curve.arc_at(stop), at: [at[0], at[1]], heading: curve.heading(stop), flip: false };
        let there = g.build_station_at(&spot).unwrap();
        for (station, piece, t) in [(0, 0, 0.5), (there, line, stop)] {
            g.net.stations[station].stands = vec![Stand { piece, t, at: g.net.pieces[piece].curve.point(t) }];
        }
        for _ in 0..241 {
            g.step();
        }
        let passengers = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        let engine = g.world.engines.iter().position(|e| e.name.contains("Grasshopper")).unwrap();
        g.buy_train_with(engine, 0, there, &[passengers]).unwrap();
        assert_eq!(g.players[0].cash, 339_000);
        for (age, date, cash, price, run) in [
            (157, (1832, 1, 15), 373_500, 20.015_551, None),
            (223, (1832, 6, 1), 414_500, 20.158_918, Some((3_637.0137, 29.9852))),
            (332, (1832, 12, 14), 490_000, 20.591_11, Some((1_139.9562, 23.0943))),
            (578, (1834, 4, 4), 591_500, 21.825_989, Some((1_037.5897, 27.7581))),
        ] {
            while g.trains[0].counter < age {
                g.step();
            }
            let (c, t) = (&g.calendar, &g.trains[0]);
            assert_eq!(((c.year, c.month, c.subtick), g.players[0].cash), (date, cash), "age {age}");
            assert!((g.companies[0].price - price).abs() < 2e-6, "age {age}: {}", g.companies[0].price);
            if let Some((place, speed)) = run {
                let (d, v) = (t.dist - t.engine.front, t.speed);
                assert!((d - place).abs() < 0.01 && (v - speed).abs() < 1e-3, "age {age}: {d} {v}");
            }
        }
    }

    /// Cutting the platform under a train, whatever it is doing there, neither moves nor stops it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_platform_can_be_cut_under_a_train() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        g.buy_train(0, 1, &[pass; 4]).unwrap();
        let save = std::env::temp_dir().join(format!("smr-cut-platform-{}.json", std::process::id()));
        for wait in (0..1200).step_by(149) {
            for _ in 0..149 {
                g.step();
            }
            g.save_game(&save).unwrap();
            for (st, side) in [(0, -90.0), (0, 90.0), (1, -90.0), (1, 90.0)] {
                let mut h = Game::load_game(World::load_us_east(&install).unwrap(), &save).unwrap();
                let p = h.net.stations[st].piece;
                let w = h.trains[0].pose(&h.net, h.trains[0].dist).0;
                h.split_track(p, h.net.stop_arc(st, p) + side).unwrap();
                let q = h.trains[0].pose(&h.net, h.trains[0].dist).0;
                assert!((q[0] - w[0]).hypot(q[1] - w[1]) < 40.0, "{wait} {st} {side}: {w:?} -> {q:?}");
                let b = h.trains[0].arrivals;
                for _ in 0..1500 {
                    h.step();
                }
                assert!(h.trains[0].arrivals >= b + 2, "{wait} {st} {side}");
            }
        }
        let _ = std::fs::remove_file(save);
    }

    /// A train that has turned round at the end of its loop stands where the turn put it, not where
    /// one that comes in would, until it leaves: cutting the track ahead does not move it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_turned_train_waits_where_it_stands() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let pass = g.world.goods.iter().position(|x| x.name == "Passengers").unwrap();
        g.buy_train(0, 1, &[pass; 4]).unwrap();
        steps_until(&mut g, |t| t.leaves && t.loop_ends());
        // (it would stand so for longer than this step with another train in the block ahead)
        g.trains[0].leaves = false;
        g.let_go(0);
        let t = &g.trains[0];
        assert!(t.stays && t.serving.is_none());
        let mut u = t.clone();
        u.stays = false;
        u.measure(&g.net);
        assert!((u.limit - t.limit).abs() > 1.0, "{} {}", u.limit, t.limit);
        let (was, far) = (t.pose(&g.net, t.dist).0, t.route().last().unwrap().0);
        g.split_track(far, g.net.pieces[far].curve.length * 0.5).unwrap();
        let t = &g.trains[0];
        let now = t.pose(&g.net, t.dist).0;
        assert!((now[0] - was[0]).hypot(now[1] - was[1]) < 0.1 && t.limit == t.dist, "{was:?} {now:?}");
        let b = t.arrivals;
        for _ in 0..3000 {
            g.step();
        }
        assert!(g.trains[0].arrivals >= b + 2 && !g.trains[0].stays);
    }

    /// Looking at track from the middle of a line leaves the line whole; only building cuts it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_good_has_makers_and_takers() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let g = Game::new(World::load_us_east(&install).unwrap());
        let coal = g.world.goods.iter().position(|x| x.name == "Coal").unwrap();
        let (makers, takers) = g.good_places(coal);
        assert!(!makers.is_empty() && !takers.is_empty());
        assert!(makers.iter().all(|p| !takers.contains(p)));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_junction_is_cut_only_when_built() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let line = (0..g.net.pieces.len()).find(|&p| !g.net.is_station_piece(p)).unwrap();
        let (c, pieces) = (g.net.pieces[line].curve.clone(), g.net.pieces.len());
        let (p, h) = (c.point(0.5), c.heading(0.5));
        let to = Target::Point([p[0] + 900.0 * (h + 0.4).cos(), p[1] + 900.0 * (h + 0.4).sin()]);
        let cost = g.quote_cut(line, c.length * 0.5, to).unwrap().total;
        assert_eq!(g.net.pieces.len(), pieces);
        g.players[0].cash = cost - 1;
        assert!(g.build_track_cut(line, c.length * 0.5, to).is_err());
        assert_eq!(g.net.pieces.len(), pieces, "too dear: nothing is cut");
        g.players[0].cash = cost;
        g.build_track_cut(line, c.length * 0.5, to).unwrap();
        assert_eq!(g.players[0].cash, 0, "the price shown is the price paid");
        assert!(g.net.pieces.len() >= pieces + 2);
    }

    /// The cut makes the ground anew, and what is left of a branch would cost more or less then.
    #[test]
    #[ignore = "needs the original game"]
    fn a_branch_costs_what_was_shown() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 1_000_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let mut laid = 0;
        for k in 0..60 {
            let Some(p) = (0..g.net.pieces.len())
                .cycle()
                .skip(k * 7)
                .take(g.net.pieces.len())
                .find(|&p| !g.net.is_station_piece(p) && g.net.pieces[p].curve.length > 300.0)
            else {
                break;
            };
            let c = g.net.pieces[p].curve.clone();
            let s = c.length * (0.25 + 0.05 * (k % 11) as f32);
            let (at, h) = (c.point_at(s), c.heading(c.t_at(s)) + 0.9 - 0.3 * (k % 7) as f32);
            let to = Target::Point([at[0] + 1200.0 * h.cos(), at[1] + 1200.0 * h.sin()]);
            let Ok(q) = g.quote_cut(p, s, to) else { continue };
            let cash = g.players[0].cash;
            g.build_track_cut(p, s, to).unwrap();
            let n = q.plan.len() as i64;
            assert_eq!(cash - g.players[0].cash, q.total / n * n, "branch {k}");
            laid += 1;
        }
        assert!(laid > 10, "{laid} laid");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn junction_branch_routes_to_a_third_station() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0, 1]).unwrap();
        // split the line in the middle and branch off sideways
        let line = (0..g.net.pieces.len()).find(|&p| !g.net.is_station_piece(p)).unwrap();
        let len = g.net.pieces[line].curve.length;
        let before = g.net.pieces.len();
        let node = g.split_track(line, len * 0.5).unwrap();
        assert_eq!(g.net.pieces.len(), before + 1, "the piece is split in two");
        assert!(g.net.route(0, 1).is_some(), "line still connected after the split");
        let p = g.net.nodes[node].pos;
        let h = g.net.nodes[node].out;
        let side = [p[0] + (h + 0.5).cos() * 900.0, p[1] + (h + 0.5).sin() * 900.0];
        g.build_track(node, Target::Point(side)).unwrap();
        assert_eq!(g.net.nodes[node].pieces.len(), 3, "trunk + two branches");
        assert!(g.net.nodes[node].signal, "junctions get a signal");
        for _ in 0..3000 {
            g.step();
        }
        assert!(g.trains[0].arrivals >= 2, "train keeps shuttling over the split line");
    }

    /// Wilmington (station 0) and Dover (1) and a third stop, all on one line.
    fn line_of_three() -> (Game, usize) {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let far = on_to_a_third(&mut g);
        (g, far)
    }

    /// A third station, on from the end of the track at Dover.
    fn on_to_a_third(g: &mut Game) -> usize {
        let dover = g.city("Dover").unwrap();
        let mut cities: Vec<(f32, String, [f32; 2])> = g
            .world
            .cities
            .iter()
            .filter(|c| c.name != "Dover" && c.name != "Wilmington")
            .map(|c| (((c.pos[0] - dover[0]).powi(2) + (c.pos[1] - dover[1]).powi(2)).sqrt(), c.name.clone(), c.pos))
            .collect();
        cities.sort_by(|a, b| a.0.total_cmp(&b.0));
        let free = g.net.pieces[g.net.stations[1].piece].b;
        for (_, name, pos) in cities.iter().take(4) {
            let mut trial = Game { world: g.world.clone(), net: g.net.clone(), trains: Vec::new(), ..Game::new(g.world.clone()) };
            trial.players[0].cash = g.players[0].cash;
            let p = trial.net.nodes[free].pos;
            let h = wrap((pos[1] - p[1]).atan2(pos[0] - p[0]));
            let at = [pos[0] - h.cos() * 500.0, pos[1] - h.sin() * 500.0];
            let Ok(s) = trial.build_station(at, h) else { continue };
            let end = trial.net.pieces[trial.net.stations[s].piece].a;
            if trial.build_track(free, Target::Node(end)).is_ok() {
                eprintln!("third stop {name}");
                assert_eq!(g.build_station(at, h).unwrap(), s);
                g.build_track(free, Target::Node(end)).unwrap();
                return s;
            }
        }
        panic!("no third city reachable from Dover")
    }

    #[test]
    #[ignore = "needs the original game"]
    fn goods_nobody_on_the_route_buys_are_told() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let named = |g: &Game, n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        let (pax, coal) = (named(&g, "Passengers"), named(&g, "Coal"));
        let plan = |a: &[usize], b: &[usize]| [a, b].map(|c| StopPlan { cars: c.to_vec(), wait_full: false });
        assert!(g.undelivered(&[0, 1], &plan(&[pax], &[pax])).is_empty());
        assert_eq!(g.undelivered(&[0, 1], &plan(&[pax, coal], &[pax, coal, coal])), [coal]);
        // from the mine to the works; picked up only where it is sold it goes nowhere
        let (mine, works, good) = g.demo_freight(None).unwrap();
        assert!(g.undelivered(&[mine, works], &plan(&[good], &[good])).is_empty());
        assert!(g.undelivered(&[works, mine], &plan(&[good], &[good])).is_empty());
        assert_eq!(g.undelivered(&[mine, works], &plan(&[], &[good])), [good]);
        assert_eq!(g.undelivered(&[mine, 0], &plan(&[good], &[good])), [good]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn three_stop_route_visits_every_stop() {
        let (mut g, c) = line_of_three();
        let t = g.buy_train_route(0, &[0, 1, c], &[0, 1]).unwrap();
        let mut seen = Vec::new();
        for _ in 0..40_000 {
            g.step();
            let at = g.trains[t].stations[1];
            if matches!(g.trains[t].state, crate::train::TrainState::Stopped(_))
                && seen.last() != Some(&at)
                && g.trains[t].arrivals > seen.len() as u32
            {
                seen.push(at);
            }
            if seen.len() >= 4 {
                break;
            }
        }
        assert_eq!(seen, vec![1, c, 0, 1], "loops Wilmington -> Dover -> third -> Wilmington");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn two_trains_share_a_single_line() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let signals = g.net.nodes.iter().filter(|n| n.signal).count();
        assert_eq!(signals, 2, "one signal 750 out from each station");
        let blocks = g.net.blocks();
        assert_eq!(blocks.iter().max().unwrap() + 1, 3, "station, line, station");
        let a = g.buy_train(0, 1, &[0, 1]).unwrap();
        let b = g.buy_train(1, 0, &[0, 1]).unwrap();
        let (mut held, mut lenient) = (0, false);
        let mut gap = f32::MAX;
        for _ in 0..30_000 {
            g.step();
            if g.trains.iter().any(|t| t.dist >= t.block_limit && t.block_limit < t.limit) {
                held += 1;
            }
            lenient |= g.trains.iter().any(|t| !t.strict);
            if g.trains[a].arrivals >= 3 && g.trains[b].arrivals >= 3 {
                break;
            }
            let (pa, _) = g.trains[a].pose(&g.net, g.trains[a].dist);
            let (pb, _) = g.trains[b].pose(&g.net, g.trains[b].dist);
            if g.trains.iter().all(|t| t.strict) {
                gap = gap.min(((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2)).sqrt());
            }
        }
        eprintln!(
            "held {held} steps, lenient {lenient}, closest strict gap {gap:.0}, arrivals {} {}",
            g.trains[a].arrivals, g.trains[b].arrivals
        );
        assert!(held > 0, "head-on trains wait at a signal");
        assert!(lenient, "on one track they only pass after the 151-tick timeout");
        assert!(g.trains[a].arrivals >= 3 && g.trains[b].arrivals >= 3, "both keep running");
    }

    /// A saved game has the view, the messages that still stand and what they open; an auction
    /// that ran begins anew, with its bid.
    #[test]
    #[ignore = "needs the original game"]
    fn a_saved_game_keeps_the_view_and_the_messages() {
        use crate::events::Link;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let mut g = Game::new(world.clone());
        g.view = Some(View { place: [[100.0, -200.0], [300.0, 50.5]], dist: [4_321.0, 9_000.0], yaw: [0.25, -1.5] });
        g.set_city_level(0, g.producers[0].level + 1);
        g.tend_column();
        let auction = Auction { industry: 3, bid: 70_000, leader: 0, ticks: 7, since: 0, patent: None, led: true };
        g.auction = Some(auction.clone());
        let path = std::env::temp_dir().join(format!("smr-view-{}.json", std::process::id()));
        g.save_game(&path).unwrap();
        let mut h = Game::load_game(world, &path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!((h.view, &h.column), (g.view, &g.column));
        assert_eq!(h.column, [Shown { message: g.news.len() - 1, until: 120, train: None, brief: false }]);
        assert!(matches!(h.news_link(h.column[0].message), Some(Link::Place(0))));
        assert_eq!((h.auction.take(), h.auction_queue.clone()), (None, vec![Auction { ticks: AUCTION_TICKS, ..auction }]));
        h.dismiss(h.column[0].message);
        assert!(h.column.is_empty() && !h.news.last().unwrap().is_empty(), "out of the column, not out of the log");
        // that of a saved game goes sooner, and from the log too
        h.set_city_level(1, h.producers[1].level + 1);
        h.note("The game has been saved.");
        let there = |h: &Game| h.column.iter().map(|a| h.news[a.message].contains("been saved")).collect::<Vec<_>>();
        h.ticks += 10;
        h.tend_column();
        assert_eq!(there(&h), [false, true]);
        h.ticks += 1;
        h.tend_column();
        assert_eq!((there(&h), h.news.last().unwrap().as_str()), (vec![false], ""));
        // one saved while messages stood there that had been taken from the news opens without them
        let known = h.column.clone();
        h.column.push(Shown { message: h.news.len(), until: u64::MAX, train: None, brief: false });
        (h.auction, h.auction_queue) = (None, Vec::new());
        h.save_game(&path).unwrap();
        let k = Game::load_game(h.world.clone(), &path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(k.column, known);
    }

    /// The message of a train that stands still lasts as long as it does, and 120 ticks at least;
    /// then it is not in the log either.
    #[test]
    #[ignore = "needs the original game"]
    fn the_message_of_a_standing_train_goes_with_it() {
        use crate::events::Link;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        for _ in 0..2 {
            g.buy_train(0, 1, &[0, 1]).unwrap();
        }
        let tell = |g: &mut Game, i: usize| {
            g.trains[i].stuck = crate::train::STUCK_TICKS;
            g.links.push((g.news.len(), Link::Train(g.trains[i].id)));
            g.news.push("This train has been immobile".into());
            g.tend_column();
            g.news.len() - 1
        };
        let there = |g: &Game, k: usize| (g.column.iter().any(|a| a.message == k), !g.news[k].is_empty());
        let k = tell(&mut g, 0);
        g.dismiss(k);
        assert_eq!(there(&g, k), (true, true), "it still stands");
        g.trains[0].stuck = 0;
        g.tend_column();
        assert_eq!(there(&g, k), (false, false));
        let k = tell(&mut g, 0);
        g.trains[0].stuck = 0;
        g.ticks += 119;
        g.tend_column();
        assert_eq!(there(&g, k), (true, true));
        g.ticks += 1;
        g.tend_column();
        assert_eq!(there(&g, k), (false, false));
        let k = tell(&mut g, 1);
        g.ticks += 1_000;
        g.tend_column();
        assert_eq!(there(&g, k), (true, true));
        g.sell_train(1).unwrap();
        assert_eq!(there(&g, k), (false, false));
    }

    #[test]
    #[ignore = "needs the Mac game"]
    fn fixed_santa_saves_recover_city_levels_and_growth() {
        let install = install_dir();
        if !crate::locate::mac_version(&install) {
            return;
        }
        let path = std::env::temp_dir().join(format!("smr-santa-fixed-{}.json", std::process::id()));
        let game = Game::new(World::load_scenario(&install, "Santa").unwrap());
        let mut file = serde_json::to_value(game.save_file()).unwrap();
        file["version"] = 3.into();
        file["layout"].as_object_mut().unwrap().remove("inherit_city_types");
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let (folder, layout) = Game::saved_map(&install, &path).unwrap();
        assert!(layout.inherit_city_types);
        let wrong = Layout { inherit_city_types: false, ..layout };
        assert!(Game::load_game(World::load_layout(&install, &folder, wrong).unwrap(), &path).is_err());
        let mut loaded = Game::load_game(World::load_layout(&install, &folder, layout).unwrap(), &path).unwrap();
        std::fs::remove_file(path).unwrap();
        let workshop = loaded.world.cities.iter().find(|c| c.name == "Santa's Workshop").unwrap();
        assert_eq!(workshop.level, 3);
        assert!(loaded.world.city_type(workshop.level).is_some());
        let town = loaded.world.cities.iter().position(|c| c.level == 1).unwrap();
        loaded.set_city_level(town, 2);
        assert_eq!(loaded.world.cities[town].level, 2);
    }

    #[test]
    #[ignore = "needs the Mac game"]
    fn randomized_santa_saves_match_their_depots() {
        let install = install_dir();
        if !crate::locate::mac_version(&install) {
            return;
        }
        let path = std::env::temp_dir().join(format!("smr-santa-{}.json", std::process::id()));
        for inherit_city_types in [false, true] {
            let layout = Layout { cities: true, inherit_city_types, ..Layout::default() };
            let mut game = Game::new(World::load_layout(&install, "Santa", layout).unwrap());
            let town = game.world.cities.iter().position(|c| c.tag == "TAG_SANTA_NAME_JULEMANDEN").unwrap();
            game.start_depot(0, town).unwrap();
            let mut file = serde_json::to_value(game.save_file()).unwrap();
            assert_eq!(file["version"], 4);
            file["version"] = 3.into();
            file["layout"].as_object_mut().unwrap().remove("inherit_city_types");
            std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
            let (folder, saved) = Game::saved_map(&install, &path).unwrap();
            assert_eq!(saved, layout);
            let loaded = Game::load_game(World::load_layout(&install, &folder, saved).unwrap(), &path).unwrap();
            assert_eq!(loaded.net.station_centre(0), game.net.station_centre(0));
            assert_eq!(loaded.world.cities[town].pos, game.world.cities[town].pos);
            let copy = loaded.save_file();
            assert_eq!(copy.version, 4);
            assert_eq!(copy.layout, layout);
            let wrong = Layout { inherit_city_types: !inherit_city_types, ..layout };
            assert!(Game::load_game(World::load_layout(&install, &folder, wrong).unwrap(), &path).is_err());
            copy.write(&path).unwrap();
            let (_, saved_again) = Game::saved_map(&install, &path).unwrap();
            assert_eq!(saved_again, layout);
            let reloaded = Game::load_game(World::load_layout(&install, &folder, saved_again).unwrap(), &path).unwrap();
            assert_eq!(reloaded.net.station_centre(0), game.net.station_centre(0));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "needs the original game"]
    fn saves_protect_city_placement_and_load_older_layouts() {
        let install = install_dir();
        let path = std::env::temp_dir().join(format!("smr-layout-{}.json", std::process::id()));
        for (manhattan, regional, version) in [(false, false, 2), (true, false, 4), (true, true, 4)] {
            let layout = Layout { manhattan, regional, inherit_city_types: regional, ..Layout::default() };
            let g = Game::new(World::load_layout(&install, "US_East", layout).unwrap());
            g.save_game(&path).unwrap();
            let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(file["version"], version);
            let check = || {
                assert_eq!(Game::bad_save(&path), None);
                let (folder, saved) = Game::saved_map(&install, &path).unwrap();
                assert_eq!(saved, layout);
                let loaded = Game::load_game(World::load_layout(&install, &folder, saved).unwrap(), &path).unwrap();
                assert_eq!(loaded.world.layout, layout);
            };
            check();
            // Original Extended omitted the flags. Early Super builds wrote them in version 2.
            if version == 2 {
                let fields = file["layout"].as_object_mut().unwrap();
                fields.remove("manhattan");
                fields.remove("regional");
                fields.remove("inherit_city_types");
            }
            file["version"] = 2.into();
            std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
            check();
            file["version"] = 5.into();
            std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
            assert_eq!(Game::bad_save(&path), Some("The file version is invalid."));
            assert!(Game::load_game(g.world, &path).is_err());
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "needs the original game"]
    fn saved_game_loads_and_runs_the_same() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let mut g = Game::new(world.clone());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.buy_train(0, 1, &[0, 1]).unwrap();
        g.upgrade_station(1).unwrap();
        for _ in 0..700 {
            g.step();
        }
        let path = std::env::temp_dir().join(format!("smr-save-{}.json", std::process::id()));
        g.trains[0].part_loaded = vec![1, 2];
        g.save_game(&path).unwrap();
        // a good that came with a mod begins its market now, without one of its own the save is no use
        let mut more = world.clone();
        more.goods.push(crate::world::Good { name: "Elves".into(), ..more.goods[2].clone() });
        let k = Game::load_game(more, &path).unwrap();
        assert_eq!(k.markets.len(), k.world.goods.len());
        let mut fewer = world.clone();
        fewer.goods.remove(2);
        assert!(Game::load_game(fewer, &path).is_err());
        let mut fewer = world.clone();
        fewer.industry_types.truncate(1);
        assert!(Game::load_game(fewer, &path).is_err());
        // with the goods numbered another way everything finds its own by name
        let names = |g: &Game| -> Vec<Vec<(String, u32)>> {
            let of = |r: &crate::producers::Recipe| r.output.map(|k| (g.world.goods[k].name.clone(), r.stock_out.to_bits()));
            g.producers.iter().map(|p| p.recipes.iter().filter_map(of).collect()).collect()
        };
        let mut turned = world.clone();
        turned.goods[2..].reverse();
        let last = turned.goods.len() - 1;
        let k = Game::load_game(turned, &path).unwrap();
        assert_eq!(k.trains[0].part_loaded, [1, last]);
        assert_eq!(names(&k), names(&g));
        assert_eq!(k.markets[2], *g.markets.last().unwrap());
        assert_eq!(
            world.goods.iter().map(|g| g.name.as_str()).collect::<Vec<_>>()[..6],
            ["Passengers", "Mail", "Food", "Manufactured Goods", "Automobiles", "Livestock"]
        );
        let mut h = Game::load_game(world, &path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(h.ai_prices, g.ai_prices);
        // a station has noted where it stands on its track since it was founded
        let stands = |g: &Game| g.net.stations.iter().map(|s| s.stands.iter().map(|x| (x.piece, x.t)).collect()).collect::<Vec<Vec<_>>>();
        assert!(stands(&g).iter().all(|s| s.len() == 1) && stands(&g) == stands(&h));
        for _ in 0..700 {
            g.step();
            h.step();
        }
        assert_eq!((g.players[0].cash, g.players[0].income, g.calendar), (h.players[0].cash, h.players[0].income, h.calendar));
        assert_eq!(g.trains[0].dist, h.trains[0].dist);
        assert_eq!(g.players[0].ledger, h.players[0].ledger);
        assert_eq!(h.net.stations[1].size, 2);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_new_game_waits_for_the_first_purchase() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.set_difficulty(1);
        g.add_ai(1);
        g.start_cities(None);
        g.wait_for_player();
        let date = |g: &Game| (g.calendar.year, g.calendar.month, g.calendar.subtick);
        let start = date(&g);
        for _ in 0..3_000 {
            g.step();
        }
        assert!(date(&g) == start && g.ticks > 100 && !g.players[1].ai_state.started, "nothing but cities and goods moves");
        g.spend("Station".into(), 1_000).unwrap();
        for _ in 0..200 {
            g.step();
        }
        assert!(date(&g) != start && g.players[1].ai_state.started);
        // Train Table: money without end
        g.difficulty = 0;
        for _ in 0..20 {
            g.step();
        }
        assert_eq!(g.players[0].cash, TABLE_CASH);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn cannot_overspend() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000;
        let p = g.city("Dover").unwrap();
        assert!(g.build_station(p, 0.0).is_err());
        assert_eq!(g.players[0].cash, 10_000);
        assert!(g.net.stations.is_empty());
    }

    #[test]
    #[ignore = "needs the original game"]
    fn delivery_earn_uses_f32_not_f64() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        // 0.9f32: Financier, with the patch Tycoon
        let level = g.world.difficulties.iter().position(|d| d.delivery_earn == 0.9).unwrap();
        g.set_difficulty(level);
        g.demo("Wilmington", "Dover").unwrap();
        let pax = g.world.goods.iter().position(|x| x.class == 1).unwrap();
        let ti = g.buy_train(0, 1, &[pax]).unwrap();
        // raw receipt 20_000 -> 20_000 * 0.9f32 = 18_000 (f64 would truncate to 17_999)
        g.world.first_year = g.calendar.year;
        g.markets[pax] = crate::economy::Market::start(100.0);
        g.markets[pax].a = 50.0;
        g.markets[pax].b = 50.0;
        g.trains[ti].stations = [0, 1];
        g.trains[ti].cars = vec![crate::economy::Car {
            good: pax,
            amount: 1.0,
            source: Some(0),
            origin: Some((g.station_xyz(0), g.station_city(0))),
            counter: 100,
            body: None,
        }];
        let before = g.players[0].cash;
        g.deliver(ti);
        assert_eq!(g.players[0].cash - before, 18_000);
    }

    /// A load is paid by the way from where its station stands now, though it has moved since.
    #[test]
    #[ignore = "needs the original game"]
    fn a_load_counts_its_way_from_where_its_station_stands_now() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let pax = g.world.goods.iter().position(|x| x.class == 1).unwrap();
        let ti = g.buy_train(0, 1, &[pax]).unwrap();
        g.trains[ti].stations = [0, 1];
        let (home, far, city) = (g.station_xyz(0), g.station_xyz(1), g.station_city(0));
        // (as far again away from the other one)
        let paid = [0.0, 1.0].map(|k| {
            g.net.stations[0].moved = Some([0, 1, 2].map(|i| home[i] + k * (home[i] - far[i])));
            g.markets[pax] = crate::economy::Market::start(100.0);
            let (source, origin) = (Some(0), Some((home, city)));
            g.trains[ti].cars = vec![crate::economy::Car { good: pax, amount: 1.0, source, origin, counter: 100, body: None }];
            let before = g.players[0].cash;
            g.deliver(ti);
            g.players[0].cash - before
        });
        assert!(paid[1] > paid[0] && paid[0] > 0, "{paid:?}");
    }

    /// A station that a new track takes over stands there on the ground as it was before the track
    /// shaped it.
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_moves_onto_the_ground_of_before() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let c = g.net.pieces[g.net.stations[0].piece].curve.clone();
        let (m, h) = (c.point(0.5), c.heading(0.5));
        let aside = if g.net.stations[0].flip { 97.5 } else { -97.5 };
        let at = |k: f32| [m[0] - h.sin() * aside + h.cos() * k, m[1] + h.cos() * aside + h.sin() * k, m[2] + 40.0];
        let (a, b) = (g.net.add_node(at(-400.0), h + std::f32::consts::PI), g.net.add_node(at(400.0), h));
        let p = g.net.add_piece(a, b, crate::network::Curve::new(at(-400.0), h, at(400.0), h).unwrap());
        let before = g.world.clone();
        g.signals_after_building(p, true);
        let to = g.net.stations[0].moved.unwrap();
        assert_eq!(to[2], before.surface_at([to[0], to[1]]).0);
        let after = g.world.surface_at([to[0], to[1]]).0;
        assert!(after > to[2] + 5.0, "{after} after {to:?}");
    }

    /// Once a train had nothing more to unload at its stop, it keeps the cars it has there, though
    /// the stop's list gets shorter.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_that_loads_drops_no_more_cars() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let pax = g.world.goods.iter().position(|x| x.class == 1).unwrap();
        g.buy_train(0, 1, &[pax, pax]).unwrap();
        steps_until(&mut g, |t| t.leg == 1 && t.loading.is_some());
        g.trains[0].plan[1].cars.clear();
        steps_until(&mut g, |t| t.leg == 0);
        assert_eq!(g.trains[0].cars.len(), 2);
        // at the next stop it drops what that one's list has no place for
        g.trains[0].plan[0].cars.truncate(1);
        steps_until(&mut g, |t| t.leg == 1);
        assert_eq!(g.trains[0].cars.len(), 1);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn empty_stop_consist_drops_all_cars() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let pax = g.world.goods.iter().position(|x| x.class == 1).unwrap();
        let ti = g.buy_train(0, 1, &[pax, pax]).unwrap();
        g.trains[ti].cars = vec![crate::economy::Car::empty(pax), crate::economy::Car::empty(pax)];
        g.trains[ti].leg = 1;
        g.trains[ti].plan[1].cars.clear();
        assert!(g.drop_surplus_car(ti));
        assert!(g.drop_surplus_car(ti));
        assert!(g.trains[ti].cars.is_empty());
    }

    /// Cars are unloaded, taken off and put on good by good, not in their order on the train, and the loader spends its time on a car even when nothing is
    /// left for it.
    #[test]
    #[ignore = "needs the original game"]
    fn cars_go_good_by_good() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let good = |n: &str| g.world.goods.iter().position(|x| x.name == n).unwrap();
        let (pass, mail) = (good("Passengers"), good("Mail"));
        let ti = g.buy_train(0, 1, &[pass, mail, pass, mail]).unwrap();
        let from = (g.station_xyz(0), g.station_city(0));
        let t = &mut g.trains[ti];
        (t.leg, t.stations) = (1, [0, 1]);
        t.cars = [pass, mail, pass, mail]
            .map(|g| crate::economy::Car {
                amount: 1.0,
                source: Some(0),
                origin: Some(from),
                counter: 100,
                ..crate::economy::Car::empty(g)
            })
            .to_vec();
        t.cars[0].source = Some(1); // loaded here, stays on
        let mut order = Vec::new();
        while g.deliver(ti) > 0 {
            let empty = (0..4).find(|c| g.trains[ti].cars[*c].amount <= 0.0 && !order.contains(c));
            order.extend(empty);
        }
        assert_eq!(order, [2, 1, 3]);

        g.trains[ti].plan[1].cars = vec![mail, mail, mail, pass];
        assert!(g.drop_surplus_car(ti));
        assert!(!g.drop_surplus_car(ti));
        assert_eq!(g.trains[ti].cars.iter().map(|c| c.good).collect::<Vec<_>>(), [mail, pass, mail]);
        assert_eq!(g.missing_car(ti), Some(mail));

        for p in g.station_producers(1) {
            g.producers[p].recipes.iter_mut().for_each(|r| r.stock_out = 0.0);
        }
        g.trains[ti].queued = vec![crate::train::Queued { car: 0, place: 1, full: false }];
        g.loading_tick();
        let t = &g.trains[ti];
        assert_eq!((t.queued.len(), t.loading, t.cars[0].amount), (0, Some(0), 0.0));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn transfer_preserves_named_train_and_best_and_upgrade_resets_maint() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let p_b = g.city("Baltimore").unwrap();
        let p_w = g.city("Washington").unwrap();
        g.line(p_b, p_w, 500.0, 500.0).unwrap();
        let pax = g.world.goods.iter().position(|x| x.class == 1).unwrap();
        g.buy_train(0, 1, &[pax]).unwrap();
        let ti = g.buy_train(0, 1, &[pax]).unwrap();
        assert_eq!((ti, g.trains[ti].slot), (1, 1));
        while !g.trains[ti].under_way() {
            g.step();
        }
        g.trains[ti].title = Some("Wilmington Flyer".into());
        g.trains[ti].best = 55.0;
        g.trains[ti].maintenance_in = 7;
        let plan = vec![crate::train::StopPlan { cars: vec![pax], wait_full: false }; 2];
        let was = (g.trains[ti].speed, g.trains[ti].counter);
        let cost = g.set_route(ti, &[2, 3], &plan).unwrap();
        assert!(cost > 0);
        assert!(was.0 > 0.0 && g.trains[ti].speed == was.0);
        g.trains[ti].age_tick();
        assert_eq!(g.trains[ti].counter, was.1 + 1);
        assert_eq!(g.trains[ti].title.as_deref(), Some("Wilmington Flyer"));
        assert_eq!(g.trains[ti].best, 55.0);
        assert_eq!(g.trains[ti].slot, 1);
        let e = g.engines_for_sale()[0];
        g.trains[ti].reviewed = 61;
        g.upgrade_train(ti, e).unwrap();
        assert_eq!((g.trains[ti].maintenance_in, g.trains[ti].reviewed), (40, 61));
        let t = &mut g.trains[ti];
        let due = [(84, 61), (85, 61), (61, 240)].map(|(age, last)| {
            (t.counter, t.reviewed) = (age * 16, last);
            t.review_due(16)
        });
        assert_eq!(due, [false, true, true]);
    }

    /// Trains have their turns railroad by railroad, each by its place on the railroad's list, and of
    /// two equal ones the first there goes first. A new train takes the first place that is free.
    #[test]
    #[ignore = "needs the original game"]
    fn trains_go_by_railroad_and_place_on_its_list() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.add_ai(1);
        g.players.iter_mut().for_each(|p| p.cash = 10_000_000);
        g.actor = 1;
        g.demo("Baltimore", "Washington").unwrap();
        g.buy_train(0, 1, &[]).unwrap();
        g.actor = 0;
        g.demo("Wilmington", "Dover").unwrap();
        (0..3).for_each(|_| _ = g.buy_train(2, 3, &[]).unwrap());
        assert_eq!(g.trains_in_order(), [1, 2, 3, 0]);
        g.sell_train(1).unwrap();
        let new = g.buy_train(2, 3, &[]).unwrap();
        assert_eq!((g.trains[new].slot, g.trains_in_order()[0]), (0, new));
        let old = g.trains_in_order()[1];
        assert!(old < new && g.before(new, old) && !g.before(old, new));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn block_priority_matches_original_rules() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let pax = g.world.goods.iter().position(|x| x.class == 1).unwrap();
        let a = g.buy_train(0, 1, &[pax, pax]).unwrap();
        let b = g.buy_train(0, 1, &[]).unwrap();
        // 1 full + 1 empty is NOT full; empty 0-car train is NOT pax
        g.trains[a].cars = vec![crate::economy::Car { amount: 1.0, ..crate::economy::Car::empty(pax) }, crate::economy::Car::empty(pax)];
        g.trains[b].cars.clear();
        assert!(g.before(a, b), "pax train beats 0-car empty engine");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn detour_does_not_bypass_occupied_blocks() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        let mid = (1..g.net.pieces.len()).find(|&k| !g.net.is_station_piece(k)).unwrap();
        let mid_len = g.net.pieces[mid].curve.length;
        g.split_track(mid, mid_len * 0.5).unwrap();
        g.buy_train(0, 1, &[0]).unwrap();
        while !(g.trains[0].stations[1] == 1 && g.trains[0].state == TrainState::Running) {
            g.step();
        }
        let route = g.trains[0].route().to_vec();
        let p = route[1].0;
        let next_p = route[2].0;
        assert_ne!(next_p, g.net.stations[1].piece);
        let (a, b, curve) = (g.net.pieces[p].a, g.net.pieces[p].b, g.net.pieces[p].curve.clone());
        let loop_piece = g.net.add_piece(a, b, curve);
        let st1_piece = g.net.stations[1].piece;
        let sep = if g.net.pieces[next_p].a == g.net.pieces[st1_piece].a || g.net.pieces[next_p].a == g.net.pieces[st1_piece].b {
            g.net.pieces[next_p].a
        } else {
            g.net.pieces[next_p].b
        };
        g.net.nodes[a].signal = true;
        g.net.nodes[b].signal = true;
        g.net.nodes[sep].signal = true;
        g.blocks = g.net.blocks();
        assert_ne!(g.blocks[p], g.blocks[loop_piece]);
        assert_ne!(g.blocks[next_p], g.blocks[st1_piece]);
        // occupy p AND the next block next_p so detour takes loop_piece, yet path ahead is NOT clear
        let mut lists = g.block_lists();
        lists[g.blocks[p]].insert(0, 99);
        lists[g.blocks[next_p]].insert(0, 99);
        g.block_control(0, &lists);
        assert!(g.trains[0].route().iter().any(|r| r.0 == loop_piece));
        assert!(g.trains[0].block_limit.is_finite(), "occupied block ahead must still limit train after detour");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn patent_auction_does_not_block_industry_zero_and_station_upgrade_sets_value() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 5_000_000;
        g.offer_patent();
        let ind0 = (0..g.world.industries.len()).find(|&i| g.producers[g.world.cities.len() + i].in_city).unwrap();
        assert_eq!(ind0, 0);
        assert!(g.start_auction(0).is_ok());
        g.demo("Wilmington", "Dover").unwrap();
        assert_eq!(g.net.stations[0].value, 50_000);
        g.upgrade_station(0).unwrap();
        assert_eq!(g.net.stations[0].value, 100_000);
        g.upgrade_station(0).unwrap();
        assert_eq!(g.net.stations[0].value, 150_000);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn train_table_and_uk_newest_engine_rules() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut uk = Game::new(World::load_scenario(&install, "UK").unwrap());
        uk.set_start(1, 1955);
        let e = uk.newest_engine(true).unwrap();
        assert_ne!(uk.world.engines[e].year, 1906, "must pick newest by Year, not ES1 at end of XML");
        uk.set_difficulty(0); // Train Table
        assert_eq!(uk.engines_for_sale().len(), uk.world.engines.len(), "Train Table unlocks all engines");
        let all = 40 + usize::from(crate::locate::mac_version(&install));
        assert_eq!((uk.world.own_engines, uk.world.engines.len()), (12, all), "the map's own and all the game has");
        uk.calendar.year = 1906;
        uk.new_engines();
        assert!(uk.news.is_empty(), "nothing is new with the Train Table");
        uk.set_difficulty(1);
        uk.new_engines();
        assert!(uk.news.last().unwrap().contains("ANNOUNCES NEW ENGINE!"));
        assert!(matches!(uk.news_link(uk.news.len() - 1), Some(crate::events::Link::Engine(_))));

        let mut fr = Game::new(World::load_scenario(&install, "France").unwrap());
        fr.set_start(1, 1985);
        let any_newest = fr.newest_engine(false).unwrap();
        let freight_newest = fr.newest_engine(true).unwrap();
        assert!(fr.world.engines[any_newest].passengers_and_mail_only, "TGV is passengers & mail only");
        assert!(!fr.world.engines[freight_newest].passengers_and_mail_only);
    }

    /// Every map sells all the engines of the game in their years; a rival keeps to the map's own.
    #[test]
    #[ignore = "needs the original game"]
    fn every_map_sells_all_engines_in_their_years() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        for map in ["US_East", "France", "Multiplayer_01"] {
            let mut g = Game::new(World::load_scenario(&install, map).unwrap());
            for year in [1830, 1870, 1950] {
                g.set_start(1, year);
                let sale: Vec<_> = g.engines_for_sale().into_iter().map(|e| &g.world.engines[e]).collect();
                assert_eq!(sale.len(), g.world.engines.iter().filter(|e| e.year <= year as i32).count(), "{map} {year}");
                assert!(sale.is_sorted_by_key(|e| e.year), "{map} {year}: the oldest first");
                assert!(g.newest_engine(true).is_none_or(|e| e < g.world.own_engines), "{map} {year}: a rival's");
            }
        }
        let mut g = Game::new(World::load_scenario(&install, "France").unwrap());
        g.set_start(1, 1830);
        assert!(g.newest_engine(false).is_none(), "France has none of its own yet");
        assert!(g.usual_engine().is_some(), "but there are engines to buy");
        g.set_start(1, 1950);
        assert!(g.engines_for_sale().iter().any(|&e| g.world.engines[e].name == "GP Series"), "an American engine in France");
    }

    /// The engines of a mod are on sale on every map and change nothing else; a game saved with one
    /// of them goes on without the mod.
    #[test]
    #[ignore = "needs the original game"]
    fn a_mods_engines_are_on_sale_until_it_is_left_out() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let load = || World::load_us_east(&install).unwrap();
        let plain = load();
        let _modded = crate::files::Modded::game();
        let mods: Vec<String> = crate::files::mods(&install).into_iter().map(|m| m.id).collect();
        if !mods.iter().any(|m| m == "SMRI") {
            return;
        }
        let mut g = Game::new(load());
        assert_eq!((plain.engines.len(), g.world.engines.len() > 80), (40, true));
        assert_eq!(plain.own_engines, g.world.own_engines);
        let of = |w: &World| {
            (w.goods.iter().map(|g| g.name.clone()).collect::<Vec<_>>(), w.industries.iter().map(|i| (i.ty, i.pos)).collect::<Vec<_>>())
        };
        assert_eq!(of(&plain), of(&g.world), "the same goods and industries");
        assert!(crate::missing::check(&install, &g.world).unwrap().is_empty(), "every file is there");
        let short: Vec<&str> = g
            .world
            .engines
            .iter()
            .filter(|e| e.loco_len <= 0.0 || (e.tender.is_some() && e.len <= e.loco_len) || e.car_lens.iter().any(|&l| l <= 0.0))
            .map(|e| e.name.as_str())
            .collect();
        assert!(short.is_empty(), "couplings: {short:?}");
        let assets = crate::assets::Assets::open(&install).unwrap();
        for e in &g.world.engines {
            let acts = crate::actors::Body::load(&assets, &e.kfm, &crate::gait::EVENTS).unwrap().acts;
            assert!(acts.iter().enumerate().all(|(k, a)| a.is_some() || [0, 9].contains(&k)), "{} is moved", e.name);
        }
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.set_start(1, 1950);
        g.calendar.year = 1952;
        let told = |g: &Game| g.links.iter().filter(|l| matches!(l.1, crate::events::Link::Engine(_))).count();
        let before = told(&g);
        g.new_engines();
        assert_eq!(told(&g), before + 1, "one of a dozen");
        g.calendar.year = 1950;
        let gp7 = g.world.engines.iter().position(|e| e.name == "Gp7").unwrap();
        assert!(g.engines_for_sale().contains(&gp7) && g.world.engines[gp7].tender.is_some());
        g.buy_train_with(gp7, 0, 1, &[0]).unwrap();
        let path = std::env::temp_dir().join(format!("smr-modded-{}.json", std::process::id()));
        g.save_game(&path).unwrap();
        assert_eq!(Game::load_game(load(), &path).unwrap().trains[0].engine.name, "Gp7");
        assert!(crate::files::leave_out(&mods));
        let h = Game::load_game(load(), &path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((h.world.engines.len(), h.trains[0].engine.name.as_str()), (40, "Golden State"), "the map's newest from before 1949");
    }

    /// What a rival's train takes has to be wanted at another stop of its route. The stops are told
    /// apart by their place there, so a station called at again counts too.
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_called_at_twice_counts_as_another_stop() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.demo("Wilmington", "Dover").unwrap();
        g.producers.iter_mut().for_each(|p| p.recipes.clear());
        let coal = g.world.goods.iter().position(|x| x.name == "Coal").unwrap();
        let r = |input, output, stock_out| crate::producers::Recipe {
            input,
            output,
            ratio: 1.0,
            max: 4.0,
            stock_in: 0.0,
            stock_out,
            worked: 0.0,
        };
        let home = g.station_producers(0)[0];
        g.producers[home].recipes = vec![r(None, Some(coal), 2.0), r(Some(coal), None, 0.0)];
        assert!(g.producers[home].accepts(coal));
        let engine = g.world.engines.iter().max_by(|a, b| a.power.total_cmp(&b.power)).unwrap().clone();
        let cars = |leg: usize, stops: &[usize]| g.auto_consist(leg, stops, &engine, 0, &[]).0;
        assert!(cars(0, &[0, 1]).is_empty());
        assert_eq!(cars(0, &[0, 1, 0]), [coal, coal]);
        assert!(cars(1, &[0, 1, 0]).is_empty());
    }
    /// A rival's train goes on choosing its cars with its next owner, until that gives it orders.
    #[test]
    #[ignore = "needs the original game"]
    fn a_train_taken_over_chooses_its_cars_until_it_gets_orders() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let e = g.newest_engine(true).unwrap();
        let empty = vec![StopPlan::default(); 2];
        let i = g.buy_train_plan(e, &[0, 1], &empty).unwrap();
        g.actor = 0;
        g.take_over(0, 1);
        assert_eq!(g.trains[i].owner, 0);
        let fill = |g: &mut Game| {
            for p in [0, 1].map(|s| g.station_producers(s)).concat() {
                g.producers[p].recipes.iter_mut().filter(|r| r.output.is_some()).for_each(|r| r.stock_out = 2.0);
            }
        };
        fill(&mut g);
        for _ in 0..3000 {
            g.step();
            if g.trains[i].arrivals >= 1 && !g.trains[i].plan[1].cars.is_empty() {
                break;
            }
        }
        assert!(!g.trains[i].plan[1].cars.is_empty(), "it chose none at the next stop");
        g.set_route(i, &[0, 1], &empty).unwrap();
        let was = g.trains[i].arrivals;
        while g.trains[i].arrivals < was + 3 {
            fill(&mut g);
            g.step();
        }
        assert!(g.trains[i].plan.iter().all(|p| p.cars.is_empty()), "it still chose after new orders");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn ai_train_refreshes_auto_consist_at_stop() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.add_ai(1);
        g.actor = 1;
        g.players[1].cash = 5_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        let e = g.newest_engine(true).unwrap();
        let empty = vec![StopPlan { cars: Vec::new(), wait_full: false }; 2];
        let ti = g.buy_train_plan(e, &[0, 1], &empty).unwrap();
        g.actor = 0;
        for p in [0, 1].map(|s| g.station_producers(s)).concat() {
            for r in &mut g.producers[p].recipes {
                if r.output.is_some() {
                    r.stock_out = 2.0;
                }
            }
        }
        // the first cars where it was bought
        for _ in 0..20 {
            g.step();
        }
        assert!(g.trains[ti].arrivals == 0 && !g.trains[ti].plan[0].cars.is_empty() && g.trains[ti].plan[1].cars.is_empty());
        for _ in 0..3000 {
            g.step();
            if g.trains[ti].arrivals >= 1 && !g.trains[ti].plan[1].cars.is_empty() {
                break;
            }
        }
        assert!(g.trains[ti].arrivals >= 1, "AI train should arrive at stop 1");
        assert!(!g.trains[ti].plan[1].cars.is_empty(), "AI train dynamically refreshes auto_consist at stop");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn phase3_delete_xnode_snap_signal_and_parallel_rules() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        // 1. Symmetric +-9 deg straight snap (our shaping)
        crate::network::set_shaping(true);
        let (from, d) = g.dry_line(1200.0).unwrap();
        let h0 = d[1].atan2(d[0]);
        let start = [from[0], from[1], crate::structures::surface(&g.world, from).0];
        for sign in [-1.0f32, 1.0] {
            let a = h0 + sign * 5f32.to_radians();
            let to = [from[0] + a.cos() * 600.0, from[1] + a.sin() * 600.0];
            let q = g.quote_headed(start, h0, Target::Point(to)).unwrap();
            let end_h = q.plan[0].curve.heading(1.0);
            assert!(crate::network::turn(end_h, crate::network::wrap(h0)) < 1e-3, "sign {sign} should snap straight");
        }
        // 2. 4-way X-node forbidden (max 3 pieces per node)
        let n1 = g.lay_track_headed(start, h0, Target::Point([from[0] + d[0] * 1000.0, from[1] + d[1] * 1000.0]), None).unwrap();
        let p0 = g.net.pieces.len() - 1;
        let mid = g.split_track(p0, 500.0).unwrap();
        let perp = [-d[1], d[0]];
        let branch1 = [from[0] + d[0] * 900.0 + perp[0] * 300.0, from[1] + d[1] * 900.0 + perp[1] * 300.0];
        let branch2 = [from[0] + d[0] * 100.0 - perp[0] * 300.0, from[1] + d[1] * 100.0 - perp[1] * 300.0];
        g.build_track(mid, Target::Point(branch1)).unwrap();
        assert_eq!(g.net.nodes[mid].pieces.len(), 3);
        assert!(g.quote(mid, Target::Point(branch2)).is_err(), "4th piece on node must be rejected");
        let _ = n1;
        // 3. signal_at_cursor on short piece (< 100) snaps to nearest end (0.0), not far end
        let mut g2 = Game::new(World::load_us_east(&install).unwrap());
        let p_short = g2.net.add_node([0.0, 0.0, 900.0], std::f32::consts::PI);
        let p_end = g2.net.add_node([80.0, 0.0, 900.0], 0.0);
        g2.net.add_piece(p_short, p_end, crate::network::Curve::new([0.0, 0.0, 900.0], 0.0, [80.0, 0.0, 900.0], 0.0).unwrap());
        assert_eq!(g2.signal_at_cursor([10.0, 0.0]), Some((0, 0.0)));
        // 4. a rival's track beside ours is not asked about, one of ours is
        g2.net.builder = 1;
        let ra = g2.net.add_node([0.0, crate::parallel::SPACING, 900.0], std::f32::consts::PI);
        let rb = g2.net.add_node([80.0, crate::parallel::SPACING, 900.0], 0.0);
        g2.net.add_piece(
            ra,
            rb,
            crate::network::Curve::new([0.0, crate::parallel::SPACING, 900.0], 0.0, [80.0, crate::parallel::SPACING, 900.0], 0.0).unwrap(),
        );
        assert!(crate::parallel::pick(&g2, [40.0, 20.0]).is_some(), "a rival's track beside it");
        g2.net.pieces[1].owner = 0;
        assert_eq!(crate::parallel::pick(&g2, [40.0, 20.0]), None, "our own track occupies that side");
        assert!(crate::parallel::pick(&g2, [40.0, -20.0]).is_some(), "free side still pickable");
        // 5. delete_track failure leaves station/network completely unmutated
        let mut g3 = Game::new(World::load_us_east(&install).unwrap());
        g3.players[0].cash = 10_000_000;
        g3.demo("Wilmington", "Dover").unwrap();
        add_siding(&mut g3, 0).unwrap();
        let st0_before = g3.net.stations[0].clone();
        let pieces_before = g3.net.pieces.len();
        g3.buy_train(0, 1, &[0]).unwrap();
        // a train stands on a platform of station 0 -> delete must fail WITHOUT moving station or splitting siding
        let t = &g3.trains[0];
        let under = t.pieces_between(t.dist - t.length(), t.dist).next().unwrap().0;
        assert!(g3.net.station_tracks(0).contains(&under));
        assert!(g3.delete_track(under).is_err());
        assert_eq!(g3.net.stations[0].piece, st0_before.piece);
        assert_eq!(g3.net.pieces.len(), pieces_before);
    }
}

/// A text that rises over the map.
pub struct Raised {
    pub owner: usize,
    pub text: String,
    pub at: [f32; 3],
    /// Green, else red.
    pub gain: bool,
}

/// Nobody may be taking them (tests, a run without a screen): the oldest go.
fn raise(all: &mut Vec<Raised>, text: Raised) {
    if all.len() >= 256 {
        all.drain(..128);
    }
    all.push(text);
}

fn paid(amount: i64) -> String {
    format!("-{}", money(amount))
}

/// the original (nothing in the train code sets the halving).
fn upkeep_of(t: &Train, difficulty: f64, patent: f64) -> i64 {
    let base = (t.engine.maintenance + 500 * (t.engine.aged(t.counter) / 1000) as i64) as f64;
    ((base as f32 * difficulty as f32).trunc() * patent as f32) as i64
}
