//! Track network: cubic track pieces between nodes, stations, construction cost.
//!
//! Curve and price follow the original formulas. Pieces are
//! sampled by arc length so trains can move along them by distance.

use crate::depots::Depot;
use crate::structures;
use crate::world::World;
use anyhow::{Result, bail, ensure};
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

/// A route this long is none.
const NO_WAY: f32 = 999_999.0;

/// Pieces one after another, each with its direction (true = a->b).
pub type Way = Vec<(PieceId, bool)>;

/// What planning a loop has found out: the shortest way between two platforms and its length, and
/// the platforms from which so many stops cannot be run.
#[derive(Default)]
struct Known {
    /// Ways the original would not find count too.
    any: bool,
    ways: std::collections::HashMap<(PieceId, PieceId), Option<(f32, Way)>>,
    hopeless: std::collections::HashSet<(usize, PieceId)>,
}

pub const START_CASH: i64 = 500_000;
/// Half length of a station platform in world units (presentation choice).
pub const STATION_HALF: f32 = 160.0;
/// What a station serves: one city with its in-city industries, or one rural
/// industry through an annex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Serves {
    City(usize),
    Industry(usize),
}

pub type NodeId = usize;
pub type PieceId = usize;

/// Normalize an angle to [0, 2π).
pub fn wrap(a: f32) -> f32 {
    let r = a.rem_euclid(TAU);
    if r >= TAU { 0.0 } else { r }
}

/// The heading of the way `x`, `y`, from 0 to 2π. Rounded only once, as the original works it out: the
/// last digit decides whether a rival's platform is 1000 long, and with that what it costs.
pub fn heading_of(x: f32, y: f32) -> f32 {
    let a = (y as f64).atan2(x as f64);
    (if a < 0.0 { a + TAU as f64 } else { a }) as f32
}

/// Smallest absolute difference between two headings, in [0, π].
pub fn turn(a: f32, b: f32) -> f32 {
    let t = (a - b).abs() % TAU;
    if t > PI { TAU - t } else { t }
}

/// One cubic track piece: Bezier from (start, heading) to (end, heading).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Curve {
    /// Per-axis coefficients [c0, c1, c2, c3]; pos(t) = ((c3 t + c2) t + c1) t + c0.
    pub coeff: [[f32; 4]; 3],
    /// Horizontal length: sum of 1000 chord steps (original rule).
    pub length: f32,
    /// Cumulative horizontal length at t = i / TABLE.
    table: Vec<f32>,
    /// Heights at equal steps of t, when the track follows the ground between its ends
    /// (ours; empty = the cubic's own height).
    #[serde(default)]
    pub profile: Vec<f32>,
    /// Worked out when first asked for: the headings into it at both ends, and a box on the ground
    /// (left, low, right, high) that it does not leave.
    #[serde(skip)]
    ends: OnceLock<([f32; 2], [f32; 4])>,
    /// The headings it was made with. Its shape gives them back, but not always to the last digit.
    #[serde(default)]
    heads: Option<[f32; 2]>,
}

/// Bumps and dips of the ground up to this far from the plain line are followed in full,
/// from `FOLLOW_NONE` on not at all: there the track goes through or over.
const FOLLOW_ALL: f32 = 450.0;
const FOLLOW_NONE: f32 = 800.0;
/// Steepest the followed profile gets (rise over run).
const FOLLOW_GRADE: f32 = 0.2;
/// A free end this close to the start's direction is laid straight ahead.
const STRAIGHT: f32 = 9.0 * PI / 180.0;
/// A free end further off the start's direction than this is reached along an arc.
const ARC_FROM: f32 = 55.0 * PI / 180.0;
/// Furthest off it an arc still reaches (twice this is the whole turn).
const ARC_TO: f32 = 150.0 * PI / 180.0;

const TABLE: usize = 256;

/// Points to a unit of length at which two tracks are looked at for a crossing: one every 50
/// (version 1.1; 25 in 1.0).
const CROSS_STEPS: f32 = 0.02;
/// Track that has not come to its end after so many cuts is refused; ten or so do for ends on the map.
const MOST_CUTS: usize = 100;

