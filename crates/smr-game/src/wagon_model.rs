//! Stainless steel cars. X runs along the car, Z up from the rail heads.
use macroquad::math::{Vec3, vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Passenger,
    Mail,
}

#[derive(Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
}

pub const WIDTH: usize = 1024;
pub const HEIGHT: usize = 512;

pub struct Wagon {
    pub body: Mesh,
    pub windows: Mesh,
    /// Both images are WIDTH by HEIGHT, RGBA8, row zero at v = 0.
    pub colour: Vec<u8>,
    /// White on the company stripe, transparent black elsewhere.
    pub mask: Vec<u8>,
}

// 300 units for 25.9 m. The short car keeps the same cross section and window pitch.
const SIDE: f32 = 18.3;
const FLOOR: f32 = 12.;
const EAVE: f32 = 39.;
const STRIPE: std::ops::Range<f32> = 19.5..23.5;
const PITCH: f32 = 13.;

#[derive(Clone, Copy)]
struct Pane {
    x: f32,
    z: f32,
    w: f32,
    h: f32,
}

fn panes(kind: Kind, half: f32) -> Vec<Pane> {
    let mut panes = Vec::new();
    for s in [-1., 1.] {
        panes.push(Pane { x: s * (half - 10.), z: 30., w: 6., h: 9. });
    }
    match kind {
        Kind::Passenger => {
            let count = ((2. * half - 38.) / PITCH).floor() as i32;
            for i in 0..count {
                panes.push(Pane { x: (i as f32 - (count - 1) as f32 * 0.5) * PITCH, z: 30., w: 9., h: 9. });
            }
        }
        Kind::Mail => {
            for s in [-1., 1.] {
                for x in [half * 0.45, half * 0.45 + PITCH] {
                    if x > half - 19. {
                        break;
                    }
                    panes.push(Pane { x: s * x, z: 31., w: 7., h: 6. });
                }
                panes.push(Pane { x: s * 6., z: 31., w: 8., h: 6. });
            }
        }
    }
    panes
}

/// Vents on the roof stand this far apart, one in the middle and `vents` on each side of it.
const VENTS: f32 = 38.;

fn vents(half: f32) -> f32 {
    ((half - 15.) / VENTS).floor()
}

fn uv(x: f32, y: f32) -> [f32; 2] {
    [x / WIDTH as f32, y / HEIGHT as f32]
}

fn wall(p: Vec3) -> [f32; 2] {
    uv(512. + 3. * p.x, 144. - 3. * p.z)
}

fn roof(p: Vec3) -> [f32; 2] {
    uv(512. + 3. * p.x, 216. + 3. * p.y)
}

fn end(p: Vec3) -> [f32; 2] {
    uv(80. + 3. * p.y, 448. - 3. * p.z)
}

// Solid materials in the unused part of the end panel row.
const RUBBER: f32 = 200.;
const IRON: f32 = 240.;
const TRIM: f32 = 280.;
const SILVER: f32 = 320.;

impl Mesh {
    fn face(&mut self, points: &[Vec3], normal: Vec3, map: impl Fn(Vec3) -> [f32; 2]) {
        let base = self.positions.len() as u32;
        for &p in points {
            self.positions.push(p.to_array());
            self.normals.push(normal.to_array());
            self.uvs.push(map(p));
        }
        let reverse = (points[1] - points[0]).cross(points[2] - points[0]).dot(normal) < 0.;
        for i in base + 1..self.positions.len() as u32 - 1 {
            self.triangles.push(if reverse { [base, i + 1, i] } else { [base, i, i + 1] });
        }
    }

