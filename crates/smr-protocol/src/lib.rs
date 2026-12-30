#![forbid(unsafe_code)]

//! The Enhanced protocol is independent of the game save format and platform word size.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

pub const ALPN: &[u8] = b"railroads-enhanced/2";
pub const INVITE_VERSION: &str = "RR2";
pub const MAX_RULES: usize = 16;
pub const MAX_INPUT: usize = 16384;
pub const MAX_FRAME: usize = 8 * 1024 * 1024;
pub const MAX_SEATS: usize = 4;
pub type Point = [f32; 2];
pub type Fingerprint = [u8; 32];

pub fn encode<T: Serialize>(value: &T, limit: usize) -> Result<Vec<u8>> {
    let bytes = postcard::to_allocvec(value).map_err(|e| anyhow::anyhow!("{e}"))?;
    ensure!(bytes.len() <= limit, "Frame too large");
    Ok(bytes)
}
pub fn decode<T: DeserializeOwned>(bytes: &[u8], limit: usize) -> Result<T> {
    ensure!(bytes.len() <= limit, "Frame too large");
    let (v, tail) = postcard::take_from_bytes(bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
    ensure!(tail.is_empty(), "Trailing bytes");
    Ok(v)
}
pub fn digest(data: &[u8]) -> Fingerprint {
    Sha256::digest(data).into()
}

macro_rules! id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub struct $name(pub u64);
    };
}
id!(RailId);
id!(StationId);
id!(TrainId);

