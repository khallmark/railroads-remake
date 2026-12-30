//! Double track ("DoubleTrack"): the Lay Track tool with an offset. The start is the
//! nearest track within 350 units, offset 97.5 (30 × 3.25) to the cursor's side; the end
//! is the point of the connected base track nearest the cursor, offset the same way. One
//! planned piece per base piece, at the base's height and in its direction, priced like any
//! track. No crossovers: a switch only where track already sits at the offset point.

use crate::game::Game;
use crate::network::{Network, NodeId, PieceId, Quote, Refused, Target, closest_arc, set_shaping, shaping, turn, wrap};
use crate::players::money;
use anyhow::{Context, Result, ensure};
use std::f32::consts::PI;

/// Sideways spacing of the double track (30 × 3.25).
pub const SPACING: f32 = 97.5;
/// Pick radius of the base track.
pub const PICK: f32 = 350.0;
/// Snap radius of the start onto a track end.
pub const SNAP_START: f32 = 60.0;
/// A joint nearer than this to the last one is left out: a piece this short would be pushed out
/// further than it reaches.
const SHORT: f32 = 5.5;

/// Where the double track starts: base piece, arc length, and side (+1 left, −1 right of
/// the piece's a → b direction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub piece: PieceId,
    pub s: f32,
    pub side: f32,
}

/// A joint of the double track: its place and the direction it is passed in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub p: [f32; 3],
    pub h: f32,
}

/// The point `by` to the left of piece `p` at arc length `s` (direction a → b).
fn beside(net: &Network, p: PieceId, s: f32, by: f32) -> Joint {
    let c = &net.pieces[p].curve;
    let t = c.t_at(s.clamp(0.0, c.length));
    let (q, h) = (c.point(t), c.heading(t));
    Joint { p: [q[0] - h.sin() * by, q[1] + h.cos() * by, q[2]], h }
}

/// Place on `c` nearest `p`, arc length and distance: as the original looks for it, and to the unit
/// with our track shaping.
fn place(c: &crate::network::Curve, p: [f32; 2]) -> (f32, f32) {
    if shaping() {
        return closest_arc(c, p);
    }
    let (t, d) = crate::network::nearest_point(c, p);
    (c.arc_at(t), d)
}

/// Nearest track to `p` within `radius` other than `not` (optionally limited to `owner`): piece, arc length and distance.
fn nearest(net: &Network, p: [f32; 2], radius: f32, not: Option<PieceId>, owner: Option<usize>) -> Option<(PieceId, f32, f32)> {
    (0..net.pieces.len())
        .filter(|&k| Some(k) != not && owner.is_none_or(|o| net.pieces[k].owner == o))
        .map(|k| {
            let (s, d) = place(&net.pieces[k].curve, p);
            (k, s, d)
        })
        .filter(|x| x.2 <= radius)
        .min_by(|a, b| a.2.total_cmp(&b.2))
}

/// The open end of piece `p` that arc length `s` lies at.
fn open_end(net: &Network, p: PieceId, s: f32) -> Option<NodeId> {
    let pc = &net.pieces[p];
    let n = if s <= 1.0 {
        pc.a
    } else if s >= pc.curve.length - 1.0 {
        pc.b
    } else {
        return None;
    };
    (net.nodes[n].pieces.len() == 1).then_some(n)
}

/// Going on with a double track from its open end: the track beside it, 97.5 to
/// the right or left, is the base again.
fn going_on(net: &Network, p: PieceId, s: f32, owner: usize) -> Option<Start> {
    let at = net.nodes[open_end(net, p, s)?].pos;
    [-SPACING, SPACING].into_iter().find_map(|by| {
        let q = beside(net, p, s, by).p;
        let (piece, s, _) = nearest(net, [q[0], q[1]], 30.0, Some(p), Some(owner))?;
        open_end(net, piece, s).is_none().then(|| Start { piece, s, side: side_of(net, piece, s, [at[0], at[1]]) })
    })
}

fn side_of(net: &Network, p: PieceId, s: f32, q: [f32; 2]) -> f32 {
    let at = beside(net, p, s, 0.0);
    if at.h.cos() * (q[1] - at.p[1]) - at.h.sin() * (q[0] - at.p[0]) > 0.0 { 1.0 } else { -1.0 }
}