    fn block(&mut self, centre: Vec3, size: Vec3, material: f32) {
        let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * size * 0.5);
        for (n, a, b) in [(x, y, z), (y, z, x), (z, x, y)] {
            for sign in [-1., 1.] {
                let p = centre + sign * n;
                self.face(&[p - a - b, p + a - b, p + a + b, p - a + b], sign * n.normalize(), |_| uv(material, 350.));
            }
        }
    }

    fn shell(&mut self, half: f32) {
        // Half roof, from the gutter to the crown. Smooth the joins between roof panels.
        let arc = [(SIDE, EAVE), (17.8, 41.8), (16., 44.4), (12.8, 46.1), (7., 47.1), (0., 47.4)];
        for s in [-1., 1.] {
            let side = s * Vec3::Y;
            let a = vec3(-half, s * SIDE, FLOOR);
            let b = vec3(half, s * SIDE, FLOOR);
            let up = Vec3::Z * (EAVE - FLOOR);
            self.face(&[a, b, b + up, a + up], side, wall);

            let edge = arc.map(|(y, z)| vec3(0., s * y, z));
            let normals = edge.windows(2).map(|p| s * (p[1] - p[0]).cross(Vec3::X).normalize()).collect::<Vec<_>>();
            let dx = Vec3::X * half;
            for (i, &n) in normals.iter().enumerate() {
                let (a, b) = (edge[i], edge[i + 1]);
                self.face(&[a - dx, a + dx, b + dx, b - dx], n, roof);
                let start = if i == 0 { side } else { (n + normals[i - 1]).normalize() };
                let stop = if i + 1 == normals.len() { Vec3::Z } else { (n + normals[i + 1]).normalize() };
                let len = self.normals.len();
                self.normals[len - 4..].copy_from_slice(&[start, start, stop, stop].map(|v| v.to_array()));
            }

            let mut cap = vec![vec3(s * half, SIDE, FLOOR)];
            for (y, z) in arc {
                cap.push(vec3(s * half, y, z));
            }
            for &(y, z) in arc[..arc.len() - 1].iter().rev() {
                cap.push(vec3(s * half, -y, z));
            }
            cap.push(vec3(s * half, -SIDE, FLOOR));
            self.face(&cap, s * Vec3::X, end);
        }
        let floor = [(half, SIDE), (-half, SIDE), (-half, -SIDE), (half, -SIDE)].map(|(x, y)| vec3(x, y, FLOOR));
        self.face(&floor, -Vec3::Z, |_| uv(IRON, 350.));
    }

    fn skirt(&mut self, half: f32) {
        let span = half - 33.;
        let corner = |s: f32, t: f32, top: bool| {
            if top { vec3(s * span, t * SIDE, FLOOR) } else { vec3(s * (span - 7.), t * 16.7, 5.) }
        };
        for s in [-1., 1.] {
            let side = [corner(-1., s, true), corner(1., s, true), corner(1., s, false), corner(-1., s, false)];
            self.face(&side, vec3(0., s, -1.6 / 7.).normalize(), wall);
            let tip = [corner(s, -1., true), corner(s, 1., true), corner(s, 1., false), corner(s, -1., false)];
            self.face(&tip, vec3(s, 0., -1.).normalize(), |_| uv(IRON, 350.));
        }
        let bottom = [corner(1., 1., false), corner(-1., 1., false), corner(-1., -1., false), corner(1., -1., false)];
        self.face(&bottom, -Vec3::Z, |_| uv(IRON, 350.));
    }

    fn gangways(&mut self, half: f32) {
        for s in [-1., 1.] {
            for t in [-1., 1.] {
                self.block(vec3(s * (half + 2.), t * 6.4, 26.), vec3(4., 2.4, 24.), RUBBER);
                for rib in [1., 3.] {
                    self.block(vec3(s * (half + rib), t * 7.8, 26.), vec3(0.8, 0.6, 24.), IRON);
                }
                self.block(vec3(s * (half - 10.), t * 16., 10.4), vec3(12., 4., 3.2), IRON);
                self.block(vec3(s * (half - 10.), t * 16., 8.5), vec3(12., 4., 0.6), TRIM);
                self.block(vec3(s * (half - 17.), t * 18.5, 21.), vec3(0.8, 0.9, 14.), SILVER);
            }
            self.block(vec3(s * (half + 2.), 0., 39.), vec3(4., 15.2, 2.), RUBBER);
            self.block(vec3(s * (half + 2.), 0., 13.5), vec3(4., 15.2, 1.), IRON);
        }
    }

    fn vents(&mut self, half: f32) {
        let last = vents(half) as i32;
        for i in -last..=last {
            let x = i as f32 * VENTS;
            self.block(vec3(x, 0., 47.5), vec3(16., 11., 1.4), TRIM);
            self.block(vec3(x, 0., 48.7), vec3(13., 8., 1.), IRON);
            if i.abs() == last {
                self.block(vec3(x, 0., 49.6), vec3(14., 9., 0.8), SILVER);
            } else {
                for j in [-1., 0., 1.] {
                    self.block(vec3(x + j * 4.6, 0., 49.6), vec3(3., 9., 0.8), SILVER);
                }
            }
        }
    }

    fn sliding_door(&mut self, half: f32) {
        let end = (half - 2.).min(48.);
        let centre = (end - 18.) * 0.5;
        for s in [-1., 1.] {
            self.block(vec3(centre, s * 18.7, 37.8), vec3(end + 17., 1.2, 1.5), IRON);
            self.block(vec3(centre, s * 18.9, 38.5), vec3(end + 18., 1.5, 0.7), SILVER);
            for x in [-12., 12.] {
                self.block(vec3(x, s * 19.1, 36.8), vec3(3., 1.2, 3.), TRIM);
            }
            self.block(vec3(centre, s * 18.6, 12.6), vec3(end + 17., 1., 1.), IRON);
            self.block(vec3(-13., s * 18.7, 24.), vec3(1., 1.2, 6.), IRON);
            self.block(vec3(-13., s * 19.3, 24.), vec3(0.7, 0.5, 4.), SILVER);
        }
    }

    fn glass(&mut self, pane: Pane) {
        let Pane { x, z, w, h } = pane;
        let (a, b) = (w * 0.5, h * 0.5);
        let corners = [(-a + 1., -b), (a - 1., -b), (a, 1. - b), (a, b - 1.), (a - 1., b), (1. - a, b), (-a, b - 1.), (-a, 1. - b)];
        for s in [-1., 1.] {
            let points = corners.map(|(u, v)| vec3(x + u, s * (SIDE + 0.12), z + v));
            self.face(&points, s * Vec3::Y, |p| uv(450. + 7. * (p.x - x), 360. - 10. * (p.z - z)));
        }
    }

    fn end_glass(&mut self, half: f32) {
        for s in [-1., 1.] {
            let points = [(-3., 26.), (3., 26.), (3., 34.), (-3., 34.)].map(|(y, z)| vec3(s * (half + 0.12), y, z));
            self.face(&points, s * Vec3::X, |p| uv(450. + 7. * p.y, 360. - 10. * (p.z - 30.)));
        }
    }
}

