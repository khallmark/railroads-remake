//! Letters as the original draws them. The text of its interface goes through FreeType 2.1, whose
//! "autohinter" moves the outline of every letter so that its stems stand
//! on whole pixels. A letter's width follows from that, so no scaling gives it. `fitted` does the
//! same to a whole font file for one size.
//!
//! A port of that autohinter, with changes. Copyright 2000-2004 Catharon Productions Inc., author David Turner;
//! from The FreeType Project (www.freetype.org). Its licence is in THIRD-PARTY-NOTICES.txt.

/// Sides of a stem run along an axis one way or the other: 1 right, 2 up, minus back.
const NO_WAY: i32 = 4;

/// a * b in 16.16, rounded.
fn mul(a: i32, b: i32) -> i32 {
    let v = ((a as i64 * b as i64).abs() + 0x8000) >> 16;
    if (a < 0) != (b < 0) { -v as i32 } else { v as i32 }
}

/// a * b / c, rounded.
fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 {
        return if (a < 0) != (b < 0) { -i32::MAX } else { i32::MAX };
    }
    let v = ((a as i64 * b as i64).abs() + (c as i64).abs() / 2) / (c as i64).abs();
    if (a < 0) ^ (b < 0) ^ (c < 0) { -v as i32 } else { v as i32 }
}

/// To whole pixels, from 1/64.
fn round(v: i32) -> i32 {
    (v + 32) & !63
}

fn word(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]) as usize)
}

fn short(d: &[u8], at: usize) -> Option<i32> {
    Some(word(d, at)? as i16 as i32)
}

fn long(d: &[u8], at: usize) -> Option<usize> {
    Some(word(d, at)? << 16 | word(d, at + 2)?)
}

fn table<'a>(font: &'a [u8], tag: &[u8]) -> Option<&'a [u8]> {
    let row = (0..word(font, 4)?).map(|i| 12 + 16 * i).find(|&r| font.get(r..r + 4) == Some(tag))?;
    font.get(long(font, row + 8)?..)?.get(..long(font, row + 12)?)
}

/// A letter's points in font units, on the curve or off it, and the last point of each contour.
#[derive(Default)]
struct Shape {
    points: Vec<([i32; 2], bool)>,
    ends: Vec<usize>,
}

struct File<'a> {
    glyf: &'a [u8],
    loca: &'a [u8],
    long: bool,
    cmap: &'a [u8],
}

impl File<'_> {
    fn shape(&self, id: usize, depth: usize) -> Option<Shape> {
        let at = |g: usize| if self.long { long(self.loca, 4 * g) } else { Some(2 * word(self.loca, 2 * g)?) };
        let mut s = Shape::default();
        if at(id)? == at(id + 1)? {
            return Some(s);
        }
        let d = self.glyf.get(at(id)?..)?;
        let contours = short(d, 0)?;
        let mut p = 10;
        if contours >= 0 {
            s.ends = (0..contours as usize).map(|i| word(d, p + 2 * i)).collect::<Option<_>>()?;
            let count = s.ends.last().map_or(0, |e| e + 1);
            p += 2 * contours as usize;
            p += 2 + word(d, p)?;
            let mut flags = vec![];
            while flags.len() < count {
                let f = *d.get(p)?;
                p += 1;
                flags.push(f);
                if f & 8 != 0 {
                    flags.resize(flags.len() + *d.get(p)? as usize, f);
                    p += 1;
                }
            }
            s.points = flags[..count].iter().map(|f| ([0; 2], f & 1 != 0)).collect();
            for axis in 0..2 {
                let mut v = 0;
                for (point, f) in s.points.iter_mut().zip(&flags) {
                    let (byte, same) = (f & 2 << axis != 0, f & 16 << axis != 0);
                    if byte {
                        let step = *d.get(p)? as i32;
                        v += if same { step } else { -step };
                        p += 1;
                    } else if !same {
                        v += short(d, p)?;
                        p += 2;
                    }
                    point.0[axis] = v;
                }
            }
            return Some(s);
        }
        // Made of other letters.
        loop {
            let (flags, part) = (word(d, p)?, word(d, p + 2)?);
            let part = if depth < 5 { self.shape(part, depth + 1)? } else { return None };
            let shift = if flags & 1 != 0 {
                p += 8;
                [short(d, p - 4)?, short(d, p - 2)?]
            } else {
                p += 6;
                [*d.get(p - 2)? as i8 as i32, *d.get(p - 1)? as i8 as i32]
            };
            let m = |i: usize| Some(4 * short(d, p + 2 * i)?);
            let scale = match flags & 0xC8 {
                8 => [m(0)?, 0, 0, m(0)?],
                0x40 => [m(0)?, 0, 0, m(1)?],
                0x80 => [m(0)?, m(1)?, m(2)?, m(3)?],
                _ => [0x10000, 0, 0, 0x10000],
            };
            p += match flags & 0xC8 {
                8 => 2,
                0x40 => 4,
                0x80 => 8,
                _ => 0,
            };
            let from = s.points.len();
            s.ends.extend(part.ends.iter().map(|e| from + e));
            s.points.extend(part.points.iter().map(|&([x, y], on)| {
                let x1 = mul(x, scale[0]) + mul(y, scale[2]) + shift[0];
                let y1 = mul(x, scale[1]) + mul(y, scale[3]) + shift[1];
                ([x1, y1], on)
            }));
            if flags & 0x20 == 0 {
                return Some(s);
            }
        }
    }

    /// The outline of a character, by the font's Unicode map.
    fn letter(&self, c: char) -> Option<Shape> {
        let rows = (0..word(self.cmap, 2)?).map(|i| 4 + 8 * i);
        let row = rows.into_iter().find(|&r| self.cmap.get(r..r + 4) == Some(&[0, 3, 0, 1]))?;
        let d = self.cmap.get(long(self.cmap, row + 4)?..)?;
        let (c, n) = (c as usize, word(d, 6)?);
        for i in (0..n).step_by(2) {
            if c > word(d, 14 + i)? {
                continue;
            }
            let (from, add, at) = (word(d, 16 + n + i)?, word(d, 16 + 2 * n + i)?, 16 + 3 * n + i);
            if c < from {
                return None;
            }
            let id = match word(d, at)? {
                0 => c,
                far => word(d, at + far + 2 * (c - from))?,
            };
            return if id == 0 { None } else { self.shape((id + add) & 0xFFFF, 0) };
        }
        None
    }
}