/// The end of a track of `owner` nearest `p`, closer than `radius`.
fn nearest_end(net: &Network, p: [f32; 2], radius: f32, owner: usize) -> Option<(PieceId, f32)> {
    let mut best = (radius * radius, None);
    for (k, piece) in net.pieces.iter().enumerate().filter(|x| x.1.owner == owner) {
        for (n, s) in [(piece.a, 0.0), (piece.b, piece.curve.length)] {
            let q = net.nodes[n].pos;
            let d = (p[1] - q[1]).powi(2) + (p[0] - q[0]).powi(2);
            if d < best.0 {
                best = (d, Some((k, s)));
            }
        }
    }
    best.1
}

/// Pick the base track under `cursor` and the side the cursor is on; none where
/// a track of the same owner already lies on that side. A rival's is not asked about.
pub fn pick(game: &Game, cursor: [f32; 2]) -> Option<Start> {
    let net = &game.net;
    let own = Some(game.actor);
    if let Some((piece, s)) = nearest_end(net, cursor, 30.0, game.actor)
        && let Some(st) = going_on(net, piece, s, game.actor)
    {
        return Some(st);
    }
    let (piece, s, d) = nearest(net, cursor, PICK, None, own)?;
    if d < SNAP_START
        && let Some(st) = going_on(net, piece, s, game.actor)
    {
        return Some(st);
    }
    let side = side_of(net, piece, s, cursor);
    let (base, q) = (beside(net, piece, s, 0.0).p, beside(net, piece, s, side * SPACING).p);
    match nearest(net, [q[0], q[1]], PICK, Some(piece), own) {
        // our own track already occupies that side; its open end continues from it
        Some((other, at, d)) if d < (base[0] - q[0]).hypot(base[1] - q[1]) => going_on(net, other, at, game.actor),
        _ => Some(Start { piece, s, side }),
    }
}

/// The piece after `at` (piece, a → b) on the way; at a fork the branch on side `left`.
fn next(net: &Network, at: (PieceId, bool), left: bool) -> Option<(PieceId, bool)> {
    let exit = if at.1 { net.pieces[at.0].b } else { net.pieces[at.0].a };
    let (o, arrive) = (net.nodes[exit].pos, net.away(at.0, exit));
    let h = wrap(arrive + PI);
    // how far to the left the branch is 150 units on
    let aside = |q: PieceId| {
        let c = &net.pieces[q].curve;
        let s = c.length.min(150.0);
        let p = c.point_at(if net.pieces[q].a == exit { s } else { c.length - s });
        ((p[1] - o[1]) * h.cos() - (p[0] - o[0]) * h.sin()) * if left { 1.0 } else { -1.0 }
    };
    net.nodes[exit]
        .pieces
        .iter()
        .copied()
        .filter(|&q| q != at.0 && turn(net.away(q, exit), arrive) >= PI / 2.0 && net.pieces[q].owner == net.pieces[at.0].owner)
        .max_by(|&a, &b| aside(a).total_cmp(&aside(b)))
        .map(|q| (q, net.pieces[q].a == exit))
}