thread_local! {
    static SHAPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Our own track shaping on top of the original (terrain following, 9 deg straight snap,
/// 55 deg circular arcs). Off = the original's plain cubic with the original.
pub fn shaping() -> bool {
    SHAPING.with(|s| s.get())
}

pub fn set_shaping(on: bool) {
    SHAPING.with(|s| s.set(on));
}

impl Curve {
    pub fn new(start: [f32; 3], h0: f32, end: [f32; 3], h1: f32) -> Option<Self> {
        let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
        let dist = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
        if dist.is_nan() || dist <= 1.0 {
            return None;
        }
        let arm = (turn(h1, h0) * (1.0 / PI)) * (dist * (1.0 / 3.0)) + dist * 0.25;
        // (in f64, as the one in f32 is not the same to the last digit on every system)
        let [a, b] = [h0, h1].map(|h| [(h as f64).cos() as f32 * arm, (h as f64).sin() as f32 * arm]);
        let p1 = [start[0] + a[0], start[1] + a[1], start[2]];
        let p2 = [end[0] - b[0], end[1] - b[1], end[2]];
        Some(Self { heads: Some([wrap(h0), wrap(h1)]), ..Self::from_points([start, p1, p2, end]) })
    }

    /// The Bézier curve over four control points.
    fn from_points([start, p1, p2, end]: [[f32; 3]; 4]) -> Self {
        let coeff = std::array::from_fn(|a| {
            let c1 = (p1[a] - start[a]) * 3.0;
            let c2 = (p2[a] - p1[a]) * 3.0 - c1;
            let c3 = (end[a] - start[a]) - c1 - c2;
            [start[a], c1, c2, c3]
        });
        let mut curve = Self { coeff, length: 0.0, table: Vec::new(), profile: Vec::new(), ends: OnceLock::new(), heads: None };
        let mut prev = start;
        let mut length = 0.0f32;
        for i in 1..=1000 {
            let p = curve.point(i as f32 / 1000.0);
            length += ((p[1] - prev[1]).powi(2) + (p[0] - prev[0]).powi(2)).sqrt();
            prev = p;
        }
        curve.length = length;
        let mut table = Vec::with_capacity(TABLE + 1);
        let mut acc = 0.0;
        let mut prev = start;
        table.push(0.0);
        for i in 1..=TABLE {
            let p = curve.point(i as f32 / TABLE as f32);
            acc += ((p[1] - prev[1]).powi(2) + (p[0] - prev[0]).powi(2)).sqrt();
            table.push(acc);
            prev = p;
        }
        // rescale so table end equals the official length
        let k = if acc > 0.0 { length / acc } else { 1.0 };
        curve.table = table.into_iter().map(|v| v * k).collect();
        curve
    }

    /// The two parts before and after `t`, which lie exactly on the whole (de Casteljau).
    pub fn cut(&self, t: f32) -> (Self, Self) {
        let p: [[f32; 3]; 4] = std::array::from_fn(|i| {
            std::array::from_fn(|a| {
                let c = self.coeff[a];
                match i {
                    0 => c[0],
                    1 => c[0] + c[1] / 3.0,
                    2 => c[0] + (c[1] * 2.0 + c[2]) / 3.0,
                    _ => c[0] + c[1] + c[2] + c[3],
                }
            })
        });
        let mix = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| b[k] * t + a[k] * (1.0 - t));
        let (ab, bc, cd) = (mix(p[0], p[1]), mix(p[1], p[2]), mix(p[2], p[3]));
        let (abc, bcd) = (mix(ab, bc), mix(bc, cd));
        let m = mix(abc, bcd);
        let (mut a, mut b) = (Self::from_points([p[0], ab, abc, m]), Self::from_points([m, bcd, cd, p[3]]));
        if self.profile.len() > 1 {
            let n = (self.profile.len() - 1) as f32;
            let part = |from: f32, to: f32| {
                let k = ((n * (to - from)).ceil() as usize).max(2);
                (0..=k).map(|i| self.height(from + (to - from) * i as f32 / k as f32).0).collect()
            };
            a.profile = part(0.0, t);
            b.profile = part(t, 1.0);
        }
        (a, b)
    }

    /// Height and its change per unit of t: through the profile's points, level at both ends.
    fn height(&self, t: f32) -> (f32, f32) {
        let z = &self.profile;
        let n = z.len() - 1;
        let x = t.clamp(0.0, 1.0) * n as f32;
        let i = (x as usize).min(n - 1);
        let f = x - i as f32;
        let slope = |k: usize| {
            let (a, b) = (k.saturating_sub(1), (k + 1).min(n));
            (z[b] - z[a]) / (b - a) as f32
        };
        let (p0, p1, m0, m1) = (z[i], z[i + 1], slope(i), slope(i + 1));
        let c2 = 3.0 * (p1 - p0) - 2.0 * m0 - m1;
        let c3 = 2.0 * (p0 - p1) + m0 + m1;
        (((c3 * f + c2) * f + m0) * f + p0, ((3.0 * c3 * f + 2.0 * c2) * f + m0) * n as f32)
    }

    /// Lay the height along the ground: the ends stay, between them the track takes the
    /// ground's small hills and hollows, no steeper than `FOLLOW_GRADE`.
    pub fn follow(&mut self, world: &World, from_slope: Option<f32>) {
        self.profile.clear();
        let n = (self.length / 100.0).ceil() as usize;
        if n < 2 {
            return;
        }
        let (z0, z1) = (self.point(0.0)[2], self.point(1.0)[2]);
        let step = self.length / n as f32;
        let grade = FOLLOW_GRADE.max((z1 - z0).abs() / self.length * 1.2);
        let want: Vec<f32> = (0..=n)
            .map(|i| {
                let p = self.point(i as f32 / n as f32);
                let (h, wet) = structures::surface(world, [p[0], p[1]]);
                let off = h - p[2];
                let part = ((FOLLOW_NONE - off.abs()) / (FOLLOW_NONE - FOLLOW_ALL)).clamp(0.0, 1.0);
                if wet { p[2] } else { p[2] + off * part }
            })
            .collect();
        let mut z = want.clone();
        for _ in 0..2 {
            let old = z.clone();
            for i in 1..n {
                z[i] = (old[i - 1] + 2.0 * old[i] + old[i + 1]) * 0.25;
            }
        }
        // within reach of both ends at the steepest grade
        for i in 0..=n {
            let (a, b) = (i as f32 * step * grade, (n - i) as f32 * step * grade);
            z[i] = z[i].clamp((z0 - a).max(z1 - b), (z0 + a).min(z1 + b).max((z0 - a).max(z1 - b)));
        }
        for i in 1..=n {
            z[i] = z[i].clamp(z[i - 1] - step * grade, z[i - 1] + step * grade);
        }
        for i in (0..n).rev() {
            z[i] = z[i].clamp(z[i + 1] - step * grade, z[i + 1] + step * grade);
        }
        (z[0], z[n]) = (z0, z1);
        // go on at the grade of the track it continues
        if let Some(s) = from_slope
            && n > 2
        {
            z[1] = z0 + s.clamp(-grade, grade) * step;
        }
        self.profile = z;
    }

    pub fn point(&self, t: f32) -> [f32; 3] {
        let mut p: [f32; 3] = std::array::from_fn(|a| {
            let c = self.coeff[a];
            ((c[3] * t + c[2]) * t + c[1]) * t + c[0]
        });
        if self.profile.len() > 1 {
            p[2] = self.height(t).0;
        }
        p
    }

    pub fn derivative(&self, t: f32) -> [f32; 3] {
        let mut d: [f32; 3] = std::array::from_fn(|a| {
            let c = self.coeff[a];
            ((c[2] + c[2]) + (t * c[3]) * 3.0) * t + c[1]
        });
        if self.profile.len() > 1 {
            d[2] = self.height(t).1;
        }
        d
    }

    /// Travel heading at parameter t, in [0, 2π).
    pub fn heading(&self, t: f32) -> f32 {
        if let Some(h) = self.heads
            && (t == 0.0 || t == 1.0)
        {
            return h[t as usize];
        }
        wrap(self.direction(t))
    }

    /// The heading at `t` as the original works it out there, from -π to π.
    pub fn direction(&self, t: f32) -> f32 {
        let d = self.derivative(t);
        (d[1] as f64).atan2(d[0] as f64) as f32
    }

    pub(crate) fn ends(&self) -> &([f32; 2], [f32; 4]) {
        self.ends.get_or_init(|| {
            // between its control points, with room for the rounding
            let side = |a: usize| {
                let [c0, c1, c2, c3] = self.coeff[a];
                let all = [c0, c0 + c1 / 3.0, c0 + (c1 * 2.0 + c2) / 3.0, c0 + c1 + c2 + c3];
                (all.into_iter().fold(f32::INFINITY, f32::min) - 1.0, all.into_iter().fold(f32::NEG_INFINITY, f32::max) + 1.0)
            };
            let ((x0, x1), (y0, y1)) = (side(0), side(1));
            ([self.heading(0.0), wrap(self.heading(1.0) + PI)], [x0, y0, x1, y1])
        })
    }

    /// Horizontal distance from the start at parameter t.
    pub fn arc_at(&self, t: f32) -> f32 {
        let x = t.clamp(0.0, 1.0) * TABLE as f32;
        let i = (x as usize).min(TABLE - 1);
        self.table[i] + (self.table[i + 1] - self.table[i]) * (x - i as f32)
    }

    /// Parameter t at horizontal distance s from the start (clamped).
    pub fn t_at(&self, s: f32) -> f32 {
        let s = s.clamp(0.0, self.length);
        let i = self.table.partition_point(|&v| v < s).clamp(1, TABLE);
        let (a, b) = (self.table[i - 1], self.table[i]);
        let f = if b > a { (s - a) / (b - a) } else { 0.0 };
        (i as f32 - 1.0 + f) / TABLE as f32
    }

    pub fn point_at(&self, s: f32) -> [f32; 3] {
        self.point(self.t_at(s))
    }

    /// Like `point_at`, but past its ends it goes straight on. (In the original the polynomial does,
    /// which soon turns back.)
    pub fn point_past(&self, s: f32) -> [f32; 3] {
        let (t, over) = (self.t_at(s), s - s.clamp(0.0, self.length));
        let (p, d) = (self.point(t), self.derivative(t));
        let part = over / d[0].hypot(d[1]).max(1e-3);
        std::array::from_fn(|k| p[k] + d[k] * part)
    }

    /// Polyline for drawing.
    pub fn polyline(&self, n: usize) -> Vec<[f32; 3]> {
        (0..=n).map(|i| self.point(i as f32 / n as f32)).collect()
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Node {
    pub pos: [f32; 3],
    /// Heading of travel when leaving the attached piece through this node.
    pub out: f32,
    pub pieces: Vec<PieceId>,
    /// A signal stands here (one per node): block boundary.
    pub signal: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Piece {
    #[cfg(feature = "multiplayer")]
    #[serde(skip)]
    pub(crate) session_id: u64,
    pub a: NodeId,
    pub b: NodeId,
    pub curve: Curve,
    /// Player who built it (index into `Game::players`).
    #[serde(default)]
    pub owner: usize,
    /// Overpass over another track.
    #[serde(default)]
    pub overlap: bool,
    /// Cash paid for it (split by length when the piece is split).
    #[serde(default)]
    pub value: i64,
    /// Bridges and tunnels on this piece.
    pub spans: Vec<structures::Span>,
}

/// Where a station stands on one of its tracks, found as the track joins it.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Stand {
    pub piece: PieceId,
    /// The place of the track nearest to the station then: the curve's parameter, and the point.
    pub t: f32,
    pub at: [f32; 3],
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Station {
    #[cfg(feature = "multiplayer")]
    #[serde(skip)]
    pub(crate) session_id: u64,
    pub name: String,
    pub piece: PieceId,
    pub serves: Serves,
    /// `iSize` 1..=3 (Depot, Station, Terminal); annexes stay 1.
    pub size: u32,
    /// What its kind says.
    #[serde(default, with = "crate::depots::by_name")]
    pub def: Arc<Depot>,
    #[serde(default)]
    pub owner: usize,
    /// Its place in the owner's list of stations, from 0 (`station+4`).
    #[serde(default)]
    pub slot: usize,
    /// Its other tracks (at most [`Depot::tracks`] with the first). A track
    /// can be on the lists of several stations.
    #[serde(default)]
    pub extra: Vec<PieceId>,
    /// Cash paid for it and its upgrades.
    #[serde(default)]
    pub value: i64,
    /// The building stands to the left of the platform's own direction, not to the right.
    #[serde(default)]
    pub flip: bool,
    /// Where the station stands since a track laid on its building's side moved it there; else over the middle of its piece.
    #[serde(default)]
    pub moved: Option<[f32; 3]>,
    /// Where it stands on each of its tracks ([`Network::settle`]).
    #[serde(default)]
    pub stands: Vec<Stand>,
    /// How a rival's building was turned as it was built, which stays: further platforms step aside
    /// by it.
    #[serde(default)]
    pub turned: Option<f32>,
}

impl Station {
    /// A small one with nothing else about it.
    pub fn new(name: &str, piece: PieceId, serves: Serves) -> Self {
        Self {
            #[cfg(feature = "multiplayer")]
            session_id: 0,
            name: name.into(),
            piece,
            serves,
            size: 1,
            def: Default::default(),
            owner: 0,
            slot: 0,
            extra: Vec::new(),
            value: 0,
            flip: false,
            moved: None,
            stands: Vec::new(),
            turned: None,
        }
    }

    /// Make it one of that kind, at its full price.
    pub fn become_kind(&mut self, def: Arc<Depot>) {
        self.size = if def.annex { 1 } else { def.size };
        self.value = def.build_cost;
        self.def = def;
    }
}

/// Price and validity of a proposed track piece.
#[derive(Clone, Debug)]
pub struct Quote {
    /// Pieces in order from the start: one, or more when the track crosses others and
    /// gets overpasses.
    pub plan: Vec<Planned>,
    /// Start heading chosen at the start node.
    pub h0: f32,
    pub track: i64,
    pub earthworks: i64,
    pub bridges: i64,
    pub tunnels: i64,
    pub total: i64,
    /// "Intersects Industry/City": the track runs through a building. Only a warning
    /// (builds it anyway).
    pub through: Option<&'static str>,
}

/// Track that cannot be laid: why, and how it would run (curve, overpass).
#[derive(Clone, Debug)]
pub struct Refused {
    pub why: &'static str,
    pub plan: Vec<(Curve, bool)>,
    /// What it would cost (works that out first), all the pieces of a double track:
    /// more than there is in cash is said in place of a grade or a turn. None where it turns too
    /// sharply to be cut into pieces.
    pub price: Vec<Quote>,
}

impl Refused {
    /// Said before all else, the price too.
    pub const BRIDGE: &str = "Overlaps Bridge";
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.why)
    }
}

impl std::error::Error for Refused {}

/// One piece of a quoted track plan.
#[derive(Clone, Debug)]
pub struct Planned {
    pub curve: Curve,
    pub spans: Vec<structures::Span>,
    /// Overpass over another track ("Overlap" bridges).
    pub overlap: bool,
    /// Track, earthworks, bridges and tunnels of this piece, each rounded up to $1 000.
    pub parts: [i64; 4],
    /// The same before the patent, the difficulty and the rounding (bridges and tunnels: the
    /// sum of their models' costs).
    pub raw: [i64; 4],
}

/// "Max Speed" the original shows for track: the mean turn between samples 50
/// units apart, through the trains' table of curve limits.
pub fn max_speed(curve: &Curve) -> f32 {
    let n = (curve.length.round() as usize / 50).max(2);
    let heading = |i: usize| curve.heading(i as f32 / n as f32);
    let turned: f32 = (1..n).map(|i| turn(heading(i - 1), heading(i))).sum();
    crate::train::curve_limit(turned / (n - 1) as f32)
}

impl Piece {
    /// Length in the original's miles (× 0.0025).
    pub fn miles(&self) -> f32 {
        self.curve.length * 0.0025
    }
}

impl Quote {
    /// per piece: the TrackCost patent on the thousands of track,
    /// the difficulty on every part, since version 1.1 the BridgeCost and TunnelCost patents on
    /// theirs, then each part up to the next $1 000. `patents`: of track, bridges and tunnels.
    pub fn priced(mut self, patents: [f32; 3], difficulty: f32) -> Self {
        let [track, bridges, tunnels] = patents;
        let mut sum = [0; 4];
        for p in &mut self.plan {
            p.parts = p.raw;
            p.parts[0] = ((p.raw[0] / 1000) as f32 * track) as i64 * 1000;
            for ((v, s), patent) in p.parts.iter_mut().zip(&mut sum).zip([1.0, 1.0, bridges, tunnels]) {
                *v = (((*v as f32 * difficulty) as i64 as f32 * patent) as i64 + 999) / 1000 * 1000;
                *s += *v;
            }
        }
        [self.track, self.earthworks, self.bridges, self.tunnels] = sum;
        self.total = sum.iter().sum();
        self
    }

    /// What each piece of a plan is paid for and what it is worth once laid: the whole price is
    /// shared out evenly in whole dollars, and a piece is worth
    /// its share less that of the earthworks, which a rival counts in.
    pub fn shares(plan: &[Quote], rival: bool) -> (i64, i64) {
        let n = plan.iter().map(|q| q.plan.len() as i64).sum::<i64>().max(1);
        let paid = plan.iter().map(|q| q.total).sum::<i64>() / n;
        let earth = plan.iter().map(|q| q.earthworks).sum::<i64>() / n;
        (paid, if rival { paid } else { paid - earth })
    }

    /// The whole plan as one polyline (preview).
    pub fn polyline(&self, per_piece: usize) -> Vec<[f32; 3]> {
        self.plan.iter().flat_map(|p| p.curve.polyline(per_piece)).collect()
    }
}

/// A square of ground in cells, around a city or an industry.
#[derive(Clone, Copy)]
pub struct Grid {
    /// Its middle and how it is turned; one of its units in the world.
    pub at: [f32; 2],
    pub turn: f32,
    pub scale: f32,
    /// How many cells a side has, and how wide one is.
    pub side: usize,
    pub step: f32,
    /// Track takes cells up to so many before the one it is in, and one more after it.
    pub around: i64,
}

impl Grid {
    /// The middles of its cells, one row along its own y after the other.
    pub fn cells(self) -> impl Iterator<Item = [f32; 2]> {
        let (s, c) = self.turn.sin_cos();
        let along = move |k: usize| (k as f32 - self.side as f32 * 0.5 + 0.5) * self.step * self.scale;
        (0..self.side * self.side).map(move |k| {
            let (x, y) = (along(k / self.side), along(k % self.side));
            [self.at[0] + x * c - y * s, self.at[1] + x * s + y * c]
        })
    }
}

/// Ground a piece of track keeps free of the buildings of cities and of what stands in the yards of
/// industries (by the rules of version 1.1).
pub struct Clearance<'a> {
    curve: &'a Curve,
    /// Its bridges and tunnels, from where to where.
    spans: Vec<(structures::Kind, f32, f32)>,
}

impl<'a> Clearance<'a> {
    /// Of one piece, built or planned.
    pub fn new(structures: &structures::Structures, curve: &'a Curve, spans: &[structures::Span]) -> Self {
        Self { curve, spans: spans.iter().map(|x| (x.kind, x.start, x.start + structures.span_len(x))).collect() }
    }

    /// How far from the track nothing may stand `s` along it; anything may above a tunnel, but for
    /// its mouths.
    fn reach(&self, s: f32) -> f32 {
        match self.spans.iter().find(|x| (x.1..=x.2).contains(&s)) {
            None => 85.0,
            Some(&(structures::Kind::Tunnel, from, to)) if s - from >= 85.0 && to - s >= 85.0 => 0.0,
            Some(_) => 165.0,
        }
    }

    /// Whether what stands within `far` of `p` minds it at all: by the box around it only.
    pub fn near(&self, p: [f32; 2], far: f32) -> bool {
        let b = self.curve.ends().1;
        let (x, y) = ((b[0] + b[2]) * 0.5 - p[0], (b[1] + b[3]) * 0.5 - p[1]);
        x * x + y * y - ((b[2] - b[0]).powi(2) + (b[3] - b[1]).powi(2)) * 1.125 <= far * far
    }

    /// Mark the cells of `grid` whose middles are within its reach there, in the grid's own units;
    /// whether there are any. The track is looked at once a cell.
    pub fn mark(&self, grid: &Grid, cells: &mut [bool]) -> bool {
        let n = ((self.curve.length / grid.step) as usize).max(2);
        let (sin, cos) = grid.turn.sin_cos();
        let half = grid.side as f32 * 0.5;
        let mut any = false;
        for t in (0..n).map(|i| i as f32 / (n - 1) as f32) {
            let q = self.curve.point(t);
            let (dx, dy) = ((q[0] - grid.at[0]) / grid.scale, (q[1] - grid.at[1]) / grid.scale);
            let p = [dx * cos + dy * sin, dy * cos - dx * sin];
            let reach = self.reach(self.curve.length * t).powi(2);
            let [rows, cols] = p.map(|v| {
                let k = (v / grid.step + half - 0.5) as i64;
                (k - grid.around).max(0)..(k + grid.around + 2).min(grid.side as i64)
            });
            for r in rows {
                for c in cols.clone() {
                    let off = [r, c].map(|k| (k as f32 - half + 0.5) * grid.step);
                    if (off[0] - p[0]).powi(2) + (off[1] - p[1]).powi(2) <= reach {
                        cells[r as usize * grid.side + c as usize] = true;
                        any = true;
                    }
                }
            }
        }
        any
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Network {
    /// Human seats are contiguous. Old saves and solo games leave this at zero.
    #[serde(skip)]
    pub(crate) humans: usize,
    /// Owner given to pieces and stations built next (`Game` sets it to the acting player).
    #[serde(default)]
    pub builder: usize,
    pub nodes: Vec<Node>,
    pub pieces: Vec<Piece>,
    pub stations: Vec<Station>,
    /// What our way-finding knows of the track.
    #[serde(skip)]
    pub(crate) rail: crate::ways::Kept,
}

impl Network {
    pub(crate) fn add_node(&mut self, pos: [f32; 3], out: f32) -> NodeId {
        self.nodes.push(Node { pos, out: wrap(out), pieces: Vec::new(), signal: false });
        self.nodes.len() - 1
    }

    pub(crate) fn add_piece(&mut self, a: NodeId, b: NodeId, curve: Curve) -> PieceId {
        let id = self.pieces.len();
        self.pieces.push(Piece {
            #[cfg(feature = "multiplayer")]
            session_id: 0,
            a,
            b,
            curve,
            spans: Vec::new(),
            owner: self.builder,
            overlap: false,
            value: 0,
        });
        self.nodes[a].pieces.push(id);
        self.nodes[b].pieces.push(id);
        id
    }

    /// A node can take one more piece when it ends exactly one piece.
    pub fn is_open(&self, n: NodeId) -> bool {
        self.nodes[n].pieces.len() == 1
    }

    /// Nearest node of any kind within `radius`.
    pub fn node_near(&self, p: [f32; 2], radius: f32) -> Option<NodeId> {
        (0..self.nodes.len())
            .filter(|&n| !self.nodes[n].pieces.is_empty())
            .map(|n| (n, (self.nodes[n].pos[0] - p[0]).powi(2) + (self.nodes[n].pos[1] - p[1]).powi(2)))
            .filter(|(_, d)| *d <= radius * radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    }

    /// Nearest open node within `radius` world units.
    pub fn open_node_near(&self, p: [f32; 2], radius: f32) -> Option<NodeId> {
        (0..self.nodes.len())
            .filter(|&n| self.is_open(n))
            .map(|n| {
                let q = self.nodes[n].pos;
                (n, ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt())
            })
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    }

    /// What a city's station is called, with `@CITY` for the city: each railroad has
    /// its own of the names of a kind, or the next that no rival's station in the city has.
    pub fn station_called(&self, s: usize) -> &str {
        let (mut taken, mut name) = (Vec::new(), "@CITY");
        for t in self.stations[..=s].iter().filter(|t| t.serves == self.stations[s].serves) {
            let list = &t.def.names;
            let mut turn = (0..list.len()).map(|k| list[(t.owner + k) % list.len()].as_str());
            name = turn.clone().find(|n| !taken.contains(n)).or_else(|| turn.next()).unwrap_or("@CITY");
            if t.owner != 0 {
                taken.push(name);
            }
        }
        name
    }

    /// Validate a station placement; returns what it would serve.
    /// One station per city and one annex per industry for each railroad.
    pub fn check_station(&self, world: &World, centre: [f32; 2], heading: f32, owner: usize) -> Result<Serves> {
        let serves = self.check_serves(world, centre, owner)?;
        self.check_ground(world, centre, heading)?;
        Ok(serves)
    }

    /// The city or industry a station at `centre` would serve, unless `owner` has one there.
    pub fn check_serves(&self, world: &World, centre: [f32; 2], owner: usize) -> Result<Serves> {
        // also on a bridge (version 1.1)
        ensure!(!world.in_water(centre), "Cannot place in the water.");
        let serves = station_target(world, centre).ok_or_else(|| anyhow::anyhow!("Must place near industry or city"))?;
        self.check_free(world, serves, owner)?;
        Ok(serves)
    }

    /// One station per city and one annex per industry for each railroad.
    fn check_free(&self, world: &World, serves: Serves, owner: usize) -> Result<()> {
        if self.stations.iter().any(|s| s.serves == serves && s.owner == owner) {
            match serves {
                Serves::City(c) => bail!("{} already has a depot", world.cities[c].name),
                Serves::Industry(i) => bail!("{} already has an annex", crate::producers::industry_name(world, i)),
            }
        }
        Ok(())
    }

    /// Room for a station standing free, with its own piece of track.
    fn check_ground(&self, world: &World, centre: [f32; 2], heading: f32) -> Result<()> {
        let (dx, dy) = (heading.cos() * STATION_HALF, heading.sin() * STATION_HALF);
        for k in 0..=4 {
            let f = k as f32 / 2.0 - 1.0;
            ensure!(!world.is_wet_at([centre[0] + dx * f, centre[1] + dy * f]), "Station on water");
        }
        Ok(())
    }

    /// Build a station: a straight piece of 2*STATION_HALF along `heading`.
    pub fn build_station(&mut self, world: &World, centre: [f32; 2], heading: f32) -> Result<usize> {
        let serves = self.check_station(world, centre, heading, self.builder)?;
        self.build_station_for(world, centre, heading, serves)
    }

    /// A station for a place named by its builder, however far it is (a rival's CREATEDEPOT
    /// carries the place).
    pub fn build_station_for(&mut self, world: &World, centre: [f32; 2], heading: f32, serves: Serves) -> Result<usize> {
        self.check_free(world, serves, self.builder)?;
        self.check_ground(world, centre, heading)?;
        let h = wrap(heading);
        let (dx, dy) = (h.cos() * STATION_HALF, h.sin() * STATION_HALF);
        let z = world.height_at(centre);
        let pa = [centre[0] - dx, centre[1] - dy, z];
        let pb = [centre[0] + dx, centre[1] + dy, z];
        let curve = Curve::new(pa, h, pb, h).expect("station has length");
        let a = self.add_node(pa, h + PI);
        let b = self.add_node(pb, h);
        let piece = self.add_piece(a, b, curve);
        let s = self.add_station(world, piece, serves, false);
        self.settle(s);
        Ok(s)
    }

    /// How the building of a rival's station on platform `p` is turned: towards what it
    /// serves, square to the track two thirds along it. `flip`: that is on the left.
    pub(crate) fn building_turned(&self, p: PieceId, flip: bool) -> f32 {
        let square = self.pieces[p].curve.direction(2.0 / 3.0) + PI / 2.0;
        if flip { square } else { square + PI }
    }

    /// The first free place in the list of stations of player `p`.
    pub(crate) fn free_slot(&self, p: usize) -> usize {
        (0..).find(|&n| !self.stations.iter().any(|s| s.owner == p && s.slot == n)).unwrap_or(0)
    }

    /// Make track piece `piece` the platform of a new station.
    pub fn add_station(&mut self, world: &World, piece: PieceId, serves: Serves, flip: bool) -> usize {
        let index = self.stations.len();
        let name = match serves {
            Serves::City(c) => world.cities[c].name.clone(),
            Serves::Industry(i) => format!("{} Annex", world.industry_types[world.industries[i].ty].name),
        };
        let mut s = Station { owner: self.builder, slot: self.free_slot(self.builder), flip, ..Station::new(&name, piece, serves) };
        s.become_kind(world.new_station(serves, self.builder));
        self.stations.push(s);
        index
    }

    /// Direction a new piece leaves node `n` toward `toward` (the original…): a free end
    /// keeps its heading; a node inside the track picks the tangent closer to `toward`,
    /// and that side must still have room (two links per end).
    pub fn start_heading(&self, n: NodeId, toward: [f32; 2]) -> Result<f32> {
        let node = &self.nodes[n];
        if node.pieces.len() == 1 {
            return Ok(node.out);
        }
        ensure!(node.pieces.len() < 3, "Junction is full (at most 3 pieces)");
        let chord = (toward[1] - node.pos[1]).atan2(toward[0] - node.pos[0]);
        let h = if turn(node.out, chord) <= PI / 2.0 { node.out } else { wrap(node.out + PI) };
        let same = node.pieces.iter().filter(|&&q| turn(self.away(q, n), h) < PI / 2.0).count();
        ensure!(same < 2, "Junction is full (two branches already)");
        Ok(h)
    }

    /// The direction in which new track arrives at node `n`, seen from `toward`: along the piece that
    /// starts there, as it is. Turned round twice its last digit would be lost.
    fn arrival(&self, n: NodeId, toward: [f32; 2]) -> Result<f32> {
        let out = self.start_heading(n, toward)?;
        Ok(match self.nodes[n].pieces[..] {
            [q] if self.pieces[q].a == n => self.pieces[q].curve.heading(0.0),
            _ => wrap(out + PI),
        })
    }

    /// Open ends of `owner`'s track in the order the original steps through them (pieces as
    /// built, the first end of each before the second).
    pub fn open_ends(&self, owner: usize) -> Vec<NodeId> {
        self.pieces.iter().filter(|p| p.owner == owner).flat_map(|p| [p.a, p.b]).filter(|&n| self.is_open(n)).collect()
    }

    /// Heading of piece `q` pointing away from node `n` into the piece.
    pub fn away(&self, q: PieceId, n: NodeId) -> f32 {
        let p = &self.pieces[q];
        p.curve.ends().0[usize::from(p.a != n)]
    }

    /// Split track piece `p` at arc length `s`: the old
    /// piece keeps [0, s], a new piece takes [s, end], with new structures and free of charge.
    /// Both are ordinary curves between their ends (makes every
    /// piece anew from its ends and headings), so a slope goes level at the cut; only track with
    /// a profile of its own (ours, F10) keeps its shape. Returns the new node and the new piece.
    pub fn split(&mut self, world: &World, p: PieceId, s: f32, year: u32) -> Result<(NodeId, PieceId)> {
        let old = self.pieces[p].curve.clone();
        ensure!(s >= 1.0 && s <= old.length - 1.0, "Too close to the end of the track");
        let t = old.t_at(s);
        let (pm, hm) = (old.point(t), old.heading(t));
        let halves = Curve::new(old.point(0.0), old.heading(0.0), pm, hm).zip(Curve::new(pm, hm, old.point(1.0), old.heading(1.0)));
        let (c1, c2) = halves.filter(|_| old.profile.is_empty()).unwrap_or_else(|| old.cut(t));
        let b = self.pieces[p].b;
        let m = self.add_node(pm, hm);
        let q = self.pieces.len();
        let (owner, overlap) = (self.pieces[p].owner, self.pieces[p].overlap);
        let v = self.pieces[p].value;
        let v1 = (t * v as f32) as i64;
        self.pieces[p].value = v1;
        // Neither half still names the original geometry.
        #[cfg(feature = "multiplayer")]
        {
            self.pieces[p].session_id = 0;
        }
        self.pieces.push(Piece {
            #[cfg(feature = "multiplayer")]
            session_id: 0,
            a: m,
            b,
            curve: c2,
            spans: Vec::new(),
            owner,
            overlap,
            value: ((1.0 - t) * v as f32) as i64,
        });
        // stations stay where they stand and keep the half they stop on; one on the first half
        // keeps its share of the way too, so trains stop as much sooner as it is shorter
        let beside = self.stations_on(p);
        for &st in &beside {
            self.settle(st);
            let (m, over) = (self.station_centre(st), self.stand(st, p).t > t);
            let st = &mut self.stations[st];
            st.moved = Some(m);
            if over {
                st.stands.retain(|x| x.piece != p);
                for x in std::iter::once(&mut st.piece).chain(&mut st.extra).filter(|x| **x == p) {
                    *x = q;
                }
            }
        }
        for x in &mut self.nodes[b].pieces {
            if *x == p {
                *x = q;
            }
        }
        self.nodes[m].pieces = vec![p, q];
        self.pieces[p].b = m;
        self.pieces[p].curve = c1;
        beside.into_iter().for_each(|st| self.settle(st));
        let had = self.pieces[p].spans.iter().find(|s| s.kind == structures::Kind::Bridge).map(|s| s.ty);
        self.fit_spans(world, p, year, had);
        self.fit_spans(world, q, year, had);
        Ok((m, q))
    }

    /// Find the bridges and tunnels of piece `k` anew, on the ground as it is.
    pub fn fit_spans(&mut self, world: &World, k: PieceId, year: u32, prefer: Option<usize>) {
        let p = &self.pieces[k];
        let samples = structures::sample(world, &world.structures, &p.curve);
        let beside = self.beside_tunnel(&p.curve, &samples, p.owner, Some(k));
        self.pieces[k].spans = structures::find(&world.structures, &p.curve, &samples, year, p.overlap, prefer, &beside);
    }

    /// Take piece `p` out: detached from its nodes, signals at both
    /// ends cleared; the last piece moves into slot `p`. Returns the old id of the moved
    /// piece (callers renumber their references with [`Network::renumber`]).
    pub fn remove_piece(&mut self, p: PieceId) -> PieceId {
        let (a, b) = (self.pieces[p].a, self.pieces[p].b);
        for n in [a, b] {
            // a junction's signal is its trunk's and stays when one of the branches goes
            let out = self.away(p, n);
            let branch = self.nodes[n].pieces.iter().any(|&q| q != p && turn(self.away(q, n), out) < PI / 2.0);
            self.nodes[n].pieces.retain(|&q| q != p);
            self.nodes[n].signal &= branch;
        }
        let last = self.pieces.len() - 1;
        self.pieces.swap_remove(p);
        if last != p {
            for n in [self.pieces[p].a, self.pieces[p].b] {
                for q in &mut self.nodes[n].pieces {
                    if *q == last {
                        *q = p;
                    }
                }
            }
        }
        for st in &mut self.stations {
            st.extra.retain(|&q| q != p);
            st.stands.retain(|x| x.piece != p);
            for q in std::iter::once(&mut st.piece).chain(st.extra.iter_mut()).chain(st.stands.iter_mut().map(|x| &mut x.piece)) {
                *q = Self::renumber(*q, p, last);
            }
        }
        for n in [a, b] {
            self.loosen(n);
        }
        last
    }

    /// Where only track on one side of node `n` is left, each piece has an open end of its own
    /// (the original links ends in pairs) and goes on away from itself.
    fn loosen(&mut self, n: NodeId) {
        let Some(&first) = self.nodes[n].pieces.first() else { return };
        let side = self.away(first, n);
        if self.nodes[n].pieces.iter().any(|&q| turn(self.away(q, n), side) > PI / 2.0) {
            return;
        }
        for q in self.nodes[n].pieces.split_off(1) {
            let m = self.add_node(self.nodes[n].pos, wrap(self.away(q, n) + PI));
            self.nodes[m].pieces = vec![q];
            if self.pieces[q].a == n {
                self.pieces[q].a = m;
            } else {
                self.pieces[q].b = m;
            }
        }
        self.nodes[n].out = wrap(side + PI);
    }

    /// Take station `s` out of the list (its piece is removed separately); the last station
    /// moves into slot `s`. Returns the old id of the moved station.
    pub fn remove_station(&mut self, s: usize) -> usize {
        self.stations.swap_remove(s);
        self.stations.len()
    }

    /// A piece id after [`Network::remove_piece`]`(removed)` moved `moved` into its slot.
    pub fn renumber(q: PieceId, removed: PieceId, moved: PieceId) -> PieceId {
        if q == moved { removed } else { q }
    }

    /// The signal at node `n`: the piece whose end it stands at (the
    /// trunk of a junction), and the pieces it leads to, the left one first.
    pub fn signal_view(&self, n: NodeId) -> Option<(PieceId, Vec<PieceId>)> {
        let at = &self.nodes[n].pieces;
        let side = |q: PieceId, ahead: bool| -> Vec<PieceId> {
            at.iter().copied().filter(|&x| x != q && (turn(self.away(x, n), self.away(q, n)) > PI / 2.0) == ahead).collect()
        };
        let &p = at
            .iter()
            .find(|&&q| at.len() > 2 && side(q, true).len() == 2)
            .or_else(|| at.iter().find(|&&q| self.pieces[q].b == n))
            .or(at.first())?;
        let mut next = side(p, true);
        let h = self.away(p, n) + PI;
        let o = self.nodes[n].pos;
        let left = |q: PieceId| {
            let c = &self.pieces[q].curve;
            let s = c.length.min(150.0);
            let e = c.point_at(if self.pieces[q].a == n { s } else { c.length - s });
            (e[1] - o[1]) * h.cos() - (e[0] - o[0]) * h.sin()
        };
        next.sort_by(|&a, &b| left(b).total_cmp(&left(a)));
        Some((p, next))
    }

    /// Block id of every piece: pieces joined through nodes without a
    /// signal share a block, so a signal is the only block boundary.
    pub fn blocks(&self) -> Vec<usize> {
        let mut id = vec![usize::MAX; self.pieces.len()];
        let mut next = 0;
        for start in 0..self.pieces.len() {
            if id[start] != usize::MAX {
                continue;
            }
            id[start] = next;
            let mut stack = vec![start];
            while let Some(p) = stack.pop() {
                for n in [self.pieces[p].a, self.pieces[p].b] {
                    if self.nodes[n].signal {
                        continue;
                    }
                    for &q in &self.nodes[n].pieces {
                        if id[q] == usize::MAX {
                            id[q] = next;
                            stack.push(q);
                        }
                    }
                }
            }
            next += 1;
        }
        id
    }

    /// Nearest track piece within `radius` of `p`: (piece, arc length).
    pub fn piece_near(&self, p: [f32; 2], radius: f32) -> Option<(PieceId, f32)> {
        let mut best: Option<(PieceId, f32, f32)> = None;
        for (k, piece) in self.pieces.iter().enumerate() {
            let c = &piece.curve;
            let n = ((c.length / 16.0) as usize).max(2);
            for i in 0..=n {
                let s = c.length * i as f32 / n as f32;
                let q = c.point_at(s);
                let d = ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt();
                if d <= radius && best.is_none_or(|b| d < b.2) {
                    best = Some((k, s, d));
                }
            }
        }
        best.map(|b| (b.0, b.1))
    }

    /// The track seen under the mouse: the first piece of `owner` the
    /// ray from `o` along `d` meets, by its boxes of rails, one around each copy of the 90 units
    /// long rail model, 45 to either side and 21 deep. Gives the piece, the arc length of the
    /// nearest box hit (box k of n stands for k/(n - 1) of the piece, so the first and the last
    /// for its ends) and how many times `d` away that is.
    pub fn under_ray(&self, o: [f32; 3], d: [f32; 3], owner: usize) -> Option<(PieceId, f32, f32)> {
        const TILE: f32 = 90.1;
        const HALF: f32 = 45.0;
        self.pieces.iter().enumerate().filter(|x| x.1.owner == owner).find_map(|(k, piece)| {
            let c = &piece.curve;
            // copies stand at 0, 90.1, ... up to the length, the last one cut short
            let last = (c.length / TILE) as usize;
            let mut best: Option<(f32, usize)> = None;
            for i in 0..=last {
                let from = i as f32 * TILE;
                let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                for x in [from, from + TILE * 0.5, from + TILE] {
                    let t = (x / c.length).min(1.0);
                    let (p, h) = (c.point(t), c.heading(t));
                    for side in [-HALF, HALF] {
                        for z in [p[2] - 21.0, p[2]] {
                            let q = [p[0] - h.sin() * side, p[1] + h.cos() * side, z];
                            for a in 0..3 {
                                (lo[a], hi[a]) = (lo[a].min(q[a]), hi[a].max(q[a]));
                            }
                        }
                    }
                }
                let (mut near, mut far) = (0.0f32, f32::MAX);
                for a in 0..3 {
                    let (x, y) = ((lo[a] - o[a]) / d[a], (hi[a] - o[a]) / d[a]);
                    (near, far) = (near.max(x.min(y)), far.min(x.max(y)));
                }
                if near <= far && best.is_none_or(|b| near < b.0) {
                    best = Some((near, i));
                }
            }
            best.map(|(near, i)| (k, if i == 0 { 0.0 } else { c.arc_at(i as f32 / last as f32) }, near))
        })
    }

    /// Where an end of `owner`'s new track catches on its own track, whatever the zoom: a track end with room left within 75 units in space, the
    /// last built of several; else the nearest within 75 on the ground, however high, of the points
    /// every 50 units of each piece, from 150 off its start to 150 off its end (1.0, and our own
    /// shaping: every 25 from 75), not on a bridge or in a tunnel. `not` is the node the track
    /// starts from.
    pub fn snap(&self, world: &World, p: [f32; 3], owner: usize, not: Option<NodeId>) -> Option<Target> {
        let mut near = SNAP * SNAP;
        let mut best = None;
        let per_unit = if shaping() { 0.04 } else { 0.02 };
        for (k, piece) in self.pieces.iter().enumerate().filter(|x| x.1.owner == owner) {
            for n in [piece.a, piece.b] {
                let q = self.nodes[n].pos;
                let d = (0..3).map(|a| (q[a] - p[a]).powi(2)).sum::<f32>();
                if Some(n) != not && self.nodes[n].pieces.len() < 3 && d < SNAP * SNAP {
                    (near, best) = (d, Some(Target::Node(n)));
                }
            }
            let dt = 1.0 / (piece.curve.length * per_unit);
            let mut t = dt * 3.0;
            while t <= 1.0 - dt * 3.0 {
                let q = piece.curve.point(t);
                let d = (q[1] - p[1]).powi(2) + (q[0] - p[0]).powi(2);
                if d < near {
                    let built =
                        piece.spans.iter().any(|v| (v.start..=v.start + world.structures.span_len(v)).contains(&(t * piece.curve.length)));
                    if !built {
                        (near, best) = (d, Some(Target::Piece(k, piece.curve.arc_at(t))));
                    }
                }
                t += dt;
            }
        }
        best
    }

    /// Where new track starts from the piece seen under the mouse at arc length `s`: its end, else that very point, also on a bridge. `None` where the end has
    /// no room.
    pub fn start_at(&self, p: PieceId, s: f32) -> Option<Target> {
        let len = self.pieces[p].curve.length;
        let end = if s <= 0.5 {
            self.pieces[p].a
        } else if s >= len - 0.5 {
            self.pieces[p].b
        } else {
            return Some(Target::Piece(p, s));
        };
        (self.nodes[end].pieces.len() < 3).then_some(Target::Node(end))
    }

    /// The track within 200 units of arc length `s` of piece `p`, on through its neighbours: new
    /// track joined there does not cross it. Pieces with the part of t left out.
    pub fn attached(&self, p: PieceId, s: f32) -> Vec<Attached> {
        let mut out = Vec::new();
        self.reach_along(p, s, 200.0, &mut out);
        out
    }

    fn reach_along(&self, p: PieceId, s: f32, by: f32, out: &mut Vec<Attached>) {
        let piece = &self.pieces[p];
        let len = piece.curve.length;
        let (lo, hi) = (s - by, s + by);
        out.push((p, lo / len, hi / len));
        for (n, over) in [(piece.a, -lo), (piece.b, hi - len)] {
            if over <= 0.0 || out.len() > 64 {
                continue;
            }
            let out_h = self.away(p, n);
            for &q in self.nodes[n].pieces.iter().filter(|&&q| q != p && turn(self.away(q, n), out_h) > PI / 2.0) {
                let half = over * 0.5;
                let at = if self.pieces[q].a == n { half } else { self.pieces[q].curve.length - half };
                self.reach_along(q, at, half, out);
            }
        }
    }

    fn attached_node(&self, n: NodeId) -> Vec<Attached> {
        let mut out = Vec::new();
        for &p in &self.nodes[n].pieces {
            let s = if self.pieces[p].a == n { 0.0 } else { self.pieces[p].curve.length };
            out.extend(self.attached(p, s));
        }
        out
    }

    /// Price a track piece from node `from` to a target point or node. That of a
    /// rival (`owner` > 0) only ever meets an open end or, for its other platforms, the line just
    /// laid, and goes on along it away from the start; the player's as the original's track tool:
    /// in the direction of the piece caught, and only when that cannot be built the other way.
    pub fn quote(&self, world: &World, from: NodeId, to: Target, year: u32, owner: usize) -> Result<Quote> {
        let start = self.nodes[from].pos;
        let h0 = self.start_heading(from, self.target_xy(to))?;
        if let Target::Node(n) = to {
            ensure!(n != from, "End must differ from the start");
        }
        let mut skip = self.attached_node(from);
        skip.extend(self.target_attached(to));
        self.quote_from(world, start, h0, to, year, &skip, owner)
    }

    /// Price a rival's joint from the end `from` of a platform to the node `to` of the line beside it.
    pub fn quote_joint(&self, world: &World, from: NodeId, to: NodeId, year: u32, owner: usize) -> Result<Quote> {
        let h0 = self.start_heading(from, self.target_xy(Target::Node(to)))?;
        self.quote_plain(world, self.nodes[from].pos, h0, Target::Node(to), year, owner)
    }

    /// Price track of which nothing is asked: one piece, however it turns or climbs and whatever it
    /// crosses.
    pub fn quote_plain(&self, world: &World, start: [f32; 3], h0: f32, to: Target, year: u32, owner: usize) -> Result<Quote> {
        let all: Vec<Attached> = (0..self.pieces.len()).map(|q| (q, f32::MIN, f32::MAX)).collect();
        self.quote_from(world, start, h0, to, year, &all, owner).or_else(|e| match e.downcast::<Refused>()? {
            r if r.price.is_empty() => Err(r.into()),
            mut r => Ok(r.price.remove(0)),
        })
    }

    /// Ground point of a target.
    pub fn target_xy(&self, to: Target) -> [f32; 2] {
        match to {
            Target::Node(n) => [self.nodes[n].pos[0], self.nodes[n].pos[1]],
            Target::Point(p) | Target::At(p, _) | Target::Turned(p, ..) => p,
            Target::Piece(q, s) => {
                let p = self.pieces[q].curve.point_at(s);
                [p[0], p[1]]
            }
        }
    }

    /// Price a piece starting at a free point (build command start segment −1): it
    /// leaves straight toward the target. Only rivals' depots and F10 begin so: in the original a
    /// player's first piece starts at a station, as all that follow at own track.
    pub fn quote_free(&self, world: &World, start: [f32; 2], to: Target, year: u32, owner: usize) -> Result<Quote> {
        let end = self.target_xy(to);
        let h0 = heading_of(end[0] - start[0], end[1] - start[1]);
        let z = structures::surface(world, start).0;
        self.quote_headed(world, [start[0], start[1], z], h0, to, year, owner)
    }

    /// Price a piece from a free point at a given height and in a given direction.
    pub fn quote_headed(&self, world: &World, start: [f32; 3], h0: f32, to: Target, year: u32, owner: usize) -> Result<Quote> {
        self.quote_from(world, start, h0, to, year, &self.target_attached(to), owner)
    }

    /// Track at the target end (not crossings).
    pub(crate) fn target_attached(&self, to: Target) -> Vec<Attached> {
        match to {
            Target::Node(n) => self.attached_node(n),
            Target::Piece(q, s) => self.attached(q, s),
            Target::Point(_) | Target::At(..) | Target::Turned(..) => Vec::new(),
        }
    }

    /// Where on the track `to` is.
    pub(crate) fn place_of(&self, to: Target) -> [f32; 3] {
        match to {
            Target::Node(n) => self.nodes[n].pos,
            Target::Piece(q, s) => self.pieces[q].curve.point_at(s),
            Target::Turned(p, z, _) | Target::At(p, z) => [p[0], p[1], z],
            Target::Point(p) => [p[0], p[1], 0.0],
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn quote_from(
        &self,
        world: &World,
        start: [f32; 3],
        h0: f32,
        to: Target,
        year: u32,
        skip: &[Attached],
        owner: usize,
    ) -> Result<Quote> {
        let (h0, back) = (wrap(h0), [start[0], start[1]]);
        let facing = owner >= self.humans.max(1);
        // ends on existing track: arrive along its axis, through a side with room
        let sides = match to {
            Target::Node(n) if facing || shaping() => vec![self.arrival(n, back)?],
            Target::Node(n) => {
                let at = &self.nodes[n].pieces;
                ensure!(at.len() < 3, "Junction is full (at most 3 pieces)");
                match at.iter().max() {
                    Some(&last) if at.len() == 2 => {
                        let h = self.away(last, n);
                        vec![h, wrap(h + PI)]
                    }
                    Some(&last) => vec![self.away(last, n)],
                    None => vec![self.arrival(n, back)?],
                }
            }
            Target::Piece(q, s) => {
                let c = &self.pieces[q].curve;
                ensure!(s >= 1.0 && s <= c.length - 1.0, "Too close to the end of the track");
                let t = c.t_at(s);
                let (pos, h) = (c.point(t), c.heading(t));
                if facing || shaping() {
                    // along whichever direction faces the start (Y junction)
                    let chord = (start[1] - pos[1]).atan2(start[0] - pos[0]);
                    vec![if turn(h, chord) <= PI / 2.0 { wrap(h + PI) } else { h }]
                } else {
                    vec![h, wrap(h + PI)]
                }
            }
            _ => return self.quote_way(world, start, h0, to, None, year, skip, owner),
        };
        let mut out = Err(anyhow::anyhow!("Too short"));
        for h in sides {
            out = self.quote_way(world, start, h0, to, Some(h), year, skip, owner);
            if out.is_ok() {
                break;
            }
        }
        out
    }

    /// `h1`: the direction in which it joins existing track.
    #[allow(clippy::too_many_arguments)]
    fn quote_way(
        &self,
        world: &World,
        start: [f32; 3],
        h0: f32,
        to: Target,
        h1: Option<f32>,
        year: u32,
        skip: &[Attached],
        owner: usize,
    ) -> Result<Quote> {
        let (mut end, h1) = match to {
            Target::Node(n) => (self.nodes[n].pos, h1.unwrap_or(0.0)),
            Target::Turned(p, z, h) => ([p[0], p[1], z], wrap(h)),
            Target::Point(p) | Target::At(p, _) => {
                let z = match to {
                    Target::At(_, z) => z,
                    _ => structures::surface(world, p).0,
                };
                // close to the start's direction the track stays straight (ours; symmetric signed angle)
                let mut off = wrap((p[1] - start[1]).atan2(p[0] - start[0]) - h0);
                if off > PI {
                    off -= TAU;
                }
                if shaping() && off.abs() < STRAIGHT {
                    let along = (p[0] - start[0]).hypot(p[1] - start[1]) * off.cos();
                    let q = [start[0] + along * h0.cos(), start[1] + along * h0.sin()];
                    let z = if matches!(to, Target::At(..)) { z } else { structures::surface(world, q).0 };
                    ([q[0], q[1], z], h0)
                } else {
                    ([p[0], p[1], z], free_end_heading(start, h0, [p[0], p[1], z]))
                }
            }
            Target::Piece(q, s) => {
                let c = &self.pieces[q].curve;
                (c.point(c.t_at(s)), h1.unwrap_or(0.0))
            }
        };
        // an end on the start itself goes 30 units on (squared distance under 30)
        if (0..3).map(|a| (end[a] - start[a]).powi(2)).sum::<f32>() < 30.0 {
            ensure!(!matches!(to, Target::Node(_) | Target::Piece(..)), "Too short");
            (end[0], end[1]) = (end[0] + 30.0 * h1.cos(), end[1] + 30.0 * h1.sin());
        }
        let free = matches!(to, Target::Point(_) | Target::At(..));
        let chord = (end[1] - start[1]).atan2(end[0] - start[0]);
        let off = turn(h0, wrap(chord));
        let bases = if free && shaping() && off > ARC_FROM {
            ensure!(off <= ARC_TO, "Turn too sharp");
            arc(world, start, h0, end)?
        } else {
            vec![Curve::new(start, h0, end, h1).ok_or_else(|| anyhow::anyhow!("Too short"))?]
        };
        // an end raised or lowered off the ground (or going on from one) keeps the plain
        // straight profile
        let grounded = |p: [f32; 3]| (p[2] - structures::surface(world, [p[0], p[1]]).0).abs() <= 40.0;
        let follow = shaping() && grounded(start) && grounded(end);

        // the bridge type of the track this one goes on from
        let mut bridge = self
            .nodes
            .iter()
            .find(|n| !n.pieces.is_empty() && (0..3).all(|k| (n.pos[k] - start[k]).abs() < 1.0))
            .and_then(|n| n.pieces.iter().find_map(|&q| self.pieces[q].spans.iter().find(|s| s.kind == structures::Kind::Bridge)))
            .map(|s| s.ty);
        // crossings with other track become overpasses on their own pieces
        let mut curves = Vec::new();
        let mut why = None;
        for curve in bases {
            let (mut p, mut h) = (curve.point(0.0), curve.heading(0.0));
            let (end, h1) = (curve.point(1.0), curve.heading(1.0));
            let found = self.crossings(world, &curve, skip);
            // One crossing, and every piece of the plan, the
            // ramps too, takes the bridges for overpasses
            let over = !found.is_empty();
            for x in found {
                if x.bridge {
                    why = Some(Refused::BRIDGE);
                }
                let dir = [x.heading.cos(), x.heading.sin()];
                let z = x.z + OVERPASS_RISE;
                let a = [x.at[0] - dir[0] * x.half, x.at[1] - dir[1] * x.half, z];
                let b = [x.at[0] + dir[0] * x.half, x.at[1] + dir[1] * x.half, z];
                curves.push((Curve::new(p, h, a, x.heading).ok_or_else(|| anyhow::anyhow!("Too close to a crossing"))?, true, false));
                curves.push((Curve::new(a, x.heading, b, x.heading).ok_or_else(|| anyhow::anyhow!("Too short"))?, true, true));
                (p, h) = (b, x.heading);
            }
            if !over {
                curves.push((curve, false, false));
            } else {
                curves.push((Curve::new(p, h, end, h1).ok_or_else(|| anyhow::anyhow!("Too close to a crossing"))?, true, false));
            }
        }
        // longer ones are laid in pieces of a third of the map's side (version 1.1)
        let Some(pieces) = in_pieces(&curves, 2.0 * world.map_half() / 3.0) else {
            let why = why.unwrap_or("Turn too sharp");
            return Err(Refused { why, plan: curves.into_iter().map(|(c, over, _)| (c, over)).collect(), price: Vec::new() }.into());
        };
        // the grade of the track the first piece leaves
        let mut slope = self
            .nodes
            .iter()
            .position(|n| (0..3).all(|k| (n.pos[k] - start[k]).abs() < 1.0))
            .and_then(|n| self.nodes[n].pieces.first().map(|&q| (n, q)))
            .map(|(n, q)| {
                let c = &self.pieces[q].curve;
                let (t, sign) = if self.pieces[q].a == n { (0.0, -1.0) } else { (1.0, 1.0) };
                let d = c.derivative(t);
                sign * d[2] / d[0].hypot(d[1]).max(1.0)
            });
        let mut q = Quote { plan: Vec::new(), h0, track: 0, earthworks: 0, bridges: 0, tunnels: 0, total: 0, through: None };
        for (mut curve, overlap, top) in pieces {
            if follow && !top {
                curve.follow(world, slope);
            }
            let d = curve.derivative(1.0);
            slope = Some(d[2] / d[0].hypot(d[1]).max(1.0));
            let samples = structures::sample(world, &world.structures, &curve);
            // 1.1 looks at the bend between samples ten apart
            let last = samples.len().saturating_sub(2);
            let bent = |i: usize, j: usize| turn(samples[i].heading, samples[j].heading) >= PI / 2.0;
            let sharp = (0..=last).any(|i| bent(i, i.saturating_sub(10)) || bent(i, (i + 10).min(last)));
            // the first piece that cannot be says why
            why = why.or(if samples.iter().any(|s| s.pitch.abs() > 40f32.to_radians()) {
                Some("Grade too steep")
            } else {
                sharp.then_some("Turn too sharp")
            });
            for p in samples[..samples.len().saturating_sub(2)].iter().map(|s| curve.point(s.t)) {
                if let Some(i) = crate::industries::building_at(world, [p[0], p[1]]) {
                    q.through = Some(if i.city.is_some() { "Intersects City" } else { "Intersects Industry" });
                }
            }
            let beside = self.beside_tunnel(&curve, &samples, owner, None);
            let spans = structures::find(&world.structures, &curve, &samples, year, overlap, bridge, &beside);
            if let Some(s) = spans.iter().rev().find(|s| s.kind == structures::Kind::Bridge && !overlap) {
                bridge = Some(s.ty);
            }
            let track = (((curve.length * 15.0) * 0.002) as i64).max(0) * 1000;
            let fill: f32 =
                samples.iter().filter(|s| s.class == structures::FILL || s.class == structures::CUT).map(|s| s.diff.abs()).sum();
            let earthworks = (fill * 0.005) as i64 * 1000;
            let sum = |k: structures::Kind| spans.iter().filter(|s| s.kind == k).map(|s| s.cost).sum::<i64>();
            let (bridges, tunnels) = (sum(structures::Kind::Bridge), sum(structures::Kind::Tunnel));
            q.plan.push(Planned { curve, spans, overlap, parts: [0; 4], raw: [track, earthworks, bridges, tunnels] });
        }
        if let Some(why) = why {
            let plan = q.plan.iter().map(|p| (p.curve.clone(), p.overlap)).collect();
            return Err(Refused { why, plan, price: vec![q] }.into());
        }
        Ok(q.priced([1.0; 3], 1.0))
    }

    /// Crossings of a planned curve with existing track: both
    /// are walked in `CROSS_STEPS`, even in t, the new one only up to its last whole step but one, the
    /// other past its start; where they meet within 230 in height is a crossing, at the step of
    /// the existing track after it. `skip`: parts of t of pieces the new track is joined to.
    /// Crossings closer than 1000 along the new track become one overpass: the place of the
    /// later one, the direction of the new track at the first.
    pub fn crossings(&self, world: &World, curve: &Curve, skip: &[Attached]) -> Vec<Crossing> {
        // ground box of a run of points, to pass over pairs that cannot meet
        let ground = |p: &[[f32; 3]]| {
            let none = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
            p.iter().fold(none, |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])])
        };
        let apart = |a: [f32; 4], b: [f32; 4]| a[0] > b[2] + 1.0 || b[0] > a[2] + 1.0 || a[1] > b[3] + 1.0 || b[1] > a[3] + 1.0;
        // (counted up and rounded each time: that decides whether the last one falls on the very end)
        let step = |c: &Curve| 1.0 / (c.length * CROSS_STEPS);
        let steps = |c: &Curve| {
            let by = step(c);
            std::iter::successors(Some(0.0f32), move |t| Some(t + by))
        };
        let dt = step(curve);
        let mine: Vec<_> = steps(curve).take((curve.length * CROSS_STEPS) as usize).map(|t| curve.point(t)).collect();
        if mine.len() < 2 {
            return Vec::new();
        }
        let my_box = ground(&mine);
        // and of every eight steps of it
        let my_boxes: Vec<_> = (0..mine.len() - 1).step_by(8).map(|i| ground(&mine[i..mine.len().min(i + 9)])).collect();
        let (ma, mb) = (curve.point(0.0), curve.point(1.0));
        let d2 = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>();
        let mid = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|k| (a[k] + b[k]) * 0.5);
        // (t along the new track, piece, t along it)
        let mut found: Vec<(f32, PieceId, f32)> = Vec::new();
        for (k, piece) in self.pieces.iter().enumerate() {
            let c = &piece.curve;
            if apart(my_box, c.ends().1) {
                continue;
            }
            let (pa, pb) = (c.point(0.0), c.point(1.0));
            if d2(mid(ma, mb), mid(pa, pb)) >= 0.75 * (d2(ma, mb) + d2(pa, pb)) {
                continue;
            }
            let at: Vec<f32> = steps(c).take_while(|&t| t <= 1.0).collect();
            let theirs: Vec<_> = at.iter().map(|&t| c.point(t)).collect();
            if apart(my_box, ground(&theirs)) {
                continue;
            }
            let part = skip.iter().find(|x| x.0 == k);
            for (j, v) in theirs.windows(2).enumerate() {
                let u = at[j + 1];
                let their_box = ground(v);
                if part.is_some_and(|x| u >= x.1 && u <= x.2) || apart(my_box, their_box) {
                    continue;
                }
                let near = my_boxes.iter().enumerate().filter(|b| !apart(*b.1, their_box));
                for i in near.flat_map(|(b, _)| b * 8..(b * 8 + 8).min(mine.len() - 1)) {
                    let w = &mine[i..i + 2];
                    if (w[0][2] - v[1][2]).abs() <= OVERPASS_RISE
                        && !apart(ground(w), their_box)
                        && seg_cross(w[0], w[1], v[0], v[1]).is_some()
                    {
                        found.push(((i + 1) as f32 * dt, k, u));
                    }
                }
            }
        }
        let bridge = found.iter().any(|&(_, k, u)| {
            let (s, spans) = (u * self.pieces[k].curve.length, &self.pieces[k].spans);
            spans.iter().any(|b| b.kind == structures::Kind::Bridge && (b.start..=b.start + world.structures.span_len(b)).contains(&s))
        });
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f32, PieceId, f32)> = Vec::new();
        for x in found {
            match out.last_mut() {
                Some(y) if (x.0 - y.0) * curve.length < 1000.0 => (y.1, y.2) = (x.1, x.2),
                _ => out.push(x),
            }
        }
        out.into_iter()
            .map(|(t, k, u)| {
                let c = &self.pieces[k].curve;
                let (p, heading) = (c.point(u), curve.heading(t));
                let half = 500.0 * (c.heading(u) - heading).cos().abs() + 100.0;
                Crossing { at: [p[0], p[1]], z: p[2], heading, half, bridge }
            })
            .collect()
    }

    /// Other track of `owner` beside the tunnels of `curve`, on their right and on their left
    /// (1.1's): within 30 of the place of a double track. `not`: the piece itself.
    pub fn beside_tunnel(&self, curve: &Curve, samples: &[structures::Sample], owner: usize, not: Option<PieceId>) -> [Vec<PieceId>; 2] {
        let mid = curve.point(0.5);
        let close = |c: &Curve| {
            let q = c.point(0.5);
            (q[0] - mid[0]).hypot(q[1] - mid[1]) < curve.length + c.length + 200.0
        };
        let others = self.pieces.iter().enumerate().filter(|&(k, p)| p.owner == owner && Some(k) != not && close(&p.curve));
        let others: Vec<(PieceId, &Curve)> = others.map(|x| (x.0, &x.1.curve)).collect();
        [-crate::parallel::SPACING, crate::parallel::SPACING].map(|by| {
            let found = samples.iter().filter(|s| s.class == structures::TUNNEL).filter_map(|s| {
                let p = curve.point(s.t);
                let q = [p[0] - s.heading.sin() * by, p[1] + s.heading.cos() * by];
                let near = others.iter().filter(|(_, c)| {
                    let b = c.ends().1;
                    q[0] > b[0] - 30.0 && q[1] > b[1] - 30.0 && q[0] < b[2] + 30.0 && q[1] < b[3] + 30.0
                });
                let near = near.map(|&(k, c)| (k, nearest_point(c, q).1)).min_by(|a, b| a.1.total_cmp(&b.1));
                near.filter(|n| n.1 < 30.0).map(|n| n.0)
            });
            let mut found: Vec<PieceId> = found.collect();
            found.dedup();
            found
        })
    }

    /// Open node at a free start point for a quoted piece (its open side faces back).
    pub fn add_free_start(&mut self, quote: &Quote) -> NodeId {
        self.add_node(quote.plan[0].curve.point(0.0), wrap(quote.h0 + PI))
    }

    /// Commit a quoted plan. Returns the far node (open when building to a point).
    pub fn build(&mut self, from: NodeId, to: Target, quote: Quote) -> NodeId {
        let last = quote.plan.len() - 1;
        let mut at = from;
        for (k, p) in quote.plan.into_iter().enumerate() {
            let end = match to {
                Target::Node(n) if k == last => n,
                Target::Piece(..) => unreachable!("split the piece first (Game::build_track)"),
                _ => self.add_node(p.curve.point(1.0), p.curve.heading(1.0)),
            };
            let id = self.add_piece(at, end, p.curve);
            self.pieces[id].spans = p.spans;
            self.pieces[id].overlap = p.overlap;
            at = end;
        }
        at
    }

    /// Station platforms: the station piece, then the parallel tracks beside it.
    pub fn station_tracks(&self, s: usize) -> Vec<PieceId> {
        let st = &self.stations[s];
        std::iter::once(st.piece).chain(st.extra.iter().copied()).collect()
    }

    /// Stations with track `p` on their lists.
    pub fn stations_on(&self, p: PieceId) -> Vec<usize> {
        (0..self.stations.len()).filter(|&s| self.stations[s].piece == p || self.stations[s].extra.contains(&p)).collect()
    }

    /// Track `p` is the first of a station.
    pub fn is_station_piece(&self, p: PieceId) -> bool {
        self.stations.iter().any(|s| s.piece == p)
    }

    /// Station `s` has room for one more track.
    pub fn takes_track(&self, s: usize) -> bool {
        self.stations[s].extra.len() + 1 < self.stations[s].def.tracks()
    }

    /// Where station `s` stands: over the middle of its piece until it was moved.
    pub fn station_centre(&self, s: usize) -> [f32; 3] {
        let st = &self.stations[s];
        st.moved.unwrap_or_else(|| self.pieces[st.piece].curve.point(0.5))
    }

    /// Where station `s`'s building is drawn: at its place, as in the original. With our track
    /// shaping beside the outermost of the owner's tracks on its side (more tracks than a station
    /// lists would run through it).
    pub fn station_building(&self, s: usize) -> [f32; 3] {
        let st = &self.stations[s];
        let (c, h) = (self.station_centre(s), self.station_heading(s));
        if !shaping() {
            return c;
        }
        let k = if st.flip { -1.0 } else { 1.0 };
        let side = [h.sin() * k, -h.cos() * k];
        let mut far = 0.0f32;
        for p in self.pieces.iter().filter(|p| p.owner == st.owner) {
            let at = closest_arc(&p.curve, [c[0], c[1]]).0;
            let q = p.curve.point_at(at);
            let d = [q[0] - c[0], q[1] - c[1]];
            let along = d[0] * h.cos() + d[1] * h.sin();
            let across = d[0] * side[0] + d[1] * side[1];
            let parallel = (p.curve.heading(p.curve.t_at(at)) - h).cos().abs() > 0.9;
            if along.abs() < 60.0 && parallel && across < 320.0 {
                far = far.max(across);
            }
        }
        [c[0] + side[0] * far, c[1] + side[1] * far, c[2]]
    }

    /// Direction of station `s`'s platform where it stands.
    pub fn station_heading(&self, s: usize) -> f32 {
        let c = &self.pieces[self.stations[s].piece].curve;
        let m = self.station_centre(s);
        c.heading(nearest_point(c, [m[0], m[1]]).0)
    }

    /// Own tracks beside a station the player has just built: those in front of it, not behind its building, within its influence radius.
    /// One below a bridge has the bridge's track only for want of others.
    pub fn attach_new_station(&mut self, s: usize) {
        self.stations[s].extra.clear();
        let found: Vec<PieceId> = (0..self.pieces.len()).filter(|&k| self.crosses(s, k)).collect();
        if let Some(&k) = found.first().filter(|_| !self.level_with(s, self.stations[s].piece)) {
            self.lead_with(s, k);
            self.stations[s].extra.clear();
            self.settle(s);
        }
        for k in found {
            self.add_track(s, k);
        }
    }

    /// A level line from station `s` can meet the box round the rails of piece `k` and its buffer
    /// stops, unless the piece is higher than the station throughout or far below it.
    fn level_with(&self, s: usize, k: PieceId) -> bool {
        let c = &self.pieces[k].curve;
        let n = ((c.length * 0.02) as usize).max(2);
        let zs = (0..n).map(|i| c.point(i as f32 / (n - 1) as f32)[2]);
        let (low, high) = zs.fold((f32::MAX, f32::MIN), |(l, h), z| (l.min(z), h.max(z)));
        let ends = c.point(0.0)[2].max(c.point(1.0)[2]);
        (low - RAILS..=high.max(ends + STOPS)).contains(&self.station_centre(s)[2])
    }

    /// Put track `k` on the list of station `s`: the nearest
    /// first, as many as it takes. The first is the station's own piece.
    fn add_track(&mut self, s: usize, k: PieceId) {
        let mut tracks = self.station_tracks(s);
        if tracks.contains(&k) {
            return;
        }
        let m = self.station_centre(s);
        let far = |q: PieceId| {
            let p = self.stand(s, q).at;
            (0..3).map(|a| (p[a] - m[a]).powi(2)).sum::<f32>()
        };
        let d = far(k);
        let at = tracks.iter().position(|&q| d < far(q)).unwrap_or(tracks.len());
        tracks.insert(at, k);
        tracks.truncate(self.stations[s].def.tracks());
        self.lead_with(s, tracks[0]);
        self.stations[s].extra = tracks[1..].to_vec();
        self.settle(s);
    }

    /// Make track `k` the first of station `s`, which stays where it stands.
    pub fn lead_with(&mut self, s: usize, k: PieceId) {
        let old = self.stations[s].piece;
        if old == k {
            return;
        }
        let m = self.station_centre(s);
        let c = &self.pieces[k].curve;
        let turned = (self.station_heading(s) - c.heading(nearest_point(c, [m[0], m[1]]).0)).cos() < 0.0;
        let st = &mut self.stations[s];
        st.extra.retain(|&q| q != k);
        st.extra.insert(0, old);
        st.piece = k;
        st.moved = Some(m);
        st.flip ^= turned;
    }

    /// Own piece `k` crosses the ray from station `s` straight away from its building within its
    /// radius.
    fn crosses(&self, s: usize, k: PieceId) -> bool {
        let (st, p) = (&self.stations[s], &self.pieces[k]);
        if k == st.piece || p.owner != st.owner || !self.level_with(s, k) {
            return false;
        }
        let (m, h) = (self.station_centre(s), self.station_heading(s));
        let (sin, cos) = h.sin_cos();
        let side = if st.flip { -1.0 } else { 1.0 };
        let seen = |q: [f32; 3]| {
            let (x, y) = (q[0] - m[0], q[1] - m[1]);
            (x * cos + y * sin, (y * cos - x * sin) * side)
        };
        let n = ((p.curve.length * 0.02) as usize).max(2);
        let t = |i: f32| i / (n - 1) as f32;
        let pts: Vec<[f32; 3]> = (0..n).map(|i| p.curve.point(t(i as f32))).collect();
        (1..n).any(|i| {
            let ((ua, va), (ub, vb)) = (seen(pts[i - 1]), seen(pts[i]));
            if (ua > 0.0) == (ub > 0.0) {
                return false;
            }
            let f = ua / (ua - ub);
            let q = p.curve.point(t((i - 1) as f32 + f));
            va + (vb - va) * f >= 0.0 && (0..3).map(|a| (q[a] - m[a]).powi(2)).sum::<f32>() <= st.def.influence_radius.powi(2)
        })
    }

    /// Own piece `k` runs past station `s` within its reach for new track: the point nearest to
    /// the station, and how far to the left of its platform's direction that is.
    fn passes(&self, s: usize, k: PieceId) -> Option<([f32; 3], f32)> {
        let (st, p) = (&self.stations[s], &self.pieces[k]);
        if p.owner != st.owner {
            return None;
        }
        let reach = match st.serves {
            Serves::Industry(_) => ANNEX_REACH,
            Serves::City(_) => st.def.influence_radius,
        };
        // no point of the piece is further from its start than it is long: most pieces are
        // far from most stations, and this spares looking for the nearest point of each
        let (m, a) = (self.station_centre(s), p.curve.point(0.0));
        if (a[0] - m[0]).hypot(a[1] - m[1]) > reach + p.curve.length + 1.0 {
            return None;
        }
        let tracks = self.station_tracks(s);
        if tracks.contains(&k) {
            return None;
        }
        // not the continuation of one of its tracks
        if [p.a, p.b].iter().any(|&n| self.nodes[n].pieces.iter().any(|q| tracks.contains(q))) {
            return None;
        }
        let h = self.station_heading(s);
        let q = p.curve.point(nearest_point(&p.curve, [m[0], m[1]]).0);
        // how much higher or lower it runs does not matter (version 1.1)
        let d = [q[0] - m[0], q[1] - m[1]];
        let dist = d[0].hypot(d[1]);
        let left = d[1] * h.cos() - d[0] * h.sin();
        (dist < reach && left.abs() > 0.75 * dist).then_some((q, left))
    }

    /// Where station `s` stands on its track `p`: the nearest place of the piece as that joined it.
    fn stand(&self, s: usize, p: PieceId) -> Stand {
        if let Some(x) = self.stations[s].stands.iter().find(|x| x.piece == p) {
            return *x;
        }
        let (m, c) = (self.station_centre(s), &self.pieces[p].curve);
        let t = nearest_point(c, [m[0], m[1]]).0;
        Stand { piece: p, t, at: c.point(t) }
    }

    /// Note where station `s` stands on the tracks that have joined it since. That stays when the
    /// station moves.
    pub fn settle(&mut self, s: usize) {
        self.stations[s].stands = self.station_tracks(s).into_iter().map(|p| self.stand(s, p)).collect();
    }

    /// The point of platform `p` that station `s` stands by (arc from `a`).
    pub fn stop_arc(&self, s: usize, p: PieceId) -> f32 {
        self.pieces[p].curve.arc_at(self.stand(s, p).t)
    }

    /// Where a train on its way finds that point: the curve's parameter there times
    /// the length, which is up to 2.4 % of the piece off the arc.
    pub fn stop_on_way(&self, s: usize, p: PieceId) -> f32 {
        self.stand(s, p).t * self.pieces[p].curve.length
    }

    /// Join the pieces `new`, just laid, to the stations they pass: each with room for it, whose own tracks it does not continue,
    /// nearer than its reach and to the side. A track on the building's side takes the station
    /// over to itself: it stands on the ground there (`ground`: how high that is).
    pub fn attach_station_tracks(&mut self, new: &[PieceId], ground: impl Fn([f32; 2]) -> f32) {
        for &k in new {
            for s in 0..self.stations.len() {
                if !self.takes_track(s) {
                    continue;
                }
                let Some((q, left)) = self.passes(s, k) else { continue };
                // the building stands to the right (the model's +X) unless flipped
                if (left > 0.0) == self.stations[s].flip {
                    self.stations[s].moved = Some([q[0], q[1], ground([q[0], q[1]])]);
                }
                self.add_track(s, k);
            }
        }
    }

    /// Shortest route by length (no reversing at junctions) from
    /// station `s0` to `s1`: ordered pieces with direction (true = a->b).
    pub fn route(&self, s0: usize, s1: usize) -> Option<Vec<(PieceId, bool)>> {
        let (from, to) = (self.station_tracks(s0), self.station_tracks(s1));
        if s0 != s1
            && let Some(&p) = from.iter().find(|p| to.contains(p))
        {
            return Some(self.along(s0, s1, p));
        }
        let starts: Vec<_> = from.iter().flat_map(|&p| [(p, true), (p, false)]).collect();
        let goals: Vec<_> = to.into_iter().filter(|p| !from.contains(p)).collect();
        self.search(&starts, &goals)
    }

    /// Along track `p` that both stations have on their lists, from the stop at `s0` to that at
    /// `s1`.
    fn along(&self, s0: usize, s1: usize, p: PieceId) -> Way {
        vec![(p, self.stop_arc(s1, p) > self.stop_arc(s0, p))]
    }

    /// Route from a train standing on platform `here` of `s0` to the nearest platform of `s1`.
    pub fn route_to(&self, s0: usize, here: PieceId, s1: usize) -> Option<Way> {
        let goals = self.station_tracks(s1);
        if goals.contains(&here) {
            return Some(self.along(s0, s1, here));
        }
        self.nearest(&[(here, true), (here, false)], &goals)
    }

    /// Routes of a loop leg by leg from platform `at` of station `s0`: at each stop
    /// its platforms, the nearest first, tried in turn until the stops after it can be reached too.
    /// Where the track it comes from is on the next station's list, only that one. Tracks in
    /// `busy` do not count at the first of them.
    pub fn plan_stops(&self, s0: usize, at: PieceId, stops: &[usize], busy: &[PieceId]) -> Option<Vec<Way>> {
        if crate::ways::smart() {
            return self.plan_known(s0, at, stops, busy);
        }
        self.plan_known(s0, at, stops, busy)
            .or_else(|| self.plan_rest((s0, at), stops, busy, &mut Known { any: true, ..Default::default() }))
    }

    /// The same by the ways the original finds, see `finds`.
    pub fn plan_known(&self, s0: usize, at: PieceId, stops: &[usize], busy: &[PieceId]) -> Option<Vec<Way>> {
        if crate::ways::smart() {
            return self.quickest_round(s0, &[at], stops, busy);
        }
        self.plan_rest((s0, at), stops, busy, &mut Default::default())
    }

    pub fn plan_by(&self, s0: usize, at: PieceId, stops: &[usize], busy: &[PieceId], any: bool) -> Option<Vec<Way>> {
        if any { self.plan_stops(s0, at, stops, busy) } else { self.plan_known(s0, at, stops, busy) }
    }

    /// The original finds this way to a platform. It goes by a table that knows one way from the
    /// platform to every track, the shortest, whichever end that comes in by, so a way that
    /// passes a track in the other direction than that one is none to it. Smarter trains go by all.
    pub fn finds(&self, way: &[(PieceId, bool)]) -> bool {
        if crate::ways::smart() {
            return true;
        }
        let [(from, _), between @ .., (to, on)] = way else { return true };
        let (_, dist, _) = self.explore(&[(*to, !on)], |p, _| p == *from);
        between.iter().all(|&(p, on)| dist[p][!on as usize] <= dist[p][on as usize])
    }

    /// The whole loop of a route: from each platform of the first stop in turn, the
    /// shortest of those that work; `None` when the stops cannot be joined platform by platform.
    /// It ends on the nearest platform of the first stop from which the second can be reached again.
    pub fn whole_loop(&self, stops: &[usize]) -> Option<Vec<Way>> {
        self.whole_loop_past(stops, &[])
    }

    /// The same without the tracks in `busy` at the second stop.
    pub fn whole_loop_past(&self, stops: &[usize], busy: &[PieceId]) -> Option<Vec<Way>> {
        let found = self.shortest_loop(stops, busy, false);
        if found.is_some() || crate::ways::smart() { found } else { self.shortest_loop(stops, busy, true) }
    }

    /// The original finds a whole loop of these stops.
    pub fn finds_loop(&self, stops: &[usize]) -> bool {
        self.shortest_loop(stops, &[], false).is_some()
    }

    fn shortest_loop(&self, stops: &[usize], busy: &[PieceId], any: bool) -> Option<Vec<Way>> {
        let [first, second, ..] = *stops else { return None };
        let mut rest = stops[1..].to_vec();
        if rest.last() != Some(&first) {
            rest.push(first);
        }
        rest.push(second);
        if crate::ways::smart() {
            let mut legs = self.quickest_round(first, &self.station_tracks(first), &rest, busy)?;
            legs.pop();
            return Some(legs);
        }
        let mut best: Option<(f32, Vec<Way>)> = None;
        for at in self.station_tracks(first) {
            let Some(legs) = self.plan_rest((first, at), &rest, busy, &mut Known { any, ..Default::default() }) else { continue };
            let long = self.pieces[at].curve.length + legs.iter().map(|l| self.way_length(l)).sum::<f32>();
            if best.as_ref().is_none_or(|b| long < b.0) {
                best = Some((long, legs));
            }
        }
        best.map(|(_, mut legs)| {
            legs.pop();
            legs
        })
    }

    fn plan_rest(&self, (s0, at): (usize, PieceId), stops: &[usize], busy: &[PieceId], known: &mut Known) -> Option<Vec<Way>> {
        let Some((&s, rest)) = stops.split_first() else { return Some(Vec::new()) };
        let tracks = self.station_tracks(s);
        if tracks.contains(&at) {
            if busy.contains(&at) {
                return None;
            }
            let mut plan = self.plan_rest((s, at), rest, &[], known)?;
            plan.insert(0, self.along(s0, s, at));
            return Some(plan);
        }
        if known.hopeless.contains(&(stops.len(), at)) {
            return None;
        }
        let mut ways: Vec<(f32, PieceId)> = Vec::new();
        for t in tracks.into_iter().filter(|t| !busy.contains(t)) {
            let way = known.ways.entry((at, t)).or_insert_with(|| {
                let way = self.search(&[(at, true), (at, false)], &[t])?;
                (known.any || self.finds(&way)).then(|| (self.way_length(&way), way))
            });
            if let Some((len, _)) = way {
                ways.push((*len, t));
            }
        }
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        // the original has room for four of them (1.0: three)
        for (_, t) in ways.into_iter().take(4) {
            if let Some(mut plan) = self.plan_rest((s, t), rest, &[], known) {
                plan.insert(0, known.ways[&(at, t)].clone().expect("found above").1);
                return Some(plan);
            }
        }
        known.hopeless.insert((stops.len(), at));
        None
    }

    /// Two tracks join at the near end of piece `at.0`, walked in direction `at.1`.
    pub fn joins(&self, at: (PieceId, bool)) -> bool {
        let entry = if at.1 { self.pieces[at.0].a } else { self.pieces[at.0].b };
        let ahead = self.away(at.0, entry);
        self.nodes[entry].pieces.iter().filter(|&&q| q != at.0 && turn(self.away(q, entry), ahead) >= PI / 2.0).count() >= 2
    }

    /// The piece after `at.0` (walked in direction `at.1`) where there is no switch and no signal
    /// between them.
    pub fn goes_on(&self, at: (PieceId, bool)) -> Option<(PieceId, bool)> {
        let exit = if at.1 { self.pieces[at.0].b } else { self.pieces[at.0].a };
        let next = self.other_branch(at, at.0)?;
        (!self.nodes[exit].signal && self.nodes[exit].pieces.len() == 2).then_some(next)
    }

    /// The way other than `taken` out of the far end of piece `at.0` (walked in direction `at.1`).
    pub fn other_branch(&self, at: (PieceId, bool), taken: PieceId) -> Option<(PieceId, bool)> {
        let exit = if at.1 { self.pieces[at.0].b } else { self.pieces[at.0].a };
        let arrive = self.away(at.0, exit);
        self.nodes[exit]
            .pieces
            .iter()
            .find(|&&q| {
                q != at.0 && q != taken && turn(self.away(q, exit), arrive) >= PI / 2.0 && self.pieces[q].owner == self.pieces[at.0].owner
            })
            .map(|&q| (q, self.pieces[q].a == exit))
    }

    /// The first way on out of the far end of piece `at.0` (walked in direction `at.1`): of two the left
    /// one, by where each of them points 150 from its own beginning, whichever end of it joins here.
    pub fn first_branch(&self, at: (PieceId, bool)) -> Option<(PieceId, bool)> {
        let one = self.other_branch(at, at.0)?;
        let Some(two) = self.other_branch(at, one.0) else { return Some(one) };
        let [a, b] = [one, two].map(|(q, on)| {
            let c = &self.pieces[q].curve;
            c.heading(150.0 / c.length) + if on { 0.0 } else { PI }
        });
        Some(if (a - b + PI).rem_euclid(TAU) < PI { two } else { one })
    }

    /// Length of the pieces of a way.
    fn way_length(&self, way: &[(PieceId, bool)]) -> f32 {
        way.iter().map(|w| self.pieces[w.0].curve.length).sum()
    }

    /// Dijkstra over (piece, direction) from `starts` (distance 0) to the first piece in
    /// `goals`, on the start piece owner's track. Each step costs both pieces it joins, as in the
    /// original's table of routes.
    pub fn search(&self, starts: &[(PieceId, bool)], goals: &[PieceId]) -> Option<Vec<(PieceId, bool)>> {
        if crate::ways::smart() {
            return self.quickest(starts, goals);
        }
        let (goal, _, prev) = self.explore(starts, |p, fwd| goals.contains(&p) && !starts.contains(&(p, fwd)));
        let mut cur = goal?;
        let mut path = vec![cur];
        while let Some(back) = prev[cur.0][cur.1 as usize] {
            path.push(back);
            cur = back;
        }
        path.reverse();
        Some(path)
    }

    /// The way from `starts` to the one of `goals` with the least track on it. (`search` counts most
    /// pieces twice, so among several goals it may end at another.)
    pub fn nearest(&self, starts: &[(PieceId, bool)], goals: &[PieceId]) -> Option<Vec<(PieceId, bool)>> {
        self.nearest_found(starts, goals, true)
    }

    /// The same, by ways the original does not find too (`any`) or only by those it does.
    pub fn nearest_found(&self, starts: &[(PieceId, bool)], goals: &[PieceId], any: bool) -> Option<Vec<(PieceId, bool)>> {
        if crate::ways::smart() {
            return self.search(starts, goals);
        }
        let ways = goals.iter().filter_map(|&g| self.search(starts, &[g])).filter(|w| any || self.finds(w));
        ways.min_by(|a, b| self.way_length(a).total_cmp(&self.way_length(b)))
    }

    /// What every piece keeps free: 85 beside open track, 165 beside a bridge and
    /// for 85 at either mouth of a tunnel, nothing over the rest of the tunnel.
    pub fn clearances(&self, structures: &structures::Structures) -> Vec<Clearance<'_>> {
        self.pieces.iter().map(|p| Clearance::new(structures, &p.curve, &p.spans)).collect()
    }

    /// Which pieces a train leaving station `s0` can get to: one walk for many "is there a route
    /// from here" questions.
    pub fn reach(&self, s0: usize) -> Vec<bool> {
        self.reach_from(&self.station_tracks(s0))
    }

    fn reach_from(&self, tracks: &[PieceId]) -> Vec<bool> {
        let starts: Vec<_> = tracks.iter().flat_map(|&p| [(p, true), (p, false)]).collect();
        let (_, dist, _) = self.explore(&starts, |_, _| false);
        dist.iter().map(|d| d.iter().any(|x| x.is_finite())).collect()
    }

    /// The same for a train that has first run through all of `stops`, platform by platform.
    pub fn reach_after(&self, stops: &[usize]) -> Vec<bool> {
        let mut ends = stops.first().map_or_else(Vec::new, |&s| self.station_tracks(s));
        for &s in stops.iter().skip(1) {
            let tracks = self.station_tracks(s);
            let mut next: Vec<PieceId> = Vec::new();
            for at in ends {
                let far = if tracks.contains(&at) { Vec::new() } else { self.reach_from(&[at]) };
                next.extend(tracks.iter().filter(|&&t| t == at || far.get(t) == Some(&true)));
            }
            next.sort_unstable();
            next.dedup();
            ends = next;
        }
        self.reach_from(&ends)
    }

    /// Whether `route(s0, s1)` to another station exists, given `reach(s0)`.
    pub fn reaches(&self, reach: &[bool], s1: usize) -> bool {
        self.station_tracks(s1).iter().any(|&p| reach[p])
    }

    /// Shortest ways from `starts` until a state `done` accepts is taken up; that state, and
    /// the length to and the state before every state met.
    #[allow(clippy::type_complexity)]
    fn explore(
        &self,
        starts: &[(PieceId, bool)],
        done: impl Fn(PieceId, bool) -> bool,
    ) -> (Option<(PieceId, bool)>, Vec<[f32; 2]>, Vec<[Option<(PieceId, bool)>; 2]>) {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let n = self.pieces.len();
        let Some(&(p0, _)) = starts.first() else { return (None, vec![[f32::INFINITY; 2]; n], vec![[None; 2]; n]) };
        let mut dist = vec![[f32::INFINITY; 2]; n];
        let mut prev = vec![[None::<(PieceId, bool)>; 2]; n];
        let mut heap = BinaryHeap::new();
        let key = |d: f32| Reverse((d * 16.0) as u64);
        for &(p, fwd) in starts {
            dist[p][fwd as usize] = 0.0;
            heap.push((key(0.0), p, fwd));
        }
        let mut goal = None;
        while let Some((Reverse(_), p, fwd)) = heap.pop() {
            if done(p, fwd) {
                goal = Some((p, fwd));
                break;
            }
            let d = dist[p][fwd as usize];
            let exit = if fwd { self.pieces[p].b } else { self.pieces[p].a };
            let arrive = self.away(p, exit);
            for &q in &self.nodes[exit].pieces {
                // continue through the node: the next piece leaves on the far side
                if q == p || turn(self.away(q, exit), arrive) < PI / 2.0 || self.pieces[q].owner != self.pieces[p0].owner {
                    continue;
                }
                let qf = self.pieces[q].a == exit;
                let nd = d + self.pieces[p].curve.length + self.pieces[q].curve.length;
                if nd < dist[q][qf as usize] && nd < NO_WAY {
                    dist[q][qf as usize] = nd;
                    prev[q][qf as usize] = Some((p, fwd));
                    heap.push((key(nd), q, qf));
                }
            }
        }
        (goal, dist, prev)
    }
}