struct Point {
    /// Font units, scaled, fitted: x and y in 1/64 of a pixel.
    font: [i32; 2],
    old: [i32; 2],
    new: [i32; 2],
    off: bool,
    /// Placed last, between its neighbours.
    weak: bool,
    /// On a stretch where the curve starts to turn the other way.
    bend: bool,
    done: [bool; 2],
    out: i32,
    next: usize,
    prev: usize,
}

struct Outline {
    points: Vec<Point>,
    starts: Vec<usize>,
    /// Which way the near sides of stems run, across x and across y.
    main: [i32; 2],
}

/// Full turn = 512.
fn angle([x, y]: [i32; 2]) -> i32 {
    let arc = |a: i32, b: i32| {
        let r = (mul_div(a, 0x10000, b) >> 8) as f64 / 256.0;
        (r.atan() * 256.0 / std::f64::consts::PI).round() as i32
    };
    if y == 0 {
        return if x >= 0 { 0 } else { 256 };
    }
    if x == 0 {
        return if y >= 0 { 128 } else { -128 };
    }
    let (mut x, mut y, mut a) = (x, y, 0);
    if x < 0 {
        (x, y, a) = (-x, -y, 256);
    }
    if y < 0 {
        (x, y, a) = (-y, x, a - 128);
    }
    a += match x.cmp(&y) {
        std::cmp::Ordering::Equal => 64,
        std::cmp::Ordering::Greater => arc(y, x),
        std::cmp::Ordering::Less => 128 - arc(x, y),
    };
    if a > 256 { a - 512 } else { a }
}

/// The way of a line that runs almost along an axis.
fn way([x, y]: [i32; 2]) -> i32 {
    if x.abs() * 12 < y.abs() {
        if y > 0 { 2 } else { -2 }
    } else if y.abs() * 12 < x.abs() {
        if x > 0 { 1 } else { -1 }
    } else {
        NO_WAY
    }
}

fn outline(shape: &Shape, scale: [i32; 2]) -> Outline {
    let mut points: Vec<Point> = shape
        .points
        .iter()
        .map(|&(font, on)| {
            let old = [mul(font[0], scale[0]), mul(font[1], scale[1])];
            Point { font, old, new: old, off: !on, weak: false, bend: false, done: [false; 2], out: NO_WAY, next: 0, prev: 0 }
        })
        .collect();
    let mut starts = vec![];
    let mut first = 0;
    for &end in &shape.ends {
        for i in first..=end {
            points[i].prev = if i == first { end } else { i - 1 };
            points[i].next = if i == end { first } else { i + 1 };
        }
        starts.push(first);
        first = end + 1;
    }
    // Fonts wind their contours either way: a turn at an outermost point tells.
    let best = |axis: usize, sign: i32| {
        (0..points.len()).min_by_key(|&i| sign * points[i].font[axis]).map_or(0, |i| {
            let (a, b, c) = (points[points[i].prev].font, points[i].font, points[points[i].next].font);
            mul_div(b[0] - a[0], c[1] - b[1], 64) - mul_div(b[1] - a[1], c[0] - b[0], 64)
        })
    };
    let turn = [best(0, 1), best(1, 1), best(0, -1), best(1, -1)].into_iter().find(|&t| t != 0);
    let main = if turn > Some(0) { [-2, 1] } else { [2, -1] };
    for i in 0..points.len() {
        let [a, b, c] = [points[i].prev, i, points[i].next].map(|i| points[i].font);
        let (into, out) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let (from, to) = (way(into), way(out));
        let straight = || {
            let turn = angle(into) - angle(out);
            (if turn > 256 { 512 - turn } else { turn }).abs() < 2
        };
        points[i].out = to;
        points[i].weak = points[i].off || if from == to { from != NO_WAY || straight() } else { from == -to };
    }
    Outline { points, starts, main }
}

