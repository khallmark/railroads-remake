//! Steel passenger and mail cars ride on the bogies of the game's second model.
use crate::model::{Binding, Couplings, SubMesh, Xf};
use crate::wagon_model::{self, HEIGHT, Kind, Mesh, WIDTH};

pub const STYLE: &str = "_steel";
pub const LONG: f32 = 300.0;
/// Game units per unit of the drawing, the same for both lengths.
const SCALE: f32 = 2.15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    len: f32,
    back: f32,
}

impl Size {
    pub fn of(car: &crate::economy::Car) -> Option<Self> {
        let b = car.body.as_ref()?;
        (b.style == STYLE && (180.0..=LONG).contains(&b.len)).then_some(Self { len: b.len, back: b.back })
    }

    pub fn key(self, file: &str) -> String {
        format!("{file}|steel|{}|{}", self.len, self.back)
    }

    /// Each bogie moves with its end of the car, pivot and wheels together.
    pub fn fit(self, c: &mut Couplings) -> [f32; 2] {
        if (c.length(), c.back) == (self.len, self.back) {
            return [0.0; 2];
        }
        let front = self.back + self.len;
        let by = [front - c.front, self.back - c.back];
        c.pivots[0] += by[0];
        c.pivots[1] += by[1];
        (c.front, c.back) = (front, self.back);
        by
    }
}

fn wheels(p: &mut SubMesh, by: [f32; 2]) {
    if by == [0.0; 2] {
        return;
    }
    // A bone may turn wheels at both ends. Give the back ones a copy with its own offset.
    if let Binding::Rigid(node) = p.binding {
        p.binding = Binding::Skin(vec![(node, Xf::ID)], vec![vec![(0, 1.0)]; p.positions.len()], None);
    }
    if let Binding::Skin(bones, weights, _) = &mut p.binding {
        let n = bones.len();
        bones.extend_from_within(..);
        for (w, v) in weights.iter_mut().zip(&p.positions) {
            if v[1] < 0.0 {
                for (b, _) in w {
                    *b += n as u16;
                }
            }
        }
        p.spread = [vec![by[0]; n], vec![by[1]; n]].concat();
    }
    for v in &mut p.positions {
        v[1] += by[usize::from(v[1] < 0.0)];
    }
}

/// Keep the node and its material: the animations still move it, hide it and light it.
fn put(p: &mut SubMesh, mesh: Mesh, world: &[Xf], centre: f32, texture: &str) {
    let back = world[p.node].back();
    p.binding = Binding::Rigid(p.node);
    p.positions = mesh.positions.iter().map(|&[x, y, z]| [-y * SCALE, centre + x * SCALE, z * SCALE]).collect();
    p.normals = mesh.normals.iter().map(|&[x, y, z]| [-y, x, z]).collect();
    p.rest = p.positions.iter().map(|&v| back.apply(v)).collect();
    p.rest_normals = p.normals.iter().map(|&v| back.apply_dir(v)).collect();
    p.colors = vec![[1.0; 4]; p.positions.len()];
    p.raw_colors.clone_from(&p.colors);
    (p.uvs, p.triangles) = (mesh.uvs, mesh.triangles);
    p.texture = Some(texture.to_string());
}

/// Only the shell and glass get new geometry. Leave the loading props and their textures alone.
pub(crate) fn replace(body: &mut crate::actors::Body, size: Size, by: [f32; 2], mut upload: impl FnMut(String, Vec<u8>)) {
    let kind = match body.nif.to_ascii_lowercase().as_str() {
        "passenger_car_v2.nif" => Kind::Passenger,
        "mail_car_v2.nif" => Kind::Mail,
        _ => return,
    };
    let m = &mut body.model;
    let world = m.worlds(&m.rest_locals());
    let centre = size.back + size.len * 0.5;
    let name = size.key(&body.nif);
    let [diff, normal, spec, mask] = ["diff", "nrml", "spec", "emsk"].map(|map| format!("{name}|{map}"));
    let wagon_model::Wagon { body: shell, windows, colour, mask: stripe } = wagon_model::build(kind, size.len / SCALE);
    let (mut shell, mut windows) = (Some(shell), Some(windows));
    for p in &mut m.parts {
        let tex = p.texture.as_deref().unwrap_or_default().to_ascii_lowercase();
        if tex.starts_with("wheels") {
            wheels(p, by);
            continue;
        }
        // The sides and the row of windows span both bogies. A crate or a person does not.
        let spans = p.positions.iter().any(|v| v[1] < -50.0) && p.positions.iter().any(|v| v[1] > 50.0);
        let glass = tex.contains("window") || tex.contains("glass");
        if !spans && !glass {
            continue;
        }
        if !glass && let Some(mesh) = shell.take() {
            put(p, mesh, &world, centre, &diff);
            p.normal_map = Some(normal.clone());
            p.spec_map = Some(spec.clone());
            p.env_mask = Some(mask.clone());
        } else if !glass && kind == Kind::Mail && tex.contains("mail") && p.normal_map.is_some() {
            p.triangles.clear();
        } else if let Some(mesh) = windows.take() {
            put(p, mesh, &world, centre, &diff);
        }
    }
    m.min = [-42.0, size.back, -0.3];
    m.max = [42.0, size.back + size.len, 108.0];
    body.nif = name;
    for (key, pixels) in [diff, normal, spec, mask].into_iter().zip(pictures(colour, stripe)) {
        upload(key, pixels);
    }
}

