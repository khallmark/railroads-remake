//! Game file lookup by name across loose `Assets\` files and the FPK archives.

use anyhow::{Context, Result};
use smr_assets::FpkArchive;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[cfg(target_os = "ios")]
thread_local! {
    static READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Indexed asset reads on the render thread since the preceding frame.
#[cfg(target_os = "ios")]
pub fn take_read_count() -> u64 {
    READS.take()
}

enum Source {
    Loose(PathBuf),
    Packed(usize, usize),
}

pub struct Assets {
    archives: Vec<FpkArchive>,
    /// lowercase base name -> where to read it (loose files win over archives)
    index: HashMap<String, Source>,
}

fn base_name(name: &str) -> String {
    name.rsplit(['\\', '/']).next().unwrap_or(name).to_lowercase()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

impl Assets {
    pub fn open(install: &Path) -> Result<Self> {
        let mut archives = Vec::new();
        let mut index = HashMap::new();
        if let Some(map) = crate::files::map(install) {
            index.extend(map.files().map(|(name, p)| (name.to_string(), Source::Loose(p.to_path_buf()))));
        }
        // the strongest folder first: its loose files, then its archives, of which the newest file counts
        for root in crate::files::Folder::new(install, "Assets").all() {
            let mut files = Vec::new();
            walk(root, &mut files);
            files.sort();
            let packed = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("fpk"));
            let (mut packs, mut loose): (Vec<_>, Vec<_>) = files.into_iter().partition(packed);
            // the Mac version has its updates in folders: they come last, the newest at the end
            loose.sort_by_key(|p| {
                let top = p.strip_prefix(root).ok().and_then(|p| p.iter().next());
                top.is_some_and(|t| t.to_string_lossy().to_lowercase().starts_with("update_"))
            });
            packs.sort_by_key(|p| (!base_name(&p.to_string_lossy()).starts_with("update"), std::cmp::Reverse(p.clone())));
            let mut own = HashMap::new();
            for p in loose {
                own.insert(base_name(&p.to_string_lossy()), Source::Loose(p));
            }
            for p in packs {
                let a = match FpkArchive::open(&p) {
                    Ok(a) => a,
                    Err(e) if root.starts_with(crate::files::base(install)) => return Err(e),
                    Err(e) => {
                        eprintln!("{}: {e:#}", p.display());
                        continue;
                    }
                };
                archives.push(a);
                let packed = |b: usize, k: usize| &archives[b].entries[k];
                let b = archives.len() - 1;
                for (k, e) in archives[b].entries.iter().enumerate() {
                    let older = |s: &Source| matches!(*s, Source::Packed(b, k) if packed(b, k).timestamp < e.timestamp);
                    let name = base_name(&e.name);
                    if own.get(&name).is_none_or(older) {
                        own.insert(name, Source::Packed(b, k));
                    }
                }
            }
            own.into_iter().for_each(|(name, from)| {
                index.entry(name).or_insert(from);
            });
        }
        Ok(Self { archives, index })
    }

    /// NIF named by a KFM; tries `name.kfm` and then `name_v1.kfm` (car KFMs are versioned).
    /// The lists of players' maps also name a NIF itself.
    pub fn kfm_nif(&self, kfm: &str) -> Option<String> {
        if plain(kfm) {
            return self.contains(kfm).then(|| kfm.to_string());
        }
        [kfm.to_string(), format!("{}_v1.kfm", stem(kfm))]
            .iter()
            .find_map(|n| self.read(n).ok().and_then(|b| kfm_model(&b)))
            .filter(|n| self.contains(n))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.index.contains_key(&base_name(name))
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        #[cfg(target_os = "ios")]
        READS.set(READS.get() + 1);
        match self.index.get(&base_name(name)).with_context(|| format!("asset {name} not found"))? {
            Source::Loose(p) => Ok(std::fs::read(p)?),
            Source::Packed(a, k) => self.archives[*a].read_entry(*k),
        }
    }

    /// The small picture of a good for lines of text: the game has them in a folder of their own
    /// (`folder`), mods also among the rest.
    pub fn good_icon(&self, folder: &crate::files::Folder, name: &str) -> Option<crate::dds::Rgba> {
        std::fs::read(folder.join(name))
            .or_else(|_| self.read(name).map_err(std::io::Error::other))
            .ok()
            .and_then(|b| crate::tga::decode(&b))
    }

    /// All indexed names ending with `ext` (lowercase, e.g. ".nif").
    pub fn names_with(&self, ext: &str) -> Vec<&str> {
        let mut v: Vec<&str> = self.index.keys().filter(|k| k.ends_with(ext)).map(String::as_str).collect();
        v.sort();
        v
    }
}

/// A model named without a KFM: it has no animations.
pub fn plain(model: &str) -> bool {
    model.to_lowercase().ends_with(".nif")
}

/// A model's name without its `.kfm` (or `.nif`).
pub fn stem(model: &str) -> &str {
    let end = model.len().saturating_sub(4);
    match model.get(end..) {
        Some(e) if e.eq_ignore_ascii_case(".kfm") || e.eq_ignore_ascii_case(".nif") => &model[..end],
        _ => model,
    }
}

/// NIF file referenced by a KFM (the string after the header).
pub fn kfm_model(kfm: &[u8]) -> Option<String> {
    let header_end = kfm.iter().position(|&b| b == b'\n')? + 1;
    let mut at = header_end + 1; // u8 flag
    let len = u32::from_le_bytes(kfm.get(at..at + 4)?.try_into().ok()?) as usize;
    at += 4;
    Some(String::from_utf8_lossy(kfm.get(at..at + len)?).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::install_dir;

    #[test]
    fn an_unknown_car_style_uses_the_second_model_and_its_hookups() {
        let files = ["Mail_Car_v2.kfm", "Mail_Car_dummies_v2.nif", "Mail_Car_local.kfm"];
        let index = files.map(|file| (base_name(file), Source::Loose(file.into()))).into();
        let assets = Assets { archives: vec![], index };
        let car = |style| crate::world::car_variant(&assets, "Mail_Car.kfm", "Mail_Car_dummies.nif", style);
        for style in ["_steel", "_unknown"] {
            assert_eq!(car(style), (files[0].into(), files[1].into()));
        }
        assert_eq!(car("_local"), (files[2].into(), files[1].into()));
    }

    /// An archive of small files: name, time and the bytes.
    fn archive(files: &[(&str, u64, &[u8])]) -> Vec<u8> {
        let mut head = [&4u32.to_le_bytes()[..], b"FPK_\0", &(files.len() as u32).to_le_bytes()].concat();
        let padded = |n: &str| n.len().next_multiple_of(4);
        let mut at = head.len() + files.iter().map(|f| 20 + padded(f.0)).sum::<usize>();
        for (name, time, bytes) in files {
            head.extend((name.len() as u32).to_le_bytes());
            head.extend(name.bytes().map(|b| b + 1));
            let gap = padded(name) - name.len();
            head.extend((0..gap).map(|k| if k == 0 { gap as u8 } else { 0 }));
            head.extend(time.to_le_bytes());
            head.extend((bytes.len() as u32).to_le_bytes());
            head.extend((at as u32).to_le_bytes());
            at += bytes.len();
        }
        files.iter().for_each(|f| head.extend(f.2));
        head
    }

    #[test]
    fn the_newest_of_files_in_archives_counts() {
        let top = std::env::temp_dir().join(format!("smr-archives-{}", std::process::id()));
        std::fs::create_dir_all(top.join("Assets")).unwrap();
        let put = |name: &str, files: &[(&str, u64, &[u8])]| std::fs::write(top.join("Assets").join(name), archive(files)).unwrap();
        put("Patch0.FPK", &[("Car.kfm", 9, b"new"), ("same.dds", 5, b"first")]);
        put("Trains0.FPK", &[("car.kfm", 8, b"old"), ("same.dds", 5, b"last"), ("one.nif", 1, b"one")]);
        put("Update_1.FPK", &[("one.nif", 1, b"update")]);
        let a = Assets::open(&top).unwrap();
        let read = |name: &str| String::from_utf8(a.read(name).unwrap()).unwrap();
        let all = ["car.kfm", "same.dds", "one.nif"].map(read);
        std::fs::remove_dir_all(&top).unwrap();
        assert_eq!(all, ["new", "last", "update"]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn finds_grasshopper_model() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let a = Assets::open(&install).unwrap();
        let kfm = a.read("0_4_0_Grasshopper.kfm").unwrap();
        let nif = kfm_model(&kfm).unwrap();
        eprintln!("grasshopper nif: {nif}");
        assert!(a.contains(&nif), "{nif}");
    }
}

#[cfg(test)]
mod car_model_check {
    use super::*;
    use crate::world::{World, install_dir};

    /// Germany gives beer the cask wagon only in its own list.
    #[test]
    #[ignore = "needs the original game"]
    fn every_good_has_a_wagon() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        for (folder, _) in crate::world::scenarios(&install) {
            let w = World::load_scenario(&install, &folder).unwrap();
            for (g, good) in w.goods.iter().enumerate() {
                assert!(w.car_types.iter().any(|c| c.good == g), "{folder}: no wagon for {}", good.name);
            }
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn every_car_type_has_a_model() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let a = Assets::open(&install).unwrap();
        let w = World::load_us_east(&install).unwrap();
        for c in &w.car_types {
            assert!(a.kfm_nif(&c.kfm).is_some(), "{} ({})", c.name, c.kfm);
        }
    }
}

#[cfg(test)]
mod engine_model_check {
    use super::*;
    use crate::world::{World, install_dir};

    #[test]
    #[ignore = "needs the original game"]
    fn scenario_engines_have_models_and_wheel_layers() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let a = Assets::open(&install).unwrap();
        let w = World::load_us_east(&install).unwrap();
        for e in &w.engines {
            let nif = a.kfm_nif(&e.kfm);
            let stem = stem(&e.kfm).to_lowercase();
            let kfs: Vec<&str> = a.names_with(".kf").into_iter().filter(|n| n.to_lowercase().starts_with(&stem)).collect();
            eprintln!("{} {} {:?} tender {:?} -> {nif:?} {kfs:?}", e.name, e.year, e.kfm, e.tender);
            assert!(nif.is_some(), "{}", e.name);
        }
    }
}