/// Marks the stretches where the curve starts to turn the other way.
fn bends(points: &mut [Point], starts: &[usize]) {
    let turn = |a: i32, b: i32| {
        let t = if b < a { b - a + 512 } else { b - a };
        if t > 256 { t - 512 } else { t }
    };
    'contours: for &start in starts {
        let along = |points: &[Point], a: usize, b: usize| {
            let (a, b) = (points[a].font, points[b].font);
            (a != b).then(|| angle([b[0] - a[0], b[1] - a[1]]))
        };
        let mut end = points[start].next;
        let mut now = loop {
            if end == start {
                continue 'contours;
            }
            match along(points, start, end) {
                Some(a) => break a,
                None => end = points[end].next,
            }
        };
        let mut before = start;
        let (first, mut last_turn) = loop {
            let at = before;
            before = points[before].prev;
            if before == start {
                continue 'contours;
            }
            match along(points, before, at) {
                Some(a) if a != now => break (at, turn(a, now)),
                _ => {}
            }
        };
        let (mut from, mut over) = (first, false);
        while !over {
            let (to, out) = loop {
                let to = end;
                end = points[end].next;
                over |= end == first;
                match along(points, to, end) {
                    Some(a) if a != now => break (to, a),
                    _ => {}
                }
            };
            let this_turn = turn(now, out);
            if (last_turn ^ this_turn) < 0 {
                while from != to {
                    points[from].bend = true;
                    from = points[from].next;
                }
                points[to].bend = true;
            }
            (from, now, last_turn) = (to, out, this_turn);
        }
    }
}

/// A run of points along an axis: one side of a stem or a serif.
struct Segment {
    way: i32,
    pos: i32,
    min: i32,
    max: i32,
    round: bool,
    edge: usize,
    /// The other side of the stem, or of the stem that this serif belongs to.
    link: Option<usize>,
    serif: Option<usize>,
    score: i32,
    first: usize,
    last: usize,
}

/// the original. `d` is the axis that the segments' places are on.
fn segments(o: &Outline, d: usize) -> Vec<Segment> {
    let points = &o.points;
    let major = 2 - d as i32;
    let mut segs: Vec<Segment> = vec![];
    for &start in &o.starts {
        let mut i = start;
        if points[i].prev == i {
            continue;
        }
        if points[points[i].prev].out.abs() == major && points[i].out.abs() == major {
            loop {
                i = points[i].prev;
                if points[i].out.abs() != major {
                    i = points[i].next;
                    break;
                }
                if i == start {
                    break;
                }
            }
        }
        let last = i;
        let mut passed = false;
        let mut open: Option<(i32, usize, i32, i32)> = None;
        loop {
            let (p, u) = (&points[i], points[i].font[d]);
            if let Some((way, first, min, max)) = open {
                let (min, max) = (min.min(u), max.max(u));
                open = Some((way, first, min, max));
                if p.out != way || i == last {
                    let (a, b) = (points[first].font[1 - d], p.font[1 - d]);
                    segs.push(Segment {
                        way,
                        pos: (min + max) >> 1,
                        min: a.min(b),
                        max: a.max(b),
                        round: points[first].off || p.off,
                        edge: 0,
                        link: None,
                        serif: None,
                        score: 32000,
                        first,
                        last: i,
                    });
                    open = None;
                }
            }
            if i == last {
                if passed {
                    break;
                }
                passed = true;
            }
            if open.is_none() && p.out.abs() == major {
                open = Some((p.out, i, u, u));
            }
            i = p.next;
        }
    }
    for a in 0..segs.len() {
        if segs[a].first == segs[a].last || segs[a].way != o.main[d] {
            continue;
        }
        for b in 0..segs.len() {
            let gap = segs[b].pos - segs[a].pos;
            let len = segs[a].max.min(segs[b].max) - segs[a].min.max(segs[b].min);
            if segs[a].way + segs[b].way != 0 || gap < 0 || len < 8 {
                continue;
            }
            let score = gap + 3000 / len;
            for (one, other) in [(a, b), (b, a)] {
                if score < segs[one].score {
                    (segs[one].score, segs[one].link) = (score, Some(other));
                }
            }
        }
    }
    for a in 0..segs.len() {
        if let Some(b) = segs[a].link.filter(|&b| segs[b].link != Some(a)) {
            (segs[a].link, segs[a].serif) = (None, segs[b].link);
        }
    }
    segs
}