type Rgb = [u8; 3];

fn tone(rgb: Rgb, value: f32) -> Rgb {
    rgb.map(|c| (c as f32 + value) as u8)
}

fn steel(x: f32, z: f32) -> Rgb {
    let streak = (x * 0.23).sin() * 3. + (x * 0.73).cos() * 2.;
    let dirt = streak - (14. - z).max(0.) * (6. + 0.55 * streak);
    let flute = if !(19. ..=36.5).contains(&z) { (z * 3.1).cos() * 25. } else { 0. };
    tone([182, 189, 193], dirt + flute + 12. * (z * 0.4).sin())
}

fn paint_side(kind: Kind, half: f32, panes: &[Pane], x: f32, z: f32) -> (Rgb, bool) {
    let door = (x.abs() - half + 10.).abs();
    let mail = kind == Kind::Mail && x.abs() < 16.;
    let mut base = steel(x, z);
    if z < 12. {
        let seam = (x + 15.).rem_euclid(30.);
        if seam < 0.6 || z < 5.8 {
            base = tone(base, -46.);
        } else if (seam - 15.).abs() < 1.8 && (z - 10.).abs() < 0.55 {
            base = [58, 65, 69];
        }
    }
    if (24.5..36.).contains(&z) {
        base = tone([84, 95, 103], (z - 30.) * 3. + (x * 0.15).sin() * 5.);
    }
    if (z - 36.4).abs() < 0.4 || (z - 24.1).abs() < 0.4 {
        base = [231, 235, 232];
    }
    if door < 5.8 || mail {
        let d = if mail { 16. - x.abs() } else { 5.8 - door };
        if (12.5..38.).contains(&z) {
            if d < 0.65 || !(13.2..37.3).contains(&z) {
                return ([49, 60, 66], false);
            }
            base = tone([151, 161, 167], 12. * (z * 0.5).sin());
            if mail && (d < 2. || z < 19.) {
                base = tone(steel(x, z), -36.);
            }
            if d < 1.3 {
                base = [231, 235, 232];
            }
            if !mail && (x.abs() - half + 13.7).abs() < 0.6 && (23.5..26.).contains(&z) {
                base = [38, 44, 50];
            }
        }
    }
    if STRIPE.contains(&z) && x.abs() <= half {
        return (tone([183, 46, 36], (z - 21.) * 4.), true);
    }
    if (24. ..37.).contains(&z) {
        for pane in panes {
            let dx = (x - pane.x).abs() - pane.w * 0.5;
            let dz = (z - pane.z).abs() - pane.h * 0.5;
            let dist = dx.max(dz).max((dx + dz + 1.) * std::f32::consts::FRAC_1_SQRT_2);
            if dist < 0.65 {
                return ([24, 35, 42], false);
            }
            if dist < 1.25 {
                return ([210, 221, 226], false);
            }
        }
    }
    (base, false)
}