/// One key press of IncreaseTrackElevation.
pub const RAISE_STEP: f32 = 20.0;

/// Height of the free end of the track being laid: the chosen height, or the
/// ground; over water at least 4 height units above the surface.
pub fn free_end_height(world: &World, p: [f32; 2], raised: Option<f32>) -> f32 {
    match structures::surface(world, p) {
        (h, true) => raised.unwrap_or(f32::MIN).max(h + 4.0 * crate::world::VERTICAL_SCALE),
        (h, false) => raised.unwrap_or(h),
    }
}

/// Raise or lower the free end by `step`: the first press starts
/// from the height it has now, later ones from the chosen height, which stays the same while
/// the cursor moves. Limits 50 height units … 2500 above that.
pub fn raise(world: &World, p: [f32; 2], raised: Option<f32>, step: f32) -> f32 {
    let z = raised.unwrap_or_else(|| free_end_height(world, p, None)) + step;
    let low = 50.0 * crate::world::VERTICAL_SCALE;
    if step > 0.0 { z.min(low + 2500.0) } else { z.max(low) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Node(NodeId),
    Point([f32; 2]),
    /// A free end at a chosen height.
    At([f32; 2], f32),
    /// A free end at a chosen height, arriving in a chosen direction.
    Turned([f32; 2], f32, f32),
    /// A point along a track piece (arc length): the piece is split there and the new
    /// track joins it tangentially (end t ∉ {0, 1}).
    Piece(PieceId, f32),
}

/// A piece and the part of its t (from, to) that new track is joined to.
pub type Attached = (PieceId, f32, f32);

/// How close an end has to be to catch on existing track.
pub const SNAP: f32 = 75.0;

/// Direction in which a free end arrives: from a point
/// ahead of the start, the further the longer the piece and the sharper the turn, to the end.
pub fn free_end_heading(start: [f32; 3], h0: f32, end: [f32; 3]) -> f32 {
    let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let len = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
    let (h, way) = (h0 as f64, (d[1] as f64).atan2(d[0] as f64));
    let a = turn((way - h) as f32, 0.0);
    let c = ((a * (1.0 / PI)) * (len * (1.0 / 3.0)) + len * 0.25) * 1.4;
    let ahead = [h.cos(), h.sin()].map(|k| (k * c as f64) as f32);
    heading_of(end[0] - (start[0] + ahead[0]), end[1] - (start[1] + ahead[1]))
}

/// A plan with all that is longer than `long` + 500 cut into pieces (version 1.1). What
/// is left after a cut is laid anew: where the track has to turn round for an end far behind it, that
/// can be longer every time, and there would be no end to it. None then; the original has no limit.
fn in_pieces(plan: &[(Curve, bool, bool)], long: f32) -> Option<Vec<(Curve, bool, bool)>> {
    let mut plan = plan.to_vec();
    let (mut i, mut cuts) = (0, 0);
    while i < plan.len() {
        let c = &plan[i].0;
        if c.length > long + 500.0 {
            let t = long / c.length;
            let (a, m, b) = (c.point(0.0), c.point(t), c.point(1.0));
            let (ha, hm, hb) = (c.heading(0.0), c.heading(t), c.heading(1.0));
            if let (Some(x), Some(y)) = (Curve::new(a, ha, m, hm), Curve::new(m, hm, b, hb)) {
                plan.splice(i..=i, [(x, false, false), (y, false, false)]);
                cuts += 1;
                if cuts > MOST_CUTS {
                    return None;
                }
            }
        }
        i += 1;
    }
    Some(plan)
}

/// A wide turn: the circle that leaves `start` along `h0` and reaches `end`, in cubics of at
/// most 60 degrees each, their joints on the ground where the grade allows.
fn arc(world: &World, start: [f32; 3], h0: f32, end: [f32; 3]) -> Result<Vec<Curve>> {
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let mut a = wrap(dy.atan2(dx) - h0);
    if a > PI {
        a -= TAU;
    }
    let sweep = 2.0 * a;
    // signed radius: left turns positive
    let r = dx.hypot(dy) / (2.0 * a.sin());
    let n = (sweep.abs() / (PI / 3.0)).ceil().max(1.0) as usize;
    let whole = (r * sweep).abs();
    let joint = |j: usize| {
        let phi = sweep * j as f32 / n as f32;
        let p = [start[0] + r * ((h0 + phi).sin() - h0.sin()), start[1] + r * (h0.cos() - (h0 + phi).cos())];
        let z = if j == 0 {
            start[2]
        } else if j == n {
            end[2]
        } else {
            let s = whole * j as f32 / n as f32;
            let (a, b) = (FOLLOW_GRADE * s, FOLLOW_GRADE * (whole - s));
            let low = (start[2] - a).max(end[2] - b);
            structures::surface(world, p).0.clamp(low, (start[2] + a).min(end[2] + b).max(low))
        };
        ([p[0], p[1], z], wrap(h0 + phi))
    };
    (0..n)
        .map(|j| {
            let ((a, ha), (b, hb)) = (joint(j), joint(j + 1));
            Curve::new(a, ha, b, hb).ok_or_else(|| anyhow::anyhow!("Too short"))
        })
        .collect()
}

/// Radius of the disk that turns a track end while the button is held.
pub const DISK: f32 = 200.0;

/// Direction a held track end takes from the cursor:
/// inside the disk of radius 200 around the end the original's straight-line stand-in for the
/// arc cosine, (1 - cos) * 90 degrees; outside it the end keeps its usual direction (`None`).
pub fn disk_heading(end: [f32; 2], cursor: [f32; 2]) -> Option<f32> {
    let d = [cursor[0] - end[0], cursor[1] - end[1]];
    let len = d[0].hypot(d[1]);
    if len >= DISK || len < 1e-3 {
        return None;
    }
    let h = (1.0 - d[0] / len) * PI / 2.0;
    Some(wrap(if d[1] < 0.0 { TAU - h } else { h }))
}

/// Centre and radius of the area where `station_target` finds `s`.
pub fn station_zone(world: &World, s: Serves) -> ([f32; 2], f32) {
    match s {
        Serves::City(c) => {
            let city = &world.cities[c];
            let r = 300.0 + 100.0 * city.level as f32;
            (city.pos, (600.0f32 * 600.0 + r * r).sqrt())
        }
        Serves::Industry(i) => {
            let h = world.industry_types[world.industries[i].ty].half_diag;
            (world.industries[i].at(), (500.0f32 * 500.0 + h * h).sqrt())
        }
    }
}

/// Station target near `p` (rural industries in
/// CREATEDEPOT): city when d² − (300 + 100·L)² < 600², rural industry when
/// d² − half_diag² < 500²; both found → the closer in 3D, ties to the industry.
pub fn station_target(world: &World, p: [f32; 2]) -> Option<Serves> {
    let d2 = |q: [f32; 2]| (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2);
    let city = world
        .cities
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let r = 300.0 + 100.0 * c.level as f32;
            (i, d2(c.pos) - r * r)
        })
        .filter(|c| c.1 < 600.0 * 600.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|c| c.0);
    let industry = world
        .industries
        .iter()
        .enumerate()
        .filter(|(_, i)| i.city.is_none())
        .map(|(k, i)| {
            let h = world.industry_types[i.ty].half_diag;
            (k, d2(i.at()) - h * h)
        })
        .filter(|c| c.1 < 500.0 * 500.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|c| c.0);
    let z = world.height_at(p);
    let d3 = |q: [f32; 2]| d2(q) + (world.height_at(q) - z).powi(2);
    match (city, industry) {
        (Some(c), Some(i)) if d3(world.cities[c].pos) < d3(world.industries[i].at()) => Some(Serves::City(c)),
        (_, Some(i)) => Some(Serves::Industry(i)),
        (Some(c), None) => Some(Serves::City(c)),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    /// Wherever its ends lie, new track comes to its end in whole pieces or is refused; with both on the
    /// map only when the one lies all but straight behind the other.
    #[test]
    fn long_track_has_an_end() {
        // the original's map and one with twice its sides
        for half in [13_440.0f32, 26_880.0] {
            long_track_ends_on(half);
        }
    }

    fn long_track_ends_on(half: f32) {
        let long = 2.0 * half / 3.0;
        let mut x = 7u64;
        let mut dice = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 12) as f32 / (1u64 << 52) as f32
        };
        let mut refused = [0; 2];
        for (off, far) in [1.0, 2.0, 5.0, 15.0].into_iter().enumerate() {
            for i in 0..3_000 {
                let mut at = |far: f32| [(dice() * 2.0 - 1.0) * half * far, (dice() * 2.0 - 1.0) * half * far, 100.0];
                let (a, mut b) = (at(1.0), at(far));
                if off == 0 && i % 2 == 1 {
                    // across all of the map
                    b = [-a[0], -a[1], a[2]];
                }
                let back = wrap((a[1] - b[1]).atan2(a[0] - b[0]));
                // every other one begins away from its end, 3 degrees to the side at most
                let h0 = wrap(if i % 2 == 0 { dice() * TAU } else { back + (dice() - 0.5) * 0.1 });
                let h1 = if i % 4 < 2 { free_end_heading(a, h0, b) } else { dice() * TAU };
                let Some(c) = Curve::new(a, h0, b, h1) else { continue };
                let Some(pieces) = in_pieces(&[(c.clone(), false, false)], long) else {
                    refused[off.min(1)] += 1;
                    let far = (a[0] - b[0]).hypot(a[1] - b[1]);
                    assert!(off > 0 || turn(h0, back) < 0.04 && far > 1.1 * 2.0 * half, "{a:?} {h0} -> {b:?} {h1}");
                    continue;
                };
                // (cut at that share of t, which is not quite the length)
                assert!(pieces.iter().all(|p| p.0.length < 1.5 * long));
                let ends = |c: &Curve| [(c.point(0.0), c.heading(0.0)), (c.point(1.0), c.heading(1.0))];
                let joined =
                    |p: ([f32; 3], f32), q: ([f32; 3], f32)| (0..3).all(|k| (p.0[k] - q.0[k]).abs() < 1.0) && turn(p.1, q.1) < 1e-2;
                assert!(pieces.windows(2).all(|w| joined(ends(&w[0].0)[1], ends(&w[1].0)[0])));
                assert!(joined(ends(&pieces[0].0)[0], ends(&c)[0]) && joined(ends(&pieces[pieces.len() - 1].0)[1], ends(&c)[1]));
            }
        }
        assert!(refused[0] > 0 && refused[1] > 1_000, "{refused:?}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn each_railroad_names_its_stations() {
        let mut net = Network::default();
        // the last came with a railroad that was bought
        let Ok(kinds) = crate::depots::Depots::load(&crate::world::install_dir(), None) else { return };
        for (owner, size, city) in [(0, 1, 0), (1, 1, 0), (2, 2, 0), (0, 3, 1), (3, 3, 1), (1, 1, 0)] {
            net.stations.push(Station { owner, def: kinds.sized(size).unwrap().clone(), ..Station::new("Dover", 0, Serves::City(city)) });
        }
        let names: Vec<_> = (0..6).map(|s| net.station_called(s)).collect();
        assert_eq!(names, ["Depot", "Landing", "Union Station", "Terminal", "Grand Central", "Crossing"].map(|n| format!("@CITY {n}")));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_tunnel_leaves_the_ground_above_it_free() {
        use crate::structures::Kind;
        let mut g = crate::game::Game::new(crate::world::World::load_us_east(&crate::world::install_dir()).unwrap());
        g.demo_tunnel().unwrap();
        let k = g.net.pieces.iter().position(|p| p.spans.iter().any(|s| s.kind == Kind::Tunnel)).unwrap();
        let p = &g.net.pieces[k];
        let x = p.spans.iter().find(|s| s.kind == Kind::Tunnel).unwrap();
        let (from, to) = (x.start.max(0.0), (x.start + g.world.structures.span_len(x)).min(p.curve.length));
        let all = g.net.clearances(&g.world.structures);
        // one narrow cell in the middle of a grid tells whether its place is taken
        let beside = |s: f32, off: f32| {
            let (q, h) = (p.curve.point(s / p.curve.length), p.curve.heading(s / p.curve.length));
            let at = [q[0] - h.sin() * off, q[1] + h.cos() * off];
            let grid = Grid { at, turn: 0.0, scale: 1.0, side: 41, step: 10.0, around: 20 };
            let mut cells = vec![false; grid.side * grid.side];
            all[k].mark(&grid, &mut cells);
            cells[cells.len() / 2]
        };
        assert!(beside(from + 40.0, 150.0) && !beside(from + 40.0, 170.0), "wide at the mouth");
        assert!(!beside((from + to) * 0.5, 10.0), "free above it");
    }

    /// Outside a tunnel no ground stands over the rails, on bent track and over crossings too:
    /// tunnels stand where the hill was measured, and the way to one is dug out. (Beside a track
    /// 300 higher on a slope the ground between the cells may lie 25 over the rails.) Nor on a
    /// bridge, but for a steep bank: there the map's own heights are under water, and the
    /// smoothed ground is not, or the bridge goes on to the next of the samples 33 apart.
    #[test]
    #[ignore = "needs the original game"]
    fn no_track_is_buried_outside_a_tunnel() {
        use crate::structures::Kind;
        let install = crate::world::install_dir();
        let Some((folder, _)) = crate::world::scenarios(&install).into_iter().find(|s| s.1 == "Germany") else { return };
        let mut g = crate::game::Game::new(crate::world::World::load_scenario(&install, &folder).unwrap());
        g.add_ai(3);
        g.rng = 7;
        g.start_cities(None);
        let dug = |g: &crate::game::Game| g.net.pieces.iter().any(|p| p.spans.iter().any(|s| s.kind == Kind::Tunnel));
        for k in 0..30_000 {
            if k > 7600 && dug(&g) {
                break;
            }
            g.step();
        }
        let (mut tunnels, mut over) = (0, 0);
        for (k, p) in g.net.pieces.iter().enumerate() {
            let inside: Vec<_> = p
                .spans
                .iter()
                .filter(|s| s.kind == Kind::Tunnel)
                .map(|s| s.start - 1.0..=s.start + g.world.structures.span_len(s) + 1.0)
                .collect();
            let ends: Vec<f32> = p
                .spans
                .iter()
                .filter(|s| s.kind != Kind::Tunnel)
                .flat_map(|s| [s.start, s.start + g.world.structures.span_len(s)])
                .collect();
            tunnels += inside.len();
            over += usize::from(p.overlap && !inside.is_empty());
            for i in 0..=(p.curve.length / 20.0) as usize {
                let s = i as f32 * 20.0;
                let q = p.curve.point(s / p.curve.length);
                let ground = g.world.height_at([q[0], q[1]]);
                let bank = g.world.base_at([q[0], q[1]]).1 || ends.iter().any(|e| (e - s).abs() < 34.0);
                assert!(
                    ground < q[2] + 30.0 || bank || inside.iter().any(|r| r.contains(&s)),
                    "piece {k} at {s}: ground {ground}, rails {}",
                    q[2]
                );
            }
        }
        eprintln!("{} pieces, {tunnels} tunnels, {over} pieces over a crossing with one", g.net.pieces.len());
        assert!(tunnels > 0);
    }

    use super::*;

    /// With the trunk gone the two branches are two open ends, and track laid on from the one
    /// left goes away from it.
    #[test]
    fn branches_without_a_trunk_are_open_ends() {
        let mut net = Network::default();
        let n: Vec<NodeId> = [([0.0; 3], 0.0), ([500.0, 0.0, 0.0], 0.0), ([1000.0, 0.0, 0.0], 0.0), ([1000.0, 300.0, 0.0], 0.0)]
            .into_iter()
            .map(|(p, h)| net.add_node(p, h))
            .collect();
        for (a, b) in [(0, 1), (1, 2), (1, 3)] {
            let c = Curve::new(net.nodes[n[a]].pos, 0.0, net.nodes[n[b]].pos, 0.0).unwrap();
            net.add_piece(n[a], n[b], c);
        }
        net.remove_piece(0);
        assert_eq!(net.open_ends(0).len(), 4);
        for p in 0..2 {
            let at = net.pieces[p].a;
            assert_eq!(net.nodes[at].pieces, [p]);
            assert!(turn(net.start_heading(at, [2000.0, 0.0]).unwrap(), PI) < 0.01);
        }
    }

    /// Points and prices of a cut piece as a saved game of the original has them.
    #[test]
    #[ignore = "needs the original game"]
    fn a_cut_makes_two_ordinary_curves() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let mut net = Network::default();
        let (a, b) = ([6930.0, -9760.0, 779.029], [4600.295, -10531.735, 768.464]);
        let c = Curve::new(a, PI, b, 3.660741).unwrap();
        let ends = [net.add_node(a, 0.0), net.add_node(b, 3.660741)];
        net.add_piece(ends[0], ends[1], c.clone());
        net.pieces[0].value = 74_000;
        let cut = c.arc_at(0.962966);
        net.split(&world, 0, cut, 1850).unwrap();
        assert_eq!([net.pieces[0].value, net.pieces[1].value], [71_259, 2_740]);
        // the first half has its own middle, on the level between its ends
        let half = &net.pieces[0].curve;
        for (k, want) in [5767.720, -9993.752, 773.768].into_iter().enumerate() {
            assert!((half.point(0.5)[k] - want).abs() < 0.05, "{:?}", half.point(0.5));
        }
        assert!(half.derivative(1.0)[2].abs() < 0.01, "level at the cut");
    }

    /// A terminal of a saved game of 1.0, on track that its own signal cut 750 on: it still has its
    /// place on the whole of it, so trains stop short of it. One past the cut joins the rest.
    #[test]
    #[ignore = "needs the original game"]
    fn a_station_keeps_its_share_of_a_cut_piece() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let mut net = Network::default();
        let (a, b) = ([-5841.324, -1109.841, 943.143], [-8423.841, 2052.933, 885.415]);
        let c = Curve::new(a, 2.152522, b, 2.311159).unwrap();
        let ends = [net.add_node(a, 0.0), net.add_node(b, 0.0)];
        net.add_piece(ends[0], ends[1], c.clone());
        for at in [[-5887.429, -1040.571, 943.036], c.point(0.5)] {
            net.stations.push(Station { moved: Some(at), ..Station::new("", 0, Serves::City(0)) });
            net.settle(net.stations.len() - 1);
        }
        assert!((net.stop_on_way(0, 0) - 102.2).abs() < 10.0);
        net.stations[0].stands[0].t = 0.025;
        assert!((net.stop_on_way(0, 0) - 102.2).abs() < 0.1);
        let (cut, off) = closest_arc(&c, [-6290.145, -480.857]);
        assert!(off < 0.5 && (c.t_at(cut) * c.length - 102.2 - 750.0).abs() < 1.0);
        net.split(&world, 0, cut, 1900).unwrap();
        let [first, second] = &net.stations[..] else { panic!() };
        assert_eq!((first.piece, first.stands[0].piece, first.stands[0].t), (0, 0, 0.025));
        assert!((net.stop_on_way(0, 0) - 19.3).abs() < 0.1);
        assert_eq!((second.piece, second.stands.len(), second.stands[0].piece), (1, 1, 1));
        let (at, to) = (second.stands[0].at, c.point(0.5));
        assert!((at[0] - to[0]).hypot(at[1] - to[1]) < 30.0);
    }

    /// A depot stands over the middle of its 1500 units, its trains stop 3 units past that (in 1.0 at
    /// sample 14 of 0..29, 29 units off).
    #[test]
    fn stations_stop_trains_beside_them() {
        let c = Curve::new([8430.0, -9760.0, 657.0], PI, [6930.0, -9760.0, 779.0], PI).unwrap();
        let (t, d) = nearest_point(&c, [7680.0, -9760.0]);
        assert_eq!(t, 257.0 / 512.0);
        assert!((c.point(t)[0] - 7676.708).abs() < 0.01 && (d - 3.292).abs() < 0.01);
        // at an end, past it, and beside a bend
        assert_eq!([[8430.0, -9760.0], [9000.0, -9000.0], [6930.0, -9760.0]].map(|p| nearest_point(&c, p).0), [0.0, 0.0, 1.0]);
        let c = Curve::new([0.0; 3], 0.0, [2000.0, 2000.0, 0.0], PI / 2.0).unwrap();
        for k in 1..20 {
            let q = c.point(k as f32 * 0.05);
            assert!(nearest_point(&c, [q[0], q[1]]).1 < 10.0, "{k}");
        }
    }

    #[test]
    fn a_plan_is_paid_for_evenly() {
        let c = Curve::new([0.0; 3], 0.0, [1000.0, 0.0, 0.0], 0.0).unwrap();
        let part = Planned { curve: c, spans: Vec::new(), overlap: false, parts: [0; 4], raw: [0; 4] };
        let q = Quote {
            plan: vec![part.clone(), part.clone(), part],
            h0: 0.0,
            track: 104_000,
            earthworks: 5_000,
            bridges: 28_000,
            tunnels: 0,
            total: 137_000,
            through: None,
        };
        assert_eq!(Quote::shares(std::slice::from_ref(&q), false), (45_666, 44_000));
        assert_eq!(Quote::shares(&[q], true), (45_666, 45_666));
    }

    /// Our shaped track keeps its line when it is cut.
    #[test]
    fn a_cut_curve_lies_on_the_whole() {
        let c = Curve::new([0.0, 0.0, 10.0], 0.3, [2500.0, 900.0, 80.0], 2.6).unwrap();
        for t in [0.1, 0.37, 0.8] {
            let (a, b) = c.cut(t);
            assert!((a.length + b.length - c.length).abs() < 0.5);
            for i in 0..=20 {
                let u = i as f32 / 20.0;
                for (half, at) in [(&a, u * t), (&b, t + u * (1.0 - t))] {
                    let (p, q) = (half.point(u), c.point(at));
                    assert!((0..3).all(|k| (p[k] - q[k]).abs() < 0.05), "{t} {u}: {p:?} {q:?}");
                }
            }
        }
    }

    #[test]
    fn straight_track_costs_like_the_game() {
        // A straight piece of length ~310 is quoted 9 000 by the original.
        let c = Curve::new([0.0, 0.0, 0.0], 0.0, [310.0, 0.0, 0.0], 0.0).unwrap();
        assert!((c.length - 310.0).abs() < 0.01);
        let q = smr_sim::quote_plain_track_single(c.length.to_bits(), 1.0f32.to_bits()).unwrap();
        assert_eq!(q.total, 9000);
    }

    #[test]
    fn free_end_turns_past_the_chord() {
        // straight on stays straight; to the side the end turns further than the chord
        assert!(free_end_heading([0.0; 3], 0.0, [1000.0, 0.0, 0.0]).abs() < 1e-5);
        let h = free_end_heading([0.0; 3], 0.0, [1000.0, 1000.0, 0.0]);
        // c = 1414.2 * (0.25 + 0.25/3) * 1.4 = 660
        assert!((h - 1000f32.atan2(340.0)).abs() < 1e-3, "{h}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_wide_turn_is_a_circle_in_pieces() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        // 90 degrees to the end point off a start heading east: half a turn on a circle
        let (start, end) = ([0.0, 0.0, 100.0], [0.0, 3000.0, 100.0]);
        let c = arc(&world, start, 0.0, end).unwrap();
        assert_eq!(c.len(), 3);
        assert!(c[0].heading(0.0).abs() < 1e-3);
        assert!((c[2].heading(1.0).abs() - PI).abs() < 1e-3);
        for w in c.windows(2) {
            assert!(turn(w[0].heading(1.0), w[1].heading(0.0)) < 1e-3);
        }
        let length: f32 = c.iter().map(|c| c.length).sum();
        assert!((length - PI * 1500.0).abs() < 40.0, "{length}");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn ends_catch_within_75() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let mut net = Network::default();
        let (a, b) = (net.add_node([0.0; 3], PI), net.add_node([1020.0, 0.0, 0.0], 0.0));
        net.add_piece(a, b, Curve::new([0.0; 3], 0.0, [1020.0, 0.0, 0.0], 0.0).unwrap());
        assert!(matches!(net.snap(&world, [1090.0, 0.0, 0.0], 0, None), Some(Target::Node(n)) if n == b));
        assert!(net.snap(&world, [1100.0, 0.0, 0.0], 0, None).is_none());
        // on the way the height does not matter, at an end it does
        assert!(matches!(net.snap(&world, [510.0, 70.0, 0.0], 0, None), Some(Target::Piece(0, s)) if (s - 510.0).abs() < 26.0));
        assert!(matches!(net.snap(&world, [510.0, 70.0, 50.0], 0, None), Some(Target::Piece(..))));
        assert!(matches!(net.snap(&world, [930.0, 0.0, 80.0], 0, None), Some(Target::Piece(..))));
        assert!(net.snap(&world, [1030.0, 0.0, 80.0], 0, None).is_none());
        assert!(net.snap(&world, [1050.0, 0.0, 0.0], 0, Some(b)).is_none(), "not on its own start");
        // the last joint before the end is at t = 0.833, with our own shaping at 0.907
        let joint = |x: f32| match net.snap(&world, [x, 0.0, 0.0], 0, None) {
            Some(Target::Piece(0, s)) => s,
            _ => panic!("nothing caught"),
        };
        assert!((joint(930.0) - 873.6).abs() < 2.0, "{}", joint(930.0));
        assert!(net.snap(&world, [930.0, 70.0, 0.0], 0, None).is_none());
        set_shaping(true);
        let ours = joint(945.0);
        set_shaping(false);
        assert!((ours - 942.5).abs() < 2.0, "{ours}");
        assert!(net.snap(&world, [500.0, 0.0, 0.0], 1, None).is_none());
    }

    /// An overpass stands over the track it crosses, in the direction of the new one; track is not
    /// crossed within 200 units of where the new one is joined to it, but it is further on.
    #[test]
    #[ignore = "needs the original game"]
    fn overpasses_stand_over_the_track_crossed() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        let mut net = Network::default();
        let (a, b) = (net.add_node([0.0, 0.0, 900.0], PI), net.add_node([2000.0, 0.0, 900.0], 0.0));
        net.add_piece(a, b, Curve::new([0.0, 0.0, 900.0], 0.0, [2000.0, 0.0, 900.0], 0.0).unwrap());
        let over = |x: f32, z: f32| Curve::new([x, -500.0, z], PI / 2.0, [x, 500.0, z], PI / 2.0).unwrap();
        let x = net.crossings(&world, &over(710.0, 1100.0), &[]);
        assert_eq!(x.len(), 1);
        assert!((x[0].at[0] - 710.0).abs() < 40.0 && x[0].at[1].abs() < 1.0 && x[0].z == 900.0);
        assert!((x[0].half - 100.0).abs() < 10.0 && turn(x[0].heading, PI / 2.0) < 0.01);
        // it is as long as the angle between both asks for, to a part of a degree
        let (sin, cos) = 0.9_f32.sin_cos();
        let slant = Curve::new([710.0 - 500.0 * cos, -500.0 * sin, 1100.0], 0.9, [710.0 + 500.0 * cos, 500.0 * sin, 1100.0], 0.9).unwrap();
        let long = net.crossings(&world, &slant, &[])[0].half;
        assert!((long - (500.0 * cos + 100.0)).abs() < 0.5, "{long}");
        assert!(net.crossings(&world, &over(710.0, 1200.0), &[]).is_empty(), "300 above");
        assert!(net.crossings(&world, &over(130.0, 900.0), &net.attached(0, 0.0)).is_empty());
        assert_eq!(net.crossings(&world, &over(710.0, 900.0), &net.attached(0, 0.0)).len(), 1);
    }

    /// The steps along a track are counted up, and the last of them decides whether another one is
    /// seen to cross its last stretch.
    #[test]
    #[ignore = "needs the original game"]
    fn the_steps_to_a_crossing_are_counted_up() {
        let world = World::load_us_east(&crate::world::install_dir()).unwrap();
        let crossed = |long: f32| {
            let mut net = Network::default();
            let far = [long, 0.0, 900.0];
            let (a, b) = (net.add_node([0.0, 0.0, 900.0], PI), net.add_node(far, 0.0));
            net.add_piece(a, b, Curve::new([0.0, 0.0, 900.0], 0.0, far, 0.0).unwrap());
            assert_eq!(net.pieces[0].curve.length, long);
            let x = long - 10.0;
            let over = Curve::new([x, -500.0, 900.0], PI / 2.0, [x, 500.0, 900.0], PI / 2.0).unwrap();
            net.crossings(&world, &over, &[]).len()
        };
        assert_eq!([2349.9998, 2350.0, 900.0, 900.01].map(crossed), [1, 1, 0, 1]);
    }

    #[test]
    fn curve_matches_qualified_kernel() {
        let cases = [([100.0, 200.0, 30.0], 0.3, [1500.0, 900.0, 80.0], 1.2), ([-500.0, 40.0, 10.0], 3.0, [-2500.0, -700.0, 0.0], 4.0)];
        for (a, h0, b, h1) in cases {
            let mine = Curve::new(a, h0, b, h1).unwrap();
            let bits = |p: [f32; 3], h: f32| [p[0], p[1], p[2], h, 0.0].map(f32::to_bits);
            let k = smr_sim::construction_curve_single(bits(a, h0), bits(b, h1)).unwrap();
            let kl = f32::from_bits(k.length_bits);
            assert!((mine.length - kl).abs() / kl < 1e-5, "{} vs {kl}", mine.length);
            let end = mine.point(1.0);
            assert!((end[0] - b[0]).abs() < 0.1 && (end[1] - b[1]).abs() < 0.1);
            assert!(turn(mine.heading(0.0), h0) < 1e-3 && turn(mine.heading(1.0), h1) < 1e-3);
        }
    }

    /// Curves and headings are those of the original to the last digit, which decides whether a rival's
    /// platform is 1000 long, and with that what it costs. The numbers are from games played there.
    #[test]
    fn a_curve_is_as_long_as_in_the_original() {
        for (a, h0, b, h1, long) in [
            ([-96.75128, -8462.524, 777.9378], 0.4179057, [1455.5405, -6482.4688, 999.08606], 1.0717309, 2561.9612),
            ([-8151.5493, 5524.391, 896.6854], 4.356575, [-10684.056, 4345.879, 1332.4082], 3.4404242, 2914.6938),
            ([7892.203, 534.29297, 1062.2306], 4.788346, [8935.789, -2567.6394, 768.0], 5.186611, 3290.8428),
        ] {
            let c = Curve::new(a, h0, b, h1).unwrap();
            assert_eq!((c.length, c.heading(0.0), c.heading(1.0)), (long, h0, h1));
        }
        let h = heading_of(5095.926 - 5674.6235, 734.18835 - 1549.7302);
        let c = Curve::new([5674.6235, 1549.7302, 1165.4337], h, [5095.926, 734.18835, 1210.8538], h).unwrap();
        assert_eq!((h, c.length), (4.095258, 999.9998));
        // and the station's building stands square to it
        let mut net = Network::default();
        let ends = (net.add_node(c.point(0.0), wrap(h + PI)), net.add_node(c.point(1.0), h));
        let platform = net.add_piece(ends.0, ends.1, c);
        let turned = net.building_turned(platform, true) as f64;
        assert_eq!((turned.cos() as f32, turned.sin() as f32), (0.81554204, -0.57869786));
    }

    /// New track that comes to the start of other track takes over its very heading, which turned
    /// round twice would often be another one.
    #[test]
    fn track_arrives_with_the_very_heading_of_what_it_joins() {
        let mut others = 0;
        for i in 0..200 {
            let h = i as f32 * 0.0314;
            let (from, to) = ([0.0; 3], [h.cos() * 1000.0, h.sin() * 1000.0, 0.0]);
            let mut net = Network::default();
            let ends = (net.add_node(from, wrap(h + PI)), net.add_node(to, h));
            net.add_piece(ends.0, ends.1, Curve::new(from, h, to, h).unwrap());
            assert_eq!(net.arrival(ends.0, [-to[0], -to[1]]).unwrap(), h);
            others += (wrap(wrap(h + PI) + PI) != h) as usize;
        }
        assert!(others > 20, "{others}");
    }

    #[test]
    fn arc_length_lookup_is_monotonic_and_exact_at_ends() {
        let c = Curve::new([0.0, 0.0, 0.0], 0.0, [1000.0, 1000.0, 0.0], 1.5).unwrap();
        assert_eq!(c.t_at(0.0), 0.0);
        assert!((c.t_at(c.length) - 1.0).abs() < 1e-6);
        let mut last = -1.0;
        for i in 0..=50 {
            let t = c.t_at(c.length * i as f32 / 50.0);
            assert!(t >= last);
            last = t;
        }
    }

    #[test]
    fn y_junction_routes_without_reversing() {
        // A === trunk ===< branch to B (east), branch to C (north-east)
        let mut net = Network::default();
        let node = |net: &mut Network, x: f32, y: f32| net.add_node([x, y, 0.0], 0.0);
        let piece = |net: &mut Network, a: NodeId, b: NodeId, h0: f32, h1: f32| {
            let c = Curve::new(net.nodes[a].pos, h0, net.nodes[b].pos, h1).unwrap();
            net.add_piece(a, b, c)
        };
        let (a0, a1, j) = (node(&mut net, 0.0, 0.0), node(&mut net, 300.0, 0.0), node(&mut net, 1000.0, 0.0));
        let (b0, b1) = (node(&mut net, 1800.0, 0.0), node(&mut net, 2100.0, 0.0));
        let (c0, c1) = (node(&mut net, 1700.0, 600.0), node(&mut net, 1700.0, 900.0));
        let sa = piece(&mut net, a0, a1, 0.0, 0.0);
        piece(&mut net, a1, j, 0.0, 0.0);
        piece(&mut net, j, b0, 0.0, 0.0);
        piece(&mut net, j, c0, 0.0, PI / 2.0);
        let sb = piece(&mut net, b0, b1, 0.0, 0.0);
        let sc = piece(&mut net, c0, c1, PI / 2.0, PI / 2.0);
        for (name, p) in [("A", sa), ("B", sb), ("C", sc)] {
            net.stations.push(Station::new(name, p, Serves::City(0)));
        }
        assert!(net.route(0, 1).is_some() && net.route(0, 2).is_some());
        assert_eq!(net.route(0, 2).unwrap().len(), 4);
        assert!(net.route(1, 2).is_none(), "B to C would reverse at the junction");
        for a in 0..net.stations.len() {
            for b in (0..net.stations.len()).filter(|&b| b != a) {
                assert_eq!(net.reaches(&net.reach(a), b), net.route(a, b).is_some(), "one walk answers like a search, {a} to {b}");
            }
        }
    }

    /// B has two tracks that do not meet: one from A, the other to C.
    #[test]
    fn a_stop_has_to_be_reached_from_the_platform_the_train_comes_to() {
        let mut net = Network::default();
        let mut line = |y: f32, from: usize, n: usize| -> Vec<PieceId> {
            let nodes: Vec<_> = (from..=from + n).map(|i| net.add_node([i as f32 * 400.0, y, 0.0], 0.0)).collect();
            nodes
                .windows(2)
                .map(|w| net.add_piece(w[0], w[1], Curve::new(net.nodes[w[0]].pos, 0.0, net.nodes[w[1]].pos, 0.0).unwrap()))
                .collect()
        };
        let (west, east) = (line(0.0, 0, 3), line(100.0, 2, 3));
        net.stations.push(Station::new("A", west[0], Serves::City(0)));
        net.stations.push(Station { extra: vec![east[0]], ..Station::new("B", west[2], Serves::City(1)) });
        net.stations.push(Station::new("C", east[2], Serves::City(2)));
        let after = |stops: &[usize], s: usize| net.reaches(&net.reach_after(stops), s);
        assert!(net.route(0, 1).is_some() && net.route(1, 2).is_some());
        assert!(after(&[0], 1) && after(&[1], 2) && after(&[2], 1) && after(&[2, 1], 2));
        assert!(!after(&[0, 1], 2) && !after(&[2, 1], 0) && !after(&[], 0));
    }

    #[test]
    fn route_runs_station_to_station() {
        let mut net = Network::default();
        let curve = |a: [f32; 3], b: [f32; 3]| Curve::new(a, 0.0, b, 0.0).unwrap();
        let n: Vec<_> = (0..4).map(|i| net.add_node([i as f32 * 400.0, 0.0, 0.0], 0.0)).collect();
        let s0 = net.add_piece(n[0], n[1], curve(net.nodes[0].pos, net.nodes[1].pos));
        net.stations.push(Station::new("A", s0, Serves::City(0)));
        net.add_piece(n[1], n[2], curve(net.nodes[1].pos, net.nodes[2].pos));
        let s1 = net.add_piece(n[2], n[3], curve(net.nodes[2].pos, net.nodes[3].pos));
        net.stations.push(Station::new("B", s1, Serves::City(1)));
        let r = net.route(0, 1).unwrap();
        assert_eq!(r, vec![(0, true), (1, true), (2, true)]);
        assert_eq!(net.route(1, 0).unwrap(), vec![(2, false), (1, false), (0, false)]);
    }
}