/// Segments at one place.
struct Edge {
    font: i32,
    old: i32,
    new: i32,
    way: i32,
    round: bool,
    serifed: bool,
    done: bool,
    blue: Option<i32>,
    link: Option<usize>,
    serif: Option<usize>,
    segs: Vec<usize>,
}

fn edges(segs: &mut [Segment], d: usize, scale: i32, near: i32) -> Vec<Edge> {
    let near = mul_div(mul(near, scale).min(16), 0x10000, scale);
    let mut edges: Vec<Edge> = vec![];
    for (s, seg) in segs.iter().enumerate() {
        if let Some(e) = edges.iter_mut().find(|e| (seg.pos - e.font).abs() < near) {
            e.segs.push(s);
            continue;
        }
        let at = edges.iter().rposition(|e| e.font <= seg.pos).map_or(0, |i| i + 1);
        let old = mul(seg.pos, scale);
        edges.insert(
            at,
            Edge {
                font: seg.pos,
                old,
                new: old,
                way: NO_WAY,
                round: false,
                serifed: false,
                done: false,
                blue: None,
                link: None,
                serif: None,
                segs: vec![s],
            },
        );
    }
    for (i, e) in edges.iter().enumerate() {
        for &s in &e.segs {
            segs[s].edge = i;
        }
    }
    let ahead = 2 - d as i32;
    for i in 0..edges.len() {
        let (mut rounds, mut straights, mut ups, mut downs) = (0, 0, 0, 0);
        for s in edges[i].segs.clone() {
            let seg = &segs[s];
            *(if seg.round { &mut rounds } else { &mut straights }) += 1;
            *(if seg.way == ahead { &mut ups } else { &mut downs }) += seg.max - seg.min;
            let serif = seg.serif.filter(|&s| segs[s].edge != i);
            let Some(other) = serif.or(seg.link) else { continue };
            let known = if serif.is_some() { edges[i].serif } else { edges[i].link };
            // The nearer of two wins.
            let far = |k: usize| (edges[i].font - edges[k].font).abs();
            let to = match known {
                Some(k) if (seg.pos - segs[other].pos).abs() >= far(k) => k,
                _ => segs[other].edge,
            };
            if serif.is_some() {
                edges[i].serif = Some(to);
                edges[to].serifed = true;
            } else {
                edges[i].link = Some(to);
            }
        }
        let e = &mut edges[i];
        e.serifed = false;
        e.round = rounds > 0 && rounds >= straights;
        e.way = ahead * (ups - downs).signum();
        if e.link.is_some() {
            e.serif = None;
        }
    }
    edges
}

/// How the letters of a font sit, in font units and then in pixels at one size.
struct Face {
    scale: [i32; 2],
    /// The heights where letters end, flat and round: capitals, the tall and the small ones.
    zones: [[i32; 2]; 6],
    fitted: [[i32; 2]; 6],
    /// The usual stem, across x and across y.
    stem: [i32; 2],
    near: i32,
    /// How far from a zone an edge still belongs to it.
    reach: i32,
}

const ZONES: [&[u8]; 6] = [b"THEZOCQS", b"HEZLOCUS", b"fijkdbh", b"xzroesc", b"xzroesc", b"pqgjy"];

fn is_top(zone: usize) -> bool {
    matches!(zone, 0 | 2 | 3)
}