/// Joints of the double track from `start` to the base point nearest `cursor`: the base is followed both ways, at a fork along the branch on the double
/// track's side.
pub fn points(game: &Game, start: Start, cursor: [f32; 2]) -> Option<Vec<Joint>> {
    let net = &game.net;
    let long = |p: PieceId| net.pieces[p].curve.length;
    let mut found: Option<(f32, f32, f32, Vec<(PieceId, bool)>)> = None;
    for forward in [false, true] {
        let left = (start.side > 0.0) == forward;
        let mut way = vec![(start.piece, forward)];
        let mut best: Option<(f32, f32, usize)> = None;
        while let Some(&(p, _)) = way.last() {
            let (s, d) = place(&net.pieces[p].curve, cursor);
            let ahead = way.len() > 1 || (s != start.s && (s > start.s) == forward);
            if ahead && best.is_none_or(|b| d < b.0) {
                best = Some((d, s, way.len()));
            }
            match next(net, way[way.len() - 1], left) {
                Some(q) if way.iter().all(|w| w.0 != q.0) => way.push(q),
                _ => break,
            }
        }
        let Some((d, end, n)) = best else { continue };
        way.truncate(n);
        // how far that is along the track, the first piece counted as version 1.1 does
        let part = |p: PieceId, s: f32, ahead: bool| if ahead { s } else { long(p) - s };
        let far = match way[..] {
            [(p, _)] => start.s * end / long(p),
            [(first, _), .., (last, ahead)] => {
                part(first, start.s, forward) + way[..n - 1].iter().map(|w| long(w.0)).sum::<f32>() + part(last, end, ahead)
            }
            [] => continue,
        };
        // the nearer end; round a loop both are about as near, and the shorter way wins
        let better = found.as_ref().is_none_or(|f| if (d * d - f.0).abs() < 10000.0 { far < f.1 } else { d * d < f.0 });
        if better {
            found = Some((d * d, far, end, way));
        }
    }
    let (_, _, end, way) = found?;
    // side along the way, and the same seen from each piece's a → b
    let side = if way[0].1 { start.side } else { -start.side };
    let joint = |(p, ahead): (PieceId, bool), s: f32| {
        let j = beside(net, p, s, if ahead { side } else { -side } * SPACING);
        Joint { h: if ahead { j.h } else { wrap(j.h + PI) }, ..j }
    };
    // nothing where a track already lies beside the end
    let (last, ahead) = way[way.len() - 1];
    let half = beside(net, last, end, if ahead { side } else { -side } * SPACING * 0.5).p;
    pick(game, [half[0], half[1]])?;
    let mut out = vec![joint(way[0], start.s)];
    for (i, &(p, ahead)) in way.iter().enumerate() {
        let is_last = i + 1 == way.len();
        let j = joint(
            (p, ahead),
            if is_last {
                end
            } else if ahead {
                net.pieces[p].curve.length
            } else {
                0.0
            },
        );
        let l = out[out.len() - 1].p;
        if (l[0] - j.p[0]).hypot(l[1] - j.p[1]) < SHORT {
            if !is_last || out.len() < 2 {
                continue;
            }
            out.pop();
        }
        out.push(j);
    }
    (out.len() >= 2).then_some(out)
}

/// Run `f` without our own track shaping: the double track keeps the heights and the curve of
/// the track beside it, it does not take the ground's hills.
fn level_with_base<T>(f: impl FnOnce() -> T) -> T {
    let on = shaping();
    set_shaping(false);
    let r = f();
    set_shaping(on);
    r
}

impl Game {
    /// The track of ours that the ends of a double track through `pts` meet.
    fn parallel_ends(&self, pts: &[Joint]) -> [Option<Target>; 2] {
        [pts[0], pts[pts.len() - 1]].map(|j| self.net.snap(&self.world, j.p, self.actor, None))
    }

    /// The pieces of the double track through `pts`. One that cannot be laid takes the rest with
    /// it: the whole of it is shown and priced.
    pub fn parallel_quotes(&self, pts: &[Joint]) -> Result<Vec<Quote>> {
        level_with_base(|| self.plain_parallel_quotes(pts))
    }

    /// The plan keeps the direction of the base track also where it meets track of ours,
    /// which none of its pieces crosses near there.
    fn plain_parallel_quotes(&self, pts: &[Joint]) -> Result<Vec<Quote>> {
        let ends = self.parallel_ends(pts);
        let mut pts = pts.to_vec();
        let last = pts.len() - 1;
        let mut skip = Vec::new();
        for (i, to) in [0, last].into_iter().zip(ends) {
            let Some(to) = to else { continue };
            pts[i].p = self.net.place_of(to);
            skip.extend(self.net.target_attached(to));
        }
        if let [Some(a), Some(b)] = ends {
            ensure!(a != b, "End must differ from the start");
        }
        // one laid over track that ends there would have to turn round (the original does)
        if let Some(Target::Node(n)) = ends[1]
            && let [q] = self.net.nodes[n].pieces[..]
        {
            ensure!(turn(self.net.away(q, n), pts[last].h) <= PI / 2.0, "Turn too sharp");
        }
        let (mut plan, mut price, mut why) = (Vec::new(), Vec::new(), None);
        for w in pts.windows(2) {
            let to = Target::Turned([w[1].p[0], w[1].p[1]], w[1].p[2], w[1].h);
            match self.quote_past(w[0].p, w[0].h, to, &skip) {
                Ok(q) => {
                    plan.extend(q.plan.iter().map(|p| (p.curve.clone(), p.overlap)));
                    price.push(q);
                }
                Err(e) => {
                    let r = e.downcast::<Refused>()?;
                    if why.is_none() || r.why == Refused::BRIDGE {
                        why = Some(r.why);
                    }
                    plan.extend(r.plan);
                    price.extend(r.price);
                }
            }
        }
        match why {
            None => Ok(price),
            Some(why) => Err(Refused { why, plan, price }.into()),
        }
    }