/// How far the rails and their bed (`track.nif`) reach below the curve: their top lies on it.
const RAILS: f32 = 21.1;

/// How far the buffer stops (`TrackStartBlock.nif`, `TrackEndBlock.nif`) reach above it. Track is laid
/// with them, and the original's box of a piece keeps their height once it is joined to other track.
const STOPS: f32 = 89.77;

/// Reach of an annex for new track (30 * 12.5); a depot's grows with it.
pub const ANNEX_REACH: f32 = 375.0;

/// Point of `c` nearest `p` (2D), its parameter and distance, as version 1.1 looks for it
/// (there): where stations, signals and double track
/// go. The half with the nearer end is kept, or the two middle quarters when the middle is nearer than
/// both ends, down to a piece of 10 units; it is one of the ends of that.
pub fn nearest_point(c: &Curve, p: [f32; 2]) -> (f32, f32) {
    let far = |t: f32| {
        let q = c.point(t);
        (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)
    };
    let least = 10.0 / c.length.max(100.0);
    let (mut a, mut b) = (0.0, 1.0);
    let (mut da, mut db, mut dm) = (far(a), far(b), far(0.5));
    while b - a > least {
        let m = (a + b) * 0.5;
        if da <= dm && da <= db {
            (b, db) = (m, dm);
        } else if db <= dm && db <= da {
            (a, da) = (m, dm);
        } else {
            (a, b) = ((a + m) * 0.5, (m + b) * 0.5);
            (da, db) = (far(a), far(b));
            continue;
        }
        dm = far((a + b) * 0.5);
    }
    if da < db { (a, da.sqrt()) } else { (b, db.sqrt()) }
}