impl Face {
    fn new(file: &File, em: i32, size: i32) -> Face {
        // Stems are measured on the "o".
        let mut stem = [None; 2];
        if let Some(o) = file.letter('o') {
            let o = outline(&o, [0x10000; 2]);
            stem = [0, 1].map(|d| {
                let segs = segments(&o, d);
                let pair = |a: usize| segs[a].link.filter(|&b| b > a && segs[b].link == Some(a));
                let widths = (0..segs.len()).filter_map(|a| Some((segs[a].pos - segs[pair(a)?].pos).abs()));
                widths.take(12).min()
            });
        }
        let near = stem.into_iter().flatten().min().unwrap_or(50) / 5;
        let mut zones = [[-10000; 2]; 6];
        for (zone, letters) in ZONES.iter().enumerate() {
            let (mut flats, mut rounds) = (vec![], vec![]);
            for shape in letters.iter().filter_map(|&c| file.letter(c as char)) {
                let y = |i: usize| shape.points[i].0[1];
                let sign = if is_top(zone) { -1 } else { 1 };
                let Some(at) = (0..shape.points.len()).min_by_key(|&i| sign * y(i)) else { continue };
                let k = shape.ends.iter().position(|&e| e >= at).unwrap_or(0);
                let (first, end) = (if k == 0 { 0 } else { shape.ends[k - 1] + 1 }, shape.ends[k]);
                let far = |back: bool| {
                    let mut i = at;
                    loop {
                        i = match back {
                            true if i > first => i - 1,
                            true => end,
                            false if i < end => i + 1,
                            false => first,
                        };
                        if (y(i) - y(at)).abs() > 5 || i == at {
                            return i;
                        }
                    }
                };
                let flat = shape.points[far(true)].1 && shape.points[far(false)].1;
                (if flat { &mut flats } else { &mut rounds }).push(y(at));
            }
            let middle = |v: &mut Vec<i32>| {
                v.sort();
                v.get(v.len() / 2).copied()
            };
            let (flat, round) = (middle(&mut flats), middle(&mut rounds));
            if let (Some(a), Some(b)) = (flat.or(round), round.or(flat)) {
                let wrong = a != b && is_top(zone) != (b > a);
                zones[zone] = if wrong { [(a + b) / 2; 2] } else { [a, b] };
            }
        }
        // Small letters are made whole pixels tall.
        let mut scale = [mul_div(size * 64, 0x10000, em); 2];
        let tall = mul(zones[3][1], scale[1]);
        if zones[3][1] > 0 && tall != round(tall) {
            scale[1] = mul_div(scale[1], round(tall), tall);
            if round(tall) < tall {
                scale[0] -= scale[0] / 50;
            }
        }
        let fitted = zones.map(|[flat, over]| {
            let more = match mul((over - flat).abs(), scale[1]) {
                m if m < 32 => 0,
                m if m < 64 => 32 + ((m - 16) & !31),
                m => round(m),
            };
            let flat_at = round(mul(flat, scale[1]));
            [flat_at, flat_at + if over < flat { -more } else { more }]
        });
        let stem = [0, 1].map(|d| stem[d].map_or(32000, |s| mul(s, scale[d])));
        Face { scale, zones, fitted, stem, near, reach: mul(em / 40, scale[1]).min(32) }
    }

    /// The edges that belong to one of the zones.
    fn zones_of(&self, edges: &mut [Edge], main: i32) {
        let far = |a: i32, b: i32| mul((a - b).abs(), self.scale[1]);
        for e in edges {
            let mut best = self.reach;
            for (i, &[flat, over]) in self.zones.iter().enumerate() {
                if far(flat, over) >= 48 || is_top(i) == (e.way == main) {
                    continue;
                }
                let gap = far(e.font, flat);
                if gap < best {
                    (best, e.blue) = (gap, Some(self.fitted[i][0]));
                }
                if e.round && gap != 0 && is_top(i) != (e.font < flat) {
                    let gap = far(e.font, over);
                    if gap < best {
                        (best, e.blue) = (gap, Some(self.fitted[i][1]));
                    }
                }
            }
        }
    }
}

/// How wide the stem between two edges is made.
fn stem(edges: &[Edge], base: usize, other: usize, d: usize, usual: i32) -> i32 {
    let (base, other) = (&edges[base], &edges[other]);
    let was = other.old - base.old;
    let mut w = was.abs();
    if !(other.serifed && d == 1 && w < 192) {
        if base.round {
            if w < 80 {
                w = 64;
            }
        } else {
            w = w.max(56);
        }
        w = match w & 63 {
            _ if (w - usual).abs() < 40 => usual.max(48),
            _ if w >= 192 => round(w),
            10..=31 => (w & !63) + 10,
            32..=53 => (w & !63) + 54,
            _ => w,
        };
    }
    if was < 0 { -w } else { w }
}