    /// Lay the double track through `pts`: snapped to a track end at the start, to our own
    /// track at the end. Returns the end node.
    pub fn build_parallel(&mut self, pts: &[Joint]) -> Result<NodeId> {
        level_with_base(|| self.lay_parallel(pts))
    }

    fn lay_parallel(&mut self, pts: &[Joint]) -> Result<NodeId> {
        ensure!(pts.len() >= 2, "Drag along the track to lay a double track");
        let quotes = self.parallel_quotes(pts)?;
        let cost: i64 = quotes.iter().map(|q| q.total).sum();
        ensure!(cost <= self.players[self.actor].cash, "Not enough cash ({} needed)", money(cost));
        let share = Quote::shares(&quotes, self.actor != 0);
        let [from, end] = self.parallel_ends(pts);
        let new = self.net.pieces.len();
        let mut node = from.map(|t| self.join(t)).transpose()?;
        let end = match (from, end) {
            (Some(Target::Piece(p, s)), Some(to)) => Some(crate::game::after_cut(to, p, s, new)),
            _ => end,
        };
        let end = end.map(|t| self.join(t)).transpose()?;
        // allowed and priced as a whole, no piece is asked about again
        for (i, w) in pts.windows(2).enumerate() {
            let to = match end {
                Some(n) if i + 2 == pts.len() => Target::Node(n),
                _ => Target::Turned([w[1].p[0], w[1].p[1]], w[1].p[2], w[1].h),
            };
            match self.lay_beside(node.ok_or(w[0]), to, share) {
                Ok(n) => node = Some(n),
                Err(e) => {
                    self.drop_station_signals();
                    return Err(e);
                }
            }
        }
        self.drop_station_signals();
        node.context("no double track")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{World, install_dir};

    /// Tunnels side by side are of the pieces 1.1 has for it, those that were there before too.
    #[test]
    #[ignore = "needs the original game with patch 1.1"]
    fn tunnels_side_by_side() {
        let mut g = Game::new(World::load_us_east(&install_dir()).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo_tunnel().unwrap();
        let base: Vec<_> = g.net.pieces.iter().map(|p| p.curve.clone()).collect();
        let off =
            |c: &crate::network::Curve, t: f32, by: f32| [c.point(t)[0] - c.heading(t).sin() * by, c.point(t)[1] + c.heading(t).cos() * by];
        let tunnels = |g: &Game, of: std::ops::Range<usize>| {
            let spans = g.net.pieces[of].iter().flat_map(|p| p.spans.iter().filter(|s| s.kind == crate::structures::Kind::Tunnel).cloned());
            spans.collect::<Vec<_>>()
        };
        let plain = tunnels(&g, 0..2);
        assert!(plain.len() == 2 && plain.iter().all(|s| s.side == 0));
        for (by, side) in [(150.0, 1), (-150.0, 2)] {
            let first = g.net.pieces.len();
            let start = pick(&g, off(&base[0], 0.05, by)).unwrap();
            let pts = points(&g, start, off(&base[1], 0.95, by)).unwrap();
            let price: i64 = g.parallel_quotes(&pts).unwrap().iter().map(|q| q.tunnels).sum();
            g.build_parallel(&pts).unwrap();
            let new = tunnels(&g, first..g.net.pieces.len());
            assert!(new.len() == 2 && new.iter().all(|s| s.side == side), "{new:?}");
            let old = tunnels(&g, 0..2);
            assert!(old.iter().all(|s| s.side == if side == 1 { 2 } else { 3 }), "{old:?}");
            // more of them, each shorter, at the price of one
            let s = &g.world.structures;
            assert!(new.iter().zip(&plain).all(|(a, b)| a.pieces.len() > b.pieces.len() && a.cost == 3000 * a.pieces.len() as i64));
            assert!(new.iter().zip(&plain).all(|(a, b)| (s.span_len(a) - s.span_len(b)).abs() < 200.0));
            assert_eq!(price, new.iter().map(|s| s.cost).sum::<i64>());
        }
        // a saved game keeps them as they were built, also where the ground would not give them now;
        // only one begun before 2026-12-25 has them found anew
        let path = std::env::temp_dir().join(format!("smr-tunnels-{}.json", std::process::id()));
        g.net.pieces[0].spans[0].cost += 1;
        for apart in [true, false] {
            g.world.layout.apart = apart;
            g.save_game(&path).unwrap();
            let h = Game::load_game(g.world.clone(), &path).unwrap();
            assert_eq!(h.net.pieces[0].spans[0].cost == g.net.pieces[0].spans[0].cost, apart);
        }
        std::fs::remove_file(&path).ok();
        let model = |side: usize| g.world.structures.tunnels[plain[0].ty].list(side)[0].model.to_lowercase();
        assert_eq!(
            [0, 1, 2, 3].map(model),
            ["tunnel_masonry03_01.nif", "tunnel_triple_01_l.nif", "tunnel_triple_01_r.nif", "tunnel_triple_01_c.nif"]
        );
    }

    /// Inside a bend the second track turns too sharply; all of it is shown and priced then, the
    /// straight piece before the bend too.
    #[test]
    #[ignore = "needs the original game"]
    fn a_double_track_that_cannot_be_is_priced_whole() {
        use crate::network::Curve;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.net = Network::default();
        let ([x, y], _) = g.dry_line(3_000.0).unwrap();
        let z = g.world.sample_height([x, y]) + 20.0;
        let ends = [([x, y, z], 0.0), ([x + 1000.0, y, z], 0.0), ([x + 1000.0, y + 480.0, z], PI)];
        let nodes = ends.map(|(p, h)| g.net.add_node(p, h));
        g.net.nodes[nodes[0]].out = PI;
        for i in 0..2 {
            let ((a, ha), (b, hb)) = (ends[i], ends[i + 1]);
            g.net.add_piece(nodes[i], nodes[i + 1], Curve::new(a, ha, b, hb).unwrap());
        }
        for (side, good) in [(-1.0, true), (1.0, false)] {
            let st = pick(&g, [x + 200.0, y + 100.0 * side]).unwrap();
            let pts = points(&g, st, [x + 1000.0, y + 480.0 - 100.0 * side]).unwrap();
            assert_eq!(pts.len(), 3);
            let quotes = g.parallel_quotes(&pts);
            if good {
                assert_eq!(quotes.unwrap().len(), 2);
                continue;
            }
            let e = quotes.unwrap_err();
            assert_eq!((e.to_string().as_str(), g.refused_plan(&e).len()), ("Turn too sharp", 2));
            g.players[0].cash = 0;
            assert_eq!(g.too_dear(&e).unwrap().iter().filter(|q| q.total > 0).count(), 2);
        }
    }

    /// At a fork the branch on the double track's side; heights of the base; no second track on
    /// the same side, but the open end of a double track goes on.
    #[test]
    #[ignore = "needs the original game"]
    fn double_track_follows_the_branch_on_its_side() {
        use crate::network::Curve;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.net = Network::default();
        let net = &mut g.net;
        let lay = |net: &mut Network, a: ([f32; 3], f32), b: ([f32; 3], f32), na: Option<usize>| {
            let na = na.unwrap_or_else(|| net.add_node(a.0, wrap(a.1 + PI)));
            let nb = net.add_node(b.0, b.1);
            (net.add_piece(na, nb, Curve::new(a.0, a.1, b.0, b.1).unwrap()), nb)
        };
        let (_, fork) = lay(net, ([0.0, 0.0, 900.0], 0.0), ([1000.0, 0.0, 950.0], 0.0), None);
        let (l, _) = lay(net, ([1000.0, 0.0, 950.0], 0.0), ([2000.0, 300.0, 1000.0], 0.5), Some(fork));
        let (r, _) = lay(net, ([1000.0, 0.0, 950.0], 0.0), ([2000.0, -300.0, 1000.0], -0.5), Some(fork));
        for (side, branch) in [(1.0, l), (-1.0, r)] {
            let st = pick(&g, [300.0, 150.0 * side]).unwrap();
            assert_eq!(st.side, side);
            let pts = points(&g, st, [1900.0, 400.0 * side]).unwrap();
            assert_eq!(pts.len(), 3, "one piece beside each base piece");
            assert_eq!(pts[1].p, [1000.0, SPACING * side, 950.0]);
            let end = pts[2];
            assert!((closest_arc(&g.net.pieces[branch].curve, [end.p[0], end.p[1]]).1 - SPACING).abs() < 2.0);
            assert!(end.p[2] > 960.0 && end.h.sin() * side > 0.2);
        }
        // a track beside the first piece: nothing more there, but it goes on from its open end
        let (_, open) = lay(&mut g.net, ([0.0, SPACING, 900.0], 0.0), ([600.0, SPACING, 930.0], 0.0), None);
        assert_eq!(pick(&g, [300.0, 40.0]), None);
        assert!(pick(&g, [300.0, -40.0]).is_some());
        let st = pick(&g, [610.0, SPACING + 5.0]).unwrap();
        assert_eq!((st.piece, st.side), (0, 1.0));
        assert!((st.s - 600.0).abs() < 27.0, "by the end of the base, {}", st.s);
        let pts = points(&g, st, [950.0, 150.0]).unwrap();
        assert_eq!(g.parallel_ends(&pts), [Some(Target::Node(open)), None]);
        // back over the track that is there: nothing
        assert!(points(&g, st, [200.0, 150.0]).is_none());
    }

    /// Round a loop both ways reach the place: the shorter one is laid.
    #[test]
    #[ignore = "needs the original game"]
    fn double_track_in_a_loop_takes_the_shorter_way() {
        use crate::network::Curve;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.net = Network::default();
        let net = &mut g.net;
        let corner = |k: usize| {
            let a = k as f32 * PI / 2.0;
            ([1000.0 * a.sin(), -1000.0 * a.cos(), 900.0], wrap(a))
        };
        let nodes: Vec<usize> = (0..4).map(|k| net.add_node(corner(k).0, corner(k).1)).collect();
        for k in 0..4 {
            let ((a, ha), (b, hb)) = (corner(k), corner((k + 1) % 4));
            net.add_piece(nodes[k], nodes[(k + 1) % 4], Curve::new(a, ha, b, hb).unwrap());
        }
        let start = pick(&g, [800.0, -800.0]).unwrap();
        assert_eq!((start.piece, start.side), (0, -1.0));
        for (x, y, way) in [(800.0, 800.0, 1), (-800.0, -800.0, 3)] {
            let pts = points(&g, start, [x, y]).unwrap();
            assert_eq!(pts.len(), 3, "beside this piece and the next");
            let node = g.net.nodes[if way == 1 { nodes[1] } else { nodes[0] }].pos;
            assert!((pts[1].p[0] - node[0]).hypot(pts[1].p[1] - node[1]) < SPACING + 1.0);
        }
    }

    /// With our shaping on, the double track still lies level with the line it runs beside.
    #[test]
    #[ignore = "needs the original game"]
    fn double_track_does_not_take_the_grounds_hills() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 50_000_000;
        crate::network::set_shaping(true);
        g.demo("Wilmington", "Dover").unwrap();
        let base = (0..g.net.pieces.len())
            .filter(|&k| !g.net.is_station_piece(k))
            .max_by(|&a, &b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length))
            .unwrap();
        let c = g.net.pieces[base].curve.clone();
        let (m, h, end) = (c.point(0.1), c.heading(0.1), c.point(0.9));
        let st = [1.0f32, -1.0].into_iter().find_map(|k| pick(&g, [m[0] - h.sin() * 90.0 * k, m[1] + h.cos() * 90.0 * k])).unwrap();
        let pts = points(&g, st, [end[0], end[1]]).unwrap();
        let heights = |q: Vec<Quote>| -> Vec<i32> {
            q.iter().flat_map(|q| &q.plan).flat_map(|p| (0..=20).map(|i| p.curve.point(i as f32 / 20.0)[2] as i32)).collect()
        };
        let with = heights(g.parallel_quotes(&pts).unwrap());
        assert!(crate::network::shaping());
        crate::network::set_shaping(false);
        assert_eq!(with, heights(g.parallel_quotes(&pts).unwrap()));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn double_track_ignores_nodes_left_by_deleted_track() {
        use crate::network::Curve;
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.net = Network::default();
        let (a, b) = (g.net.add_node([0.0, 0.0, 900.0], PI), g.net.add_node([1000.0, 0.0, 900.0], 0.0));
        let p = g.net.add_piece(a, b, Curve::new([0.0, 0.0, 900.0], 0.0, [1000.0, 0.0, 900.0], 0.0).unwrap());
        g.net.remove_piece(p);
        let end = |x: f32| Joint { p: [x, 0.0, 900.0], h: PI };
        assert_eq!(g.parallel_ends(&[end(2000.0), end(1000.0)]), [None, None]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn double_track_runs_alongside_at_the_spacing() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        // the longest base piece: start a quarter along it, drag to three quarters, 300 to the left
        let p = (0..g.net.pieces.len())
            .filter(|&p| !g.net.is_station_piece(p))
            .max_by(|&a, &b| g.net.pieces[a].curve.length.total_cmp(&g.net.pieces[b].curve.length))
            .unwrap();
        let c = g.net.pieces[p].curve.clone();
        let at = |f: f32| {
            let t = c.t_at(c.length * f);
            let (m, h) = (c.point(t), c.heading(t));
            [m[0] - h.sin() * 200.0, m[1] + h.cos() * 200.0]
        };
        let start = pick(&g, at(0.25)).unwrap();
        assert_eq!((start.piece, start.side), (p, 1.0));
        let pts = points(&g, start, at(0.75)).unwrap();
        for q in &pts {
            let d = closest_arc(&c, [q.p[0], q.p[1]]).1;
            assert!((d - SPACING).abs() < 8.0, "{d}");
        }
        // along the whole line, on the other side: across several base pieces
        let ends: Vec<_> = g.net.route(0, 1).unwrap().into_iter().filter(|r| !g.net.is_station_piece(r.0)).collect();
        let far = |(k, fwd): (usize, bool), f: f32| {
            let c = &g.net.pieces[k].curve;
            let t = c.t_at(c.length * if fwd { f } else { 1.0 - f });
            let (m, h) = (c.point(t), c.heading(t) + if fwd { 0.0 } else { PI });
            [m[0] + h.sin() * 200.0, m[1] - h.cos() * 200.0]
        };
        let s2 = pick(&g, far(ends[0], 0.1)).unwrap();
        let long = points(&g, s2, far(*ends.last().unwrap(), 0.9)).unwrap();
        eprintln!("whole line: {} base pieces, {} points", ends.len(), long.len());
        assert!(long.len() > ends.len().min(4));
        for q in &long {
            let d = ends.iter().map(|r| closest_arc(&g.net.pieces[r.0].curve, [q.p[0], q.p[1]]).1).fold(f32::INFINITY, f32::min);
            assert!(d > SPACING - 8.0 && d < SPACING + 8.0, "{d}");
        }
        let (n0, cash) = (g.net.pieces.len(), g.players[0].cash);
        let cost: i64 = g.parallel_quotes(&pts).unwrap().iter().map(|q| q.total).sum();
        g.build_parallel(&pts).unwrap();
        assert!(g.net.pieces.len() > n0);
        let spent = cash - g.players[0].cash;
        eprintln!("double track: {} points, cost {cost}, spent {spent}", pts.len());
        assert!(spent > 0 && (spent - cost).abs() <= cost / 5);
        // the new pieces keep their distance from the base
        for k in n0..g.net.pieces.len() {
            let nc = &g.net.pieces[k].curve;
            let mid = nc.point_at(nc.length * 0.5);
            let d = closest_arc(&c, [mid[0], mid[1]]).1;
            // (or the base cut by a signal of its stations)
            assert!((d - SPACING).abs() < 15.0 || d < 1.0, "piece {k}: {d}");
        }
        // a depot dropped on either of the two tracks takes both when its building stands outside
        let rural: Vec<usize> = (0..g.world.industries.len()).filter(|&i| g.world.industries[i].city.is_none()).collect();
        for &i in &rural {
            (g.world.industries[i].pos, g.world.industries[i].lot) = ([-13_000.0; 2], None);
        }
        for (i, f, by) in [(0, 0.4, 0.0), (1, 0.6, SPACING)] {
            let t = c.t_at(c.length * f);
            let (m, h) = (c.point(t), c.heading(t));
            let at = [m[0] - h.sin() * by, m[1] + h.cos() * by];
            let out = if by == 0.0 { -150.0 } else { 150.0 };
            g.world.industries[rural[i]].pos = [at[0] - h.sin() * out, at[1] + h.cos() * out];
            let spot = g.station_spot(at).unwrap();
            assert_eq!(spot.piece == p, by == 0.0);
            let s = g.build_station_at(&spot).unwrap();
            let tracks = g.net.station_tracks(s);
            assert_eq!((tracks.len(), tracks[0]), (2, spot.piece));
            assert!(tracks.contains(&p) && tracks.iter().any(|&k| k >= n0), "{tracks:?}");
            g.world.industries[rural[i]].pos = [-13_000.0; 2];
        }
    }
}

impl Game {
    /// A second track past the second station of the scripted line (pictures and tests).
    pub fn demo_platform(&mut self) -> Result<()> {
        // from the line next to Dover's station along it and past its far end
        let sp = self.net.stations[1].piece;
        let route = self.net.route(0, 1).context("no line")?;
        let before = route.iter().rev().find(|&&(p, _)| !self.net.is_station_piece(p)).context("no track")?.0;
        let side = |p: PieceId, f: f32, k: f32| {
            let c = &self.net.pieces[p].curve;
            let t = c.t_at(c.length * f);
            let (m, h) = (c.point(t), c.heading(t));
            [m[0] - h.sin() * 150.0 * k, m[1] + h.cos() * 150.0 * k]
        };
        let start = pick(self, side(before, 0.5, 1.0)).context("nothing to follow")?;
        // the cursor beyond the station's far end, same side
        let c = &self.net.pieces[sp].curve;
        let far_end = if self.net.pieces[sp].a == self.net.pieces[before].a || self.net.pieces[sp].a == self.net.pieces[before].b {
            1.0
        } else {
            0.0
        };
        let q = c.point(far_end);
        let k = if far_end == 1.0 { 1.0 } else { -1.0 };
        let mut best = None;
        for sgn in [1.0f32, -1.0] {
            let h = c.heading(far_end);
            let cur = [q[0] - h.sin() * 150.0 * k * sgn, q[1] + h.cos() * 150.0 * k * sgn];
            if let Some(pts) = points(self, start, cur) {
                let (a, b) = (pts[0].p, pts[pts.len() - 1].p);
                let d = (a[0] - b[0]).hypot(a[1] - b[1]);
                if best.as_ref().is_none_or(|(bd, _)| d > *bd) {
                    best = Some((d, pts));
                }
            }
        }
        let pts = best.map(|b| b.1).context("no room")?;
        self.build_parallel(&pts)?;
        Ok(())
    }
}

#[cfg(test)]
mod station_tests {
    use super::*;
    use crate::world::World;

    #[test]
    #[ignore = "needs the original game"]
    fn a_double_track_past_a_station_becomes_its_platform() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let mut g = Game::new(World::load_us_east(&install).unwrap());
        g.players[0].cash = 10_000_000;
        g.demo("Wilmington", "Dover").unwrap();
        g.demo_platform().unwrap();
        eprintln!("Dover extra platforms: {:?}", g.net.stations[1].extra);
        assert!(!g.net.stations[1].extra.is_empty());
    }
}