fn paint_roof(half: f32, x: f32, y: f32) -> Rgb {
    let y = y.abs();
    let seam = (x + 9.5).rem_euclid(19.);
    let joint = if seam < 0.55 {
        -21.
    } else if seam < 1. {
        15.
    } else {
        0.
    };
    let mut shade = joint + 11. * (y * 0.65).cos() + 3. * (x * 0.45).sin();
    if (6. ..15.).contains(&y) {
        shade += 12. * ((y - 6.) * 2.8).cos();
    }
    if (y - 5.5).abs() < 0.5 || (y - 15.5).abs() < 0.5 {
        shade -= 34.;
    }
    // soot around each vent
    let vent = x - (x / VENTS).round().clamp(-vents(half), vents(half)) * VENTS;
    shade -= 37. * (1. - (vent / 13.).powi(2) - (y / 8.).powi(2)).max(0.);
    tone([153, 162, 168], shade)
}

fn paint_end(y: f32, z: f32) -> Rgb {
    let y = y.abs();
    if y < 7.5 && z < 40. {
        if y > 4.8 || !(14.5..37.5).contains(&z) {
            return [20, 24, 27];
        }
        if y < 3.6 && (25.4..34.6).contains(&z) {
            return [26, 42, 52];
        }
        if y < 3.6 && (16. ..22.).contains(&z) {
            return [74, 84, 88];
        }
        return tone([104, 115, 121], (z - 26.) * 1.5);
    }
    let marker = (y - 13.).hypot(z - 36.);
    if marker < 1.9 {
        return if marker < 1.2 { [87, 45, 41] } else { [47, 57, 62] };
    }
    let shadow = (13. - y).max(0.) * 7.;
    let trim = if (y - 16.).abs() < 0.6 && z < 40. { 32. } else { 0. };
    tone(steel(y, z), trim - shadow - 24.)
}

fn paint(kind: Kind, half: f32, panes: &[Pane]) -> (Vec<u8>, Vec<u8>) {
    let mut colour = Vec::with_capacity(WIDTH * HEIGHT * 4);
    let mut mask = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for row in 0..HEIGHT {
        for col in 0..WIDTH {
            let u = col as f32 + 0.5;
            let v = row as f32 + 0.5;
            let x = (u - 512.) / 3.;
            let mut stripe = false;
            let rgb = if row < 150 {
                let (rgb, marked) = paint_side(kind, half, panes, x, (144. - v) / 3.);
                stripe = marked;
                rgb
            } else if row < 280 {
                paint_roof(half, x, (v - 216.) / 3.)
            } else if col < 160 {
                paint_end((u - 80.) / 3., (448. - v) / 3.)
            } else if u < RUBBER + 20. {
                [30, 34, 38]
            } else if u < IRON + 20. {
                [60, 70, 78]
            } else if u < TRIM + 20. {
                [130, 140, 148]
            } else if u < SILVER + 20. {
                [192, 201, 205]
            } else {
                let glint = (1. - (u - 430. + (v - 360.) * 0.38).abs() / 16.).max(0.);
                tone([36, 63, 79], (360. - v) * 0.47 + 14. * glint)
            };
            colour.extend([rgb[0], rgb[1], rgb[2], 255]);
            mask.extend([if stripe { 255 } else { 0 }; 4]);
        }
    }
    (colour, mask)
}

/// Overall length includes the two 4-unit gangways.
pub fn build(kind: Kind, length: f32) -> Wagon {
    let half = length * 0.5 - 4.;
    let panes = panes(kind, half);
    let mut body = Mesh::default();
    body.shell(half);
    body.skirt(half);
    body.gangways(half);
    body.vents(half);
    if kind == Kind::Mail {
        body.sliding_door(half);
    }
    let mut windows = Mesh::default();
    for &pane in &panes {
        windows.glass(pane);
    }
    windows.end_glass(half);
    let (colour, mask) = paint(kind, half, &panes);
    Wagon { body, windows, colour, mask }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soot_is_only_around_the_vents_that_are_there() {
        let (short, long) = (45., 65.);
        assert_eq!((vents(short), vents(long)), (0., 1.));
        let light = |half, x| i32::from(paint_roof(half, x, 3.)[0]);
        assert!(light(short, 38.) > light(short, 0.) + 20, "no vent near the end of a short car");
        assert!(light(long, 38.) < light(short, 38.) - 20, "one there on a long car");
        assert_eq!(light(short, 0.), light(long, 0.));
    }
}