/// Moves the edges to their places.
fn place(edges: &mut [Edge], d: usize, usual: i32) {
    let follow = |edges: &mut [Edge], base: usize, other: usize| {
        edges[other].new = edges[base].new + stem(edges, base, other, d, usual);
    };
    let mut anchor = None;
    for i in 0..edges.len() {
        if edges[i].done {
            continue;
        }
        let (at, other) = match edges[i].link {
            _ if edges[i].blue.is_some() => (i, edges[i].link),
            Some(l) if edges[l].blue.is_some() => (l, Some(i)),
            _ => continue,
        };
        edges[at].new = edges[at].blue.unwrap_or_default();
        edges[at].done = true;
        if let Some(o) = other.filter(|&o| edges[o].blue.is_none()) {
            follow(edges, at, o);
            edges[o].done = true;
        }
        anchor = anchor.or(Some(i));
    }
    let mut lone = false;
    for i in 0..edges.len() {
        if edges[i].done {
            continue;
        }
        let Some(l) = edges[i].link else {
            lone = true;
            continue;
        };
        if edges[l].blue.is_some() || l < i {
            follow(edges, l, i);
            edges[i].done = true;
            continue;
        }
        let w = stem(edges, i, l, d, usual);
        let was = edges[l].old - edges[i].old;
        let from = anchor.map_or(edges[i].old, |a: usize| edges[a].new - edges[a].old + edges[i].old);
        let middle = from + (was >> 1);
        if w < 96 {
            let (up, down) = if w <= 64 { (32, 32) } else { (38, 26) };
            let at = round(middle);
            let at = if (middle - (at - up)).abs() < (middle - (at + down)).abs() { at - up } else { at + down };
            (edges[i].new, edges[l].new) = (at - w / 2, at + w / 2);
        } else if anchor.is_none() {
            edges[i].new = round(from);
        } else {
            let (a, b) = (round(from), round(from + was) - w);
            let off = |at: i32| (at + (w >> 1) - middle).abs();
            edges[i].new = if off(a) < off(b) { a } else { b };
            edges[l].new = edges[i].new + w;
        }
        edges[i].done = true;
        if anchor.is_none() {
            anchor = Some(i);
            follow(edges, i, l);
            continue;
        }
        edges[l].done = true;
        if i > 0 {
            edges[i].new = edges[i].new.max(edges[i - 1].new);
        }
    }
    // The three legs of an "m" stay evenly apart.
    let legs = match edges.len() {
        6 if d == 0 => Some([0, 2, 4]),
        12 if d == 0 => Some([1, 5, 9]),
        _ => None,
    };
    if let Some([a, b, c]) = legs {
        if (2 * edges[b].old - edges[c].old - edges[a].old).abs() < 8 {
            let more = edges[c].new - (2 * edges[b].new - edges[a].new);
            let foot = if c == 9 { &[8, 11][..] } else { &[] };
            let link = edges[c].link;
            for &e in [c].iter().chain(&link).chain(foot) {
                edges[e].new -= more;
            }
            for &e in [c].iter().chain(&link) {
                edges[e].done = true;
            }
        }
    }
    if !lone {
        return;
    }
    for i in 0..edges.len() {
        if edges[i].done {
            continue;
        }
        edges[i].new = match (edges[i].serif, anchor) {
            (Some(s), _) => edges[s].new + edges[i].old - edges[s].old,
            (_, Some(a)) => edges[a].new + round(edges[i].old - edges[a].old),
            _ => {
                anchor = Some(i);
                round(edges[i].old)
            }
        };
        edges[i].done = true;
        if i > 0 {
            edges[i].new = edges[i].new.max(edges[i - 1].new);
        }
        if edges.get(i + 1).is_some_and(|e| e.done) {
            edges[i].new = edges[i].new.min(edges[i + 1].new);
        }
    }
}

/// Moves the points after the edges: those on them, then the corners, then the rest.
fn follow(o: &mut Outline, segs: &[Segment], edges: &[Edge], d: usize) {
    for e in edges {
        for &s in &e.segs {
            let mut i = segs[s].first;
            loop {
                o.points[i].new[d] = e.new;
                o.points[i].done[d] = true;
                if i == segs[s].last {
                    break;
                }
                i = o.points[i].next;
            }
        }
    }
    if let (Some(first), Some(last)) = (edges.first(), edges.last()) {
        for p in o.points.iter_mut().filter(|p| !p.done[d] && (!p.weak || p.bend)) {
            let u = p.font[d];
            p.new[d] = if u <= first.font {
                first.new - first.old + p.old[d]
            } else if u >= last.font {
                last.new - last.old + p.old[d]
            } else {
                let after = edges.partition_point(|e| e.font < u);
                let (a, b) = (&edges[after - 1], &edges[after]);
                if b.font == u { b.new } else { a.new + mul(u - a.font, mul_div(b.new - a.new, 0x10000, b.font - a.font)) }
            };
            p.done[d] = true;
        }
    }
    for c in 0..o.starts.len() {
        let end = o.starts.get(c + 1).map_or(o.points.len(), |&s| s);
        let points = &mut o.points[o.starts[c]..end];
        let done: Vec<usize> = (0..points.len()).filter(|&i| points[i].done[d]).collect();
        for (k, &from) in done.iter().enumerate() {
            let to = done[(k + 1) % done.len()];
            let mut i = (from + 1) % points.len();
            while i != to {
                points[i].new[d] = between(&points[from], &points[to], points[i].old[d], d);
                i = (i + 1) % points.len();
            }
        }
    }
}

fn between(a: &Point, b: &Point, at: i32, d: usize) -> i32 {
    let (low, high) = if a.old[d] <= b.old[d] { (a, b) } else { (b, a) };
    if at <= low.old[d] {
        at + low.new[d] - low.old[d]
    } else if at >= high.old[d] {
        at + high.new[d] - high.old[d]
    } else {
        a.new[d] + mul_div(at - a.old[d], b.new[d] - a.new[d], b.old[d] - a.old[d])
    }
}

