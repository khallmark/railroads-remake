//! What must always hold in a game, whatever the player does: checked by the random play
//! test, the headless `smr-check` and the game itself (F11).

use crate::game::Game;
use crate::network::turn;
use std::f32::consts::PI;

/// Where players tell what they found.
pub const ISSUES: &str = "github.com/gluchy1/railroads-remake/issues";

static USER_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Use `dir` for saves, options, reports and caches instead of the player's own folders.
pub fn set_user_dir(dir: std::path::PathBuf) {
    let _ = USER_DIR.set(dir);
}

/// The custom folder set for this run, if any.
pub fn user_dir() -> Option<&'static std::path::Path> {
    USER_DIR.get().map(std::path::PathBuf::as_path)
}

/// Folder of saves and options: Documents/railroads-re-experimental in the user's home (USERPROFILE on
/// Windows, HOME on macOS), or ./saves when there is none.
pub fn documents() -> std::path::PathBuf {
    if let Some(dir) = user_dir() {
        return dir.to_path_buf();
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|h| std::path::PathBuf::from(h).join("Documents").join("railroads-re-experimental"))
        .unwrap_or_else(|| "saves".into())
}

/// Where bug reports and crash notes go (beside the saved games).
pub fn reports_dir() -> std::path::PathBuf {
    documents().join("reports")
}

/// `text` with `~` for the user's home folder. Reports are attached to public issues, and that folder
/// often has the name of the player.
pub fn without_home(text: &str) -> String {
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
    cut(text, &home)
}

fn cut(text: &str, home: &str) -> String {
    let home = home.trim_end_matches(['/', '\\']);
    // not "/" or "C:"
    if home.len() < 4 || !home.is_char_boundary(1) {
        return text.into();
    }
    let slash = |b: &u8| matches!(b, b'/' | b'\\');
    // any slash is as good as another, also a doubled one of a quoted path; so is the letter case
    let found = |at: &[u8]| {
        let mut k = 0;
        for h in home.bytes() {
            if slash(&h) && at.get(k).is_some_and(slash) {
                k += at[k..].iter().take_while(|b| slash(b)).count();
            } else if at.get(k)?.eq_ignore_ascii_case(&h) {
                k += 1;
            } else {
                return None;
            }
        }
        Some(k)
    };
    let (mut out, mut from) = (String::new(), 0);
    for (k, _) in text.char_indices() {
        if k >= from
            && let Some(long) = found(&text.as_bytes()[k..])
        {
            out += &text[std::mem::replace(&mut from, k + long)..k];
            out.push('~');
        }
    }
    out + &text[from..]
}

pub struct Problem {
    pub what: String,
    /// Where on the map, if it has a place.
    pub at: Option<[f32; 2]>,
}

/// One line about a train: where it is on what route.
pub fn describe(g: &Game, t: &crate::train::Train) -> String {
    let long =
        |r: &(usize, bool)| format!("{}{}:{:.0}", r.0, if r.1 { '+' } else { '-' }, g.net.pieces.get(r.0).map_or(-1.0, |p| p.curve.length));
    let platforms: Vec<_> = t.stations.iter().map(|&s| (s, (s < g.net.stations.len()).then(|| g.net.station_tracks(s)))).collect();
    format!(
        "{:?} leg {} {platforms:?} at {:.0} limit {:.0} of {:.0} length {:.0} serving {:?} turned {} [{}]",
        t.state,
        t.leg,
        t.dist,
        t.limit,
        t.total(),
        t.length(),
        t.serving,
        t.turned,
        t.route().iter().map(long).collect::<Vec<_>>().join(" ")
    )
}