fn pictures(mut colour: Vec<u8>, mut normal: Vec<u8>) -> [Vec<u8>; 4] {
    let mut spec = Vec::with_capacity(WIDTH * HEIGHT * 4);
    let mut mask = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for (i, (rgb, n)) in colour.as_chunks_mut::<4>().0.iter_mut().zip(normal.as_chunks_mut::<4>().0).enumerate() {
        let glass = i / WIDTH >= 280 && i % WIDTH >= 340;
        let stripe = n[0] > 0;
        let reflect = if stripe {
            20
        } else if glass {
            50
        } else if rgb[0] > 125 {
            60
        } else {
            12
        };
        let shine = if glass { 150 } else { 100 };
        for c in &mut rgb[..3] {
            *c = if stripe { 150 } else { (f32::from(*c) * if glass { 0.9 } else { 0.74 }) as u8 };
        }
        // The train shader takes the railroad's colour where normal alpha is zero.
        *n = [128, 128, 255, if stripe { 0 } else { 255 }];
        spec.extend([shine, shine, shine, 255]);
        mask.extend([reflect, reflect, reflect, 255]);
    }
    [colour, normal, spec, mask]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Model, Node, Plain, Surface};

    #[test]
    fn the_bogies_follow_the_hookups_after_the_wheels_turn() {
        let mut hooks = Couplings { front: 103.0, back: -108.0, pivots: [57.0, -62.0] };
        let short = Size { len: 211.0, back: -108.0 };
        let long = Size { len: LONG, back: -150.0 };
        assert_ne!(short.key("car"), long.key("car"));
        assert_eq!(short.fit(&mut hooks), [0.0; 2]);
        let by = long.fit(&mut hooks);
        assert_eq!((hooks.length(), hooks.back, hooks.pivots), (300.0, -150.0, [104.0, -104.0]));
        let mut p = part("Wheels", 60.0);
        p.binding = Binding::Skin(vec![(0, Xf::ID)], vec![vec![(0, 1.0)]; 2], None);
        wheels(&mut p, by);
        let turn = Xf { rot: [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]], ..Xf::ID };
        let m = Model { name: String::new(), nodes: vec![], parts: vec![p], min: [0.; 3], max: [0.; 3] };
        assert_eq!(m.shape(0, &[turn]).0, [[0., -42., -60.], [0., 47., 60.]]);
    }

    fn part(texture: &str, half: f32) -> SubMesh {
        let positions = vec![[0., -half, 0.], [0., half, 0.]];
        SubMesh {
            rest: positions.clone(),
            positions,
            normals: vec![],
            rest_normals: vec![],
            uvs: vec![],
            colors: vec![],
            raw_colors: vec![],
            triangles: vec![],
            texture: Some(texture.into()),
            normal_map: None,
            spec_map: None,
            env_mask: None,
            env_map: None,
            surface: Surface::default(),
            slides: Default::default(),
            material: vec![0],
            picture: vec![0],
            path: vec![],
            binding: Binding::Rigid(0),
            spread: vec![],
            node: 0,
        }
    }

    #[test]
    fn both_lengths_keep_the_loading_props_and_window_material() {
        let glass = Plain { glow: [0.6; 3], own: [1.; 3], sun: [0.; 3], fixed: true };
        let draw = |kind: &str, len| {
            let node = Node { name: String::new(), first: true, block: 0, parent: None, local: Xf::ID, ground: None };
            let mut parts = vec![part("Shell", 100.), part("Cargo", 10.), part("Windows", 80.)];
            parts[2].surface.plain = Some(glass);
            let model = Model { name: String::new(), parts, nodes: vec![node], min: [0.; 3], max: [0.; 3] };
            let mut body = crate::actors::Body { model, nif: format!("{kind}_Car_v2.nif"), acts: vec![], passes: Default::default() };
            replace(&mut body, Size { len, back: -len * 0.5 }, [0.; 2], |name, pixels| {
                if name.ends_with("|nrml") {
                    let (pixels, _) = pixels.as_chunks::<4>();
                    assert!(pixels.contains(&[128, 128, 255, 0]) && pixels.contains(&[128, 128, 255, 255]));
                }
            });
            let parts = &body.model.parts;
            assert_eq!(parts[1].texture.as_deref(), Some("Cargo"));
            assert_eq!(parts[1].positions.len(), 2);
            assert_eq!((parts[2].surface.plain, &parts[2].material), (Some(glass), &vec![0]));
            let extent = |k: usize| parts[0].positions.iter().map(|v| v[k].abs()).fold(0.0, f32::max);
            assert!((extent(1) * 2.0 - len).abs() < 0.001);
            (extent(0), extent(2), parts[2].positions.len())
        };
        for kind in ["Passenger", "Mail"] {
            let (w, h, short) = draw(kind, 211.0);
            let (width, height, long) = draw(kind, LONG);
            assert_eq!((w, h), (width, height));
            assert!(short < long);
        }
    }
}