/// Fixed-sized command fields bound the work needed to decode a peer request.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Order {
    Ready,
    Speed(u8),
    Station(Point, f32),
    Line(u32, u32),
    Link(StationId, StationId),
    Extend(RailId, bool, Point),
    Cut(RailId, f32, Point),
    Remove(RailId),
    UpgradeStation(StationId),
    BuyTrain(StationId, StationId),
    Route(TrainId, StationId, StationId),
    Priority(TrainId, u8),
    Paint(TrainId, [u8; 3]),
    Sell(TrainId),
    Upgrade(TrainId),
    Trade { company: u8, buy: bool, price: i64 },
    Resolve { victim: u8, liquidate: bool },
    Retire,
    Auction(u32),
    Bid { since: u64, price: i64 },
    Industry(u32, u32),
    Save,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub epoch: u64,
    pub seq: u64,
    pub order: Order,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    Submit(Request),
    Resync,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub seq: u64,
    pub revision: u64,
    pub error: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rail {
    pub id: RailId,
    pub owner: u8,
    pub curve: [[f32; 4]; 2],
}
impl Rail {
    pub fn point(&self, t: f32) -> Point {
        self.curve.map(|[a, b, c, d]| ((d * t + c) * t + b) * t + a)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub id: StationId,
    pub owner: u8,
    pub at: Point,
    pub name: String,
    pub size: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Train {
    pub id: TrainId,
    pub owner: u8,
    pub at: Point,
    pub color: [u8; 3],
    pub priority: u8,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Company {
    pub cash: i64,
    pub income: i64,
    pub worth: i64,
    pub objectives: [u32; 2],
    pub out: bool,
    pub held: [u8; 4],
    pub price: [i64; 4],
    pub sell: i64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Industry {
    pub kind: u32,
    pub city: Option<u32>,
    pub index: u32,
    pub at: Point,
    pub name: String,
    pub owner: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Map {
    pub rails: Vec<Rail>,
    pub stations: Vec<Station>,
    pub industries: Vec<Industry>,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Objective {
    pub label: String,
    pub target: u32,
    /// One score per company in the public roster, including AI.
    pub scores: Vec<u32>,
}
impl Objective {
    pub fn validate(&self, companies: usize) -> Result<()> {
        ensure!(!self.label.trim().is_empty() && self.label.len() <= 96 && !self.label.contains(char::is_control), "Invalid objective");
        ensure!(self.target > 0 && self.scores.len() == companies, "Invalid score table");
        Ok(())
    }
}

/// Only the merged, public result of host rules belongs here.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Scenario {
    pub objectives: Vec<Objective>,
    pub blocked_industries: Vec<u32>,
}
impl Scenario {
    pub fn allows(&self, kind: u32) -> bool {
        self.blocked_industries.binary_search(&kind).is_err()
    }
    pub fn validate(&self, companies: usize) -> Result<()> {
        ensure!(self.objectives.len() <= MAX_RULES, "Too many objectives");
        for objective in &self.objectives {
            objective.validate(companies)?;
        }
        ensure!(self.blocked_industries.len() <= 4096 && self.blocked_industries.windows(2).all(|p| p[0] < p[1]), "Invalid availability");
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct State {
    pub scenario: Scenario,
    pub epoch: u64,
    pub revision: u64,
    pub speed: u8,
    pub humans: u8,
    pub ready: u8,
    pub live: bool,
    pub year: u32,
    pub month: u32,
    pub winners: Vec<u8>,
    pub companies: Vec<Company>,
    pub trains: Vec<Train>,
    pub auction: Option<(u64, i64, i32, String)>,
    pub checkpoint: Option<String>,
}
/// A railroad can be taken over only once. (epoch, victim) identifies a decision.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Buyout {
    pub buyer: u8,
    pub victim: u8,
    pub remaining_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub base: Option<u64>,
    pub state: State,
    pub map: Option<Map>,
    pub map_digest: Fingerprint,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Output {
    Welcome { seat: u8, next: u64 },
    Frame(Box<Frame>),
    Reply(Reply),
    Private { ledger: Vec<(String, i64)>, decision: Option<Buyout> },
    Refused(String),
}

#[derive(Default)]
pub struct Replica {
    pub state: State,
    pub map: Map,
    digest: Fingerprint,
}
impl Replica {
    pub fn apply(&mut self, frame: Frame) -> Result<()> {
        let next = frame.state;
        if let Some(base) = frame.base {
            ensure!(self.state.epoch == next.epoch && self.state.revision == base && next.revision > base, "Missed update");
        } else {
            ensure!(frame.map.is_some(), "Incomplete snapshot");
        }
        ensure!((2..=4).contains(&next.humans) && (next.humans as usize..=11).contains(&next.companies.len()), "Invalid company count");
        ensure!(next.speed <= 3 && next.winners.iter().all(|&i| (i as usize) < next.companies.len()), "Invalid match state");
        next.scenario.validate(next.companies.len())?;
        let valid = |o: u8| (o as usize) < next.companies.len();
        ensure!(next.companies.iter().all(|c| c.cash != i64::MIN), "Invalid balance");
        ensure!(next.trains.iter().all(|t| valid(t.owner) && t.at.iter().all(|n| n.is_finite())), "Invalid train");
        if let Some(map) = frame.map {
            ensure!(
                map.rails.iter().all(|r| valid(r.owner) && r.curve.iter().flatten().all(|x| x.is_finite()))
                    && map.stations.iter().all(|s| valid(s.owner) && s.at.iter().all(|n| n.is_finite()))
                    && map.industries.iter().all(|i| i.owner.is_none_or(valid) && i.at.iter().all(|n| n.is_finite())),
                "Invalid map"
            );
            ensure!(digest(&encode(&map, MAX_FRAME)?) == frame.map_digest, "Map mismatch");
            self.map = map;
            self.digest = frame.map_digest;
        } else {
            ensure!(self.digest == frame.map_digest, "Stale map");
        }
        self.state = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_format() {
        let req = Input::Submit(Request { epoch: 1, seq: 2, order: Order::Ready });
        let bytes = encode(&req, MAX_INPUT).unwrap();
        assert_eq!(bytes, [0, 1, 2, 0]);
        assert_eq!(decode::<Input>(&bytes, MAX_INPUT).unwrap(), req);
        assert!(decode::<Input>(&bytes, 3).is_err());
        assert!(decode::<Input>(&bytes[..3], MAX_INPUT).is_err());
        assert!(decode::<Input>(&[0, 1, 2, 0, 0], MAX_INPUT).is_err());
    }
    #[test]
    fn scenario_wire_v2() -> Result<()> {
        assert_eq!(ALPN, b"railroads-enhanced/2");
        assert_eq!(INVITE_VERSION, "RR2");
        let mut s =
            Scenario { objectives: vec![Objective { label: "A".into(), target: 3, scores: vec![1, 2] }], blocked_industries: vec![4] };
        s.validate(2)?;
        let bytes = encode(&s, MAX_FRAME)?;
        assert_eq!(bytes, [1, 1, b'A', 3, 2, 1, 2, 1, 4]);
        assert_eq!(decode::<Scenario>(&bytes, MAX_FRAME)?, s);
        assert!(s.validate(3).is_err());
        s.blocked_industries.push(4);
        assert!(s.validate(2).is_err());
        s.blocked_industries.clear();
        s.objectives[0].target = 0;
        assert!(s.validate(2).is_err());
        Ok(())
    }
    #[test]
    fn missed_delta_never_mutates() {
        let mut r = Replica::default();
        let update = Frame { base: Some(5), state: State { revision: 6, ..Default::default() }, map: None, map_digest: [0; 32] };
        assert!(r.apply(update).is_err());
        assert_eq!(r.state.revision, 0);
    }
}