/// Every broken invariant of the track, the stations and the trains.
pub fn check(g: &Game) -> Vec<Problem> {
    let net = &g.net;
    let mut out = Vec::new();
    let mut bad = |what: String, at: Option<[f32; 3]>| out.push(Problem { what, at: at.map(|p| [p[0], p[1]]) });
    // indices first: the rest follows them
    for (k, p) in net.pieces.iter().enumerate() {
        if p.a >= net.nodes.len() || p.b >= net.nodes.len() {
            bad(format!("piece {k} has no node"), None);
            return out;
        }
    }
    for (k, p) in net.pieces.iter().enumerate() {
        let finite = p.curve.length.is_finite() && [0.0, 0.5, 1.0].iter().all(|&t| p.curve.point(t).iter().all(|v| v.is_finite()));
        if !finite {
            bad(format!("piece {k} is not a number"), Some(net.nodes[p.a].pos));
            continue;
        }
        for (n, t) in [(p.a, 0.0), (p.b, 1.0)] {
            if !net.nodes[n].pieces.contains(&k) {
                bad(format!("node {n} does not know piece {k}"), Some(net.nodes[n].pos));
            }
            let (q, o) = (p.curve.point(t), net.nodes[n].pos);
            if (q[0] - o[0]).hypot(q[1] - o[1]) > 1.0 || (q[2] - o[2]).abs() > 1.0 {
                bad(format!("piece {k} ends at {q:?}, its node {n} is at {o:?}"), Some(o));
            }
        }
    }
    for (n, node) in net.nodes.iter().enumerate() {
        if node.pieces.iter().any(|&p| net.pieces.get(p).is_none_or(|x| x.a != n && x.b != n)) {
            bad(format!("node {n} holds pieces {:?} that do not touch it", node.pieces), Some(node.pos));
            continue;
        }
        // track goes on without a kink through every joint
        for &p in &node.pieces {
            let on = node.pieces.iter().filter(|&&q| q != p).map(|&q| turn(net.away(p, n), net.away(q, n))).fold(0.0, f32::max);
            if node.pieces.len() > 1 && on < PI - 0.09 {
                bad(format!("a kink of {:.0} degrees at node {n}, piece {p} of {:?}", (PI - on).to_degrees(), node.pieces), Some(node.pos));
            }
        }
        if node.pieces.len() > 4 {
            bad(format!("{} pieces at node {n}", node.pieces.len()), Some(node.pos));
        }
    }
    for (s, st) in net.stations.iter().enumerate() {
        let Some(piece) = net.pieces.get(st.piece) else {
            bad(format!("station {s} on a missing piece {}", st.piece), None);
            continue;
        };
        let at = Some(net.nodes[piece.a].pos);
        let tracks = net.station_tracks(s);
        let twice = (1..tracks.len()).any(|k| tracks[..k].contains(&tracks[k]));
        if tracks.len() > st.def.tracks() || twice || tracks.iter().any(|&e| net.pieces.get(e).is_none_or(|p| p.owner != st.owner)) {
            bad(format!("station {s} of {} has tracks {tracks:?}", st.owner), at);
        }
    }
    for (i, t) in g.trains.iter().enumerate() {
        if t.stops.iter().chain(&t.stations).chain(t.ordered().0).any(|&s| s >= net.stations.len()) {
            bad(format!("train {i} stops at {:?}", t.stops), None);
            continue;
        }
        if t.route().iter().any(|r| r.0 >= net.pieces.len()) {
            bad(format!("train {i} runs on missing track {:?}", t.route()), None);
            continue;
        }
        let at = (t.total() > 0.0 && t.dist.is_finite()).then(|| t.pose(net, t.dist).0);
        for w in t.route().windows(2) {
            let (a, b) = (&net.pieces[w[0].0], &net.pieces[w[1].0]);
            let (out_node, into) = (if w[0].1 { a.b } else { a.a }, if w[1].1 { b.a } else { b.b });
            if out_node != into || turn(net.away(w[0].0, out_node), net.away(w[1].0, into)) < PI / 2.0 {
                bad(format!("train {i} has a broken route {:?}", t.route()), at);
                break;
            }
        }
        // (while its way is taken a train may go round a ring of track once more, counted from its front)
        let ahead = t.route().get(t.route_index(t.dist)..=t.way_end(net)).unwrap_or_default();
        if ahead.iter().any(|r| ahead.iter().filter(|q| *q == r).count() > 2) {
            bad(format!("train {i} goes round and round: {}", describe(g, t)), at);
        }
        // (an engine just bought stands with its middle on the stop: a long nose reaches past a short track)
        let nose = if t.arrivals == 0 { t.engine.front.max(0.0) } else { 0.0 };
        if !t.dist.is_finite() || t.dist < -1.0 || t.dist > t.total() + nose + 1.0 {
            bad(format!("train {i} is off its route: {}", describe(g, t)), at);
        }
    }
    if g.players.iter().any(|p| p.cash <= -1_000_000_000) {
        bad("a railroad's cash ran away below -1e9".into(), None);
    }
    out
}

/// Trains that have stood behind a block for two game minutes or more: not broken, but worth
/// a look (a deadlock shows up here).
pub fn stuck(g: &Game) -> Vec<Problem> {
    g.trains
        .iter()
        .enumerate()
        .filter(|(_, t)| t.stuck >= 480 && t.total() > 0.0)
        .map(|(i, t)| {
            let p = t.pose(&g.net, t.dist).0;
            Problem { what: format!("train {i} (railroad {}) waits {} s", t.owner, t.stuck / 4), at: Some([p[0], p[1]]) }
        })
        .collect()
}

#[cfg(test)]
mod report_tests {
    use super::cut;

    #[test]
    fn the_home_folder_stays_out_of_reports() {
        let home = "D:\\Homes\\Jan \u{141}\u{f3}j";
        assert_eq!(cut(&format!("no file {home}\\a.json, {home}"), home), "no file ~\\a.json, ~");
        assert_eq!(cut("in d:/homes/jan \u{141}\u{f3}j/Games", home), "in ~/Games");
        // a quoted path has its slashes doubled
        assert_eq!(cut(&format!("in {home}\\Games").replace('\\', "\\\\"), home), "in ~\\\\Games");
        assert_eq!(cut("D:\\Games \u{141}", home), "D:\\Games \u{141}");
        assert_eq!(cut("/Homes/ann/x and /homes/ann", "/homes/ann/"), "~/x and ~");
        assert_eq!(cut("/a/b", "/"), "/a/b");
    }
}