/// Arc length of the point of `c` nearest `p` (2D), and its distance.
pub fn closest_arc(c: &Curve, p: [f32; 2]) -> (f32, f32) {
    let n = ((c.length / 16.0) as usize).max(4);
    let d = |s: f32| {
        let q = c.point_at(s);
        ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt()
    };
    let mut best = (0.0, f32::INFINITY);
    for i in 0..=n {
        let s = c.length * i as f32 / n as f32;
        let e = d(s);
        if e < best.1 {
            best = (s, e);
        }
    }
    // refine around the best sample
    let step = c.length / n as f32;
    for step in [step, step / 8.0] {
        let around = best.0;
        for k in -8..=8 {
            let s = (around + step * k as f32 / 8.0).clamp(0.0, c.length);
            let e = d(s);
            if e < best.1 {
                best = (s, e);
            }
        }
    }
    best
}

/// Height of an overpass above the track it crosses, and the most a crossing track may
/// differ in height to count.
pub const OVERPASS_RISE: f32 = 230.0;

/// A crossing found by [`Network::crossings`]: the overpass centre, the crossed track's
/// height, the new track's heading there and the overpass half-length
/// 500·|cos Δheading| + 100.
#[derive(Clone, Copy, Debug)]
pub struct Crossing {
    pub at: [f32; 2],
    pub z: f32,
    pub heading: f32,
    pub half: f32,
    /// The track it crosses is on a bridge there.
    pub bridge: bool,
}

/// 2D intersection of segments ab and cd: (s along ab, u along cd) in [0, 1].
fn seg_cross(a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) -> Option<(f32, f32)> {
    let (rx, ry) = (b[0] - a[0], b[1] - a[1]);
    let (qx, qy) = (d[0] - c[0], d[1] - c[1]);
    let den = rx * qy - ry * qx;
    if den.abs() < 1e-6 {
        return None;
    }
    let (wx, wy) = (c[0] - a[0], c[1] - a[1]);
    let s = (wx * qy - wy * qx) / den;
    let u = (wx * ry - wy * rx) / den;
    ((0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&u)).then_some((s, u))
}