/// The letter's fitted points and width, in 1/64 of a pixel.
fn fit(shape: &Shape, face: &Face, wide: i32) -> (Vec<[i32; 2]>, i32) {
    let wide = mul(wide, face.scale[0]);
    if shape.points.is_empty() {
        return (vec![], round(wide));
    }
    let mut o = outline(shape, face.scale);
    bends(&mut o.points, &o.starts);
    let (mut left, mut right) = (0, round(wide));
    for d in [1, 0] {
        let mut segs = segments(&o, d);
        let mut edges = edges(&mut segs, d, face.scale[d], face.near);
        if d == 1 {
            face.zones_of(&mut edges, o.main[1]);
        }
        place(&mut edges, d, face.stem[d]);
        follow(&mut o, &segs, &edges, d);
        if let (0, Some(a), Some(b)) = (d, edges.first(), edges.last()) {
            let free = wide - b.old;
            left = round(a.new - a.old - if a.old < 24 { 5 } else { 0 });
            right = round(b.new + free + if free < 24 { 5 } else { 0 });
        }
    }
    (o.points.iter().map(|p| [p.new[0] - left, p.new[1]]).collect(), right - left)
}

/// The font with every letter fitted to `size` pixels: one unit is 1/64 of a pixel, and a letter
/// takes the pixel more that the original's interface leaves after each.
/// On a dense screen `size` is in its own pixels, so that gap is narrower there (ours).
pub fn fitted(font: &[u8], size: u16) -> Option<Vec<u8>> {
    let mut head = table(font, b"head")?.get(..54)?.to_vec();
    let mut hhea = table(font, b"hhea")?.get(..36)?.to_vec();
    let (maxp, hmtx, cmap) = (table(font, b"maxp")?, table(font, b"hmtx")?, table(font, b"cmap")?);
    let (em, count, rows) = (word(&head, 18)?, word(maxp, 4)?, word(&hhea, 34)?);
    let file = File { glyf: table(font, b"glyf")?, loca: table(font, b"loca")?, long: word(&head, 50)? != 0, cmap };
    let face = Face::new(&file, em as i32, size as i32);
    head[18..20].copy_from_slice(&(size * 64).to_be_bytes());
    head[50..52].copy_from_slice(&[0, 1]);
    for at in [4, 6, 8] {
        let v = mul(short(&hhea, at)?, mul_div(size as i32 * 64, 0x10000, em as i32));
        hhea[at..at + 2].copy_from_slice(&(v as i16).to_be_bytes());
    }
    hhea[34..36].copy_from_slice(&(count as u16).to_be_bytes());
    let (mut widths, mut places, mut glyphs) = (vec![], vec![], vec![]);
    let put = |to: &mut Vec<u8>, v: i32| to.extend((v as i16).to_be_bytes());
    for id in 0..count {
        places.extend((glyphs.len() as u32).to_be_bytes());
        let shape = file.shape(id, 0).unwrap_or_default();
        let (points, wide) = fit(&shape, &face, word(hmtx, 4 * id.min(rows.checked_sub(1)?))? as i32);
        let edge = |d: usize, most: bool| {
            let all = points.iter().map(|p| p[d]);
            (if most { all.max() } else { all.min() }).unwrap_or(0)
        };
        put(&mut widths, wide + 64);
        put(&mut widths, edge(0, false));
        if points.is_empty() {
            continue;
        }
        put(&mut glyphs, shape.ends.len() as i32);
        for v in [edge(0, false), edge(1, false), edge(0, true), edge(1, true)] {
            put(&mut glyphs, v);
        }
        for &end in &shape.ends {
            put(&mut glyphs, end as i32);
        }
        put(&mut glyphs, 0);
        glyphs.extend(shape.points.iter().map(|p| p.1 as u8));
        for d in 0..2 {
            let mut last = 0;
            for p in &points {
                put(&mut glyphs, p[d] - last);
                last = p[d];
            }
        }
        glyphs.resize(glyphs.len().next_multiple_of(4), 0);
    }
    places.extend((glyphs.len() as u32).to_be_bytes());
    let tables: [(&[u8], &[u8]); 7] =
        [(b"cmap", cmap), (b"glyf", &glyphs), (b"head", &head), (b"hhea", &hhea), (b"hmtx", &widths), (b"loca", &places), (b"maxp", maxp)];
    let mut out = vec![0, 1, 0, 0, 0, tables.len() as u8, 0, 0, 0, 0, 0, 0];
    let mut at = out.len() + 16 * tables.len();
    for (tag, data) in tables {
        out.extend(tag);
        for v in [0, at as u32, data.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in tables {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

/// The dark (or light) stain under a letter: how much of each pixel it takes, from the corner
/// `left` pixels right of the pen and `top` pixels over the line.
pub struct Stain {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub alpha: Vec<u8>,
}

/// The shadow of a letter of a [`fitted`] font as the theme's `GShadowFont` makes it: the letter
/// thicker by 0.075 of its height on every side, then every pixel the mean of the
/// nine round it.
pub fn shadow(fitted: &[u8], c: char) -> Option<Stain> {
    let part = |tag| table(fitted, tag);
    let shape = File { glyf: part(b"glyf")?, loca: part(b"loca")?, long: true, cmap: part(b"cmap")? }.letter(c)?;
    let px = |p: [i32; 2]| [p[0] as f32 / 64.0, p[1] as f32 / 64.0];
    let half = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let mut lines = vec![];
    let mut from = 0;
    for &end in &shape.ends {
        let ring = shape.points.get(from..=end)?;
        from = end + 1;
        for (i, &(p, on)) in ring.iter().enumerate() {
            let (p, next) = (px(p), ring[(i + 1) % ring.len()]);
            if on {
                if next.1 {
                    lines.push([p, px(next.0)]);
                }
                continue;
            }
            let to = |q: ([i32; 2], bool)| if q.1 { px(q.0) } else { half(p, px(q.0)) };
            let (a, b) = (to(ring[(i + ring.len() - 1) % ring.len()]), to(next));
            let on_curve = |k: i32| {
                let t = k as f32 / 6.0;
                let at = |d: usize| (1.0 - t) * (1.0 - t) * a[d] + 2.0 * t * (1.0 - t) * p[d] + t * t * b[d];
                [at(0), at(1)]
            };
            lines.extend((0..6).map(|k| [on_curve(k), on_curve(k + 1)]));
        }
    }
    let edge = |d: usize| {
        let all = shape.points.iter().map(|p| p.0[d]);
        Some((all.clone().min()?.div_euclid(64), -(-all.max()?).div_euclid(64)))
    };
    let ((x0, x1), (y0, y1)) = (edge(0)?, edge(1)?);
    let more = 0.075 * (y1 - y0) as f32;
    let (left, top) = (x0 - 2, y1 + 2);
    let (width, height) = ((x1 - x0 + 4) as usize, (y1 - y0 + 4) as usize);
    // eight samples a pixel each way: near a line, or between them
    const N: usize = 8;
    let (wide, high) = (width * N, height * N);
    let x_of = |i: usize| left as f32 + (i as f32 + 0.5) / N as f32;
    let y_of = |j: usize| top as f32 - (j as f32 + 0.5) / N as f32;
    let first = |at: f32, most: usize| ((at * N as f32 - 0.5).ceil().max(0.0) as usize).min(most);
    let mut inked = vec![false; wide * high];
    let mut turns = vec![0; (wide + 1) * high];
    for &[a, b] in &lines {
        let d = [b[0] - a[0], b[1] - a[1]];
        let far = (d[0] * d[0] + d[1] * d[1]).max(1e-9);
        for j in first(top as f32 - a[1].max(b[1]) - more, high)..first(top as f32 - a[1].min(b[1]) + more, high) {
            for i in first(a[0].min(b[0]) - more - left as f32, wide)..first(a[0].max(b[0]) + more - left as f32, wide) {
                let q = [x_of(i) - a[0], y_of(j) - a[1]];
                let t = ((q[0] * d[0] + q[1] * d[1]) / far).clamp(0.0, 1.0);
                inked[j * wide + i] |= (q[0] - t * d[0]).powi(2) + (q[1] - t * d[1]).powi(2) < more * more;
            }
        }
        for j in 0..high {
            let y = y_of(j);
            if (a[1] <= y) != (b[1] <= y) {
                let turn = if a[1] <= y { 1 } else { -1 };
                turns[j * (wide + 1)] += turn;
                turns[j * (wide + 1) + first(a[0] + (y - a[1]) / d[1] * d[0] - left as f32, wide)] -= turn;
            }
        }
    }
    let mut alpha = vec![0u32; width * height];
    for j in 0..high {
        let mut inside = 0;
        for i in 0..wide {
            inside += turns[j * (wide + 1) + i];
            alpha[j / N * width + i / N] += u32::from(inside != 0 || inked[j * wide + i]);
        }
    }
    alpha.iter_mut().for_each(|a| *a = *a * 255 / (N * N) as u32);
    for (step, count) in [(1, width), (width, height)] {
        alpha = (0..alpha.len())
            .map(|i| {
                let k = i / step % count;
                let near = [(k > 0).then(|| alpha[i - step]), Some(alpha[i]), (k + 1 < count).then(|| alpha[i + step])];
                near.iter().flatten().sum::<u32>() / near.iter().flatten().count() as u32
            })
            .collect();
    }
    Some(Stain { left, top, width, alpha: alpha.into_iter().map(|a| a as u8).collect() })
}
