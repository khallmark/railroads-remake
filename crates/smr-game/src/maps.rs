//! Maps made by players (`UserMaps` of the original): 7z archives, or folders they were unpacked
//! to, among the mods. An archive is unpacked when its map is wanted, to where the system keeps
//! what can be made again; nothing in it is ever run.

use crate::files::{self, Map};
use anyhow::{Context, Result, anyhow, ensure};
use sevenz_rust2::{Archive, ArchiveReader, Password};
use std::fs::File;
use std::io::BufReader;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

/// How the name of a player's map begins where a scenario of the game has its folder's.
pub const PREFIX: &str = "UserMaps/";

/// The kinds of files the game reads; the rest of an archive stays in it.
const KINDS: [&str; 11] = ["xml", "tga", "dds", "nif", "kf", "kfm", "mp3", "wav", "bik", "ani", "txt"];

/// So many unpacked maps are kept, and no map may be larger than this.
const KEPT: usize = 5;
const LARGEST: u64 = 4 << 30;

/// In a folder of an unpacked map: which archive it is from, written when all of it is there.
const MARK: &str = "unpacked.txt";

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// `UserMaps/<archive or folder>/<scenario>`: what a saved game knows the map by.
    pub id: String,
    /// What the list of maps calls it.
    pub title: String,
    /// The archive or folder, and the scenario's file in it.
    place: PathBuf,
    scenario: String,
}

fn is_archive(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("7z")) && p.is_file()
}

/// `RRT_Scenario_User_CADIZ.xml` -> `CADIZ`; None for another file or a scenario of the game's own
/// kind, which mods lay over it (`_SCENARIOS_`).
fn scenario_of(path: &str) -> Option<&str> {
    let mut parts = path.rsplit(['/', '\\']);
    let stem = parts.next()?;
    let stem = stem.get(..stem.len().checked_sub(4)?).filter(|_| stem.to_ascii_lowercase().ends_with(".xml"))?;
    if parts.any(|d| d.eq_ignore_ascii_case("_SCENARIOS_")) {
        return None;
    }
    let after = |head: &str| stem.get(..head.len()).filter(|h| h.eq_ignore_ascii_case(head)).map(|_| &stem[head.len()..]);
    after("RRT_Scenario_User_").or_else(|| after("RRT_Scenario_")).filter(|n| !n.is_empty())
}

/// The scenarios in a folder, as paths from it.
fn scenarios_in(top: &Path) -> Vec<String> {
    fn walk(dir: &Path, before: &str, depth: u32, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = format!("{before}{}", e.file_name().to_string_lossy());
            match e.file_type() {
                Ok(t) if t.is_dir() && depth > 0 => walk(&e.path(), &format!("{name}/"), depth - 1, out),
                Ok(t) if t.is_file() && scenario_of(&name).is_some() => out.push(name),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(top, "", 6, &mut out);
    out
}

/// Is this folder a player's map (and nothing to lay over the game)?
pub fn is_map(folder: &Path) -> bool {
    !scenarios_in(folder).is_empty()
}

/// Does it hold more than one map in its folder `UserMaps`?
pub fn several(folder: &Path) -> bool {
    let inside = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    inside(folder).iter().filter(|p| is_shelf(p)).flat_map(|p| inside(p)).filter(|p| p.is_dir() && is_map(p)).count() > 1
}

/// A folder `UserMaps` with maps in folders of their own.
fn is_shelf(folder: &Path) -> bool {
    let named = folder.file_name().is_some_and(|n| n.eq_ignore_ascii_case("UserMaps"));
    named && folder.is_dir() && scenarios_in(folder).iter().all(|s| s.contains('/'))
}

/// The scenarios an archive or a folder holds. An archive is asked once.
fn inside(place: &Path) -> Vec<String> {
    type Asked = Vec<(PathBuf, Option<SystemTime>, Vec<String>)>;
    static ASKED: Mutex<Asked> = Mutex::new(Vec::new());
    if !is_archive(place) {
        return scenarios_in(place);
    }
    let when = std::fs::metadata(place).and_then(|m| m.modified()).ok();
    let mut asked = ASKED.lock().unwrap();
    if let Some((.., s)) = asked.iter().find(|a| a.0 == place && a.1 == when) {
        return s.clone();
    }
    let files = || Ok(Archive::read(&mut BufReader::new(File::open(place)?), &Password::empty())?.files);
    let all = files().map_err(|e: anyhow::Error| eprintln!("{}: {e}", place.display())).unwrap_or_default();
    let all: Vec<String> = all.into_iter().filter(|f| !f.is_directory && scenario_of(&f.name).is_some()).map(|f| f.name).collect();
    asked.push((place.to_path_buf(), when, all.clone()));
    all
}

/// `Emerald_Coast_v2_00` -> `Emerald Coast 2.00`
fn title_of(stem: &str) -> String {
    let digits =
        |s: &str| s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
    let lower = stem.to_ascii_lowercase();
    match lower.rfind("_v").filter(|&i| digits(&lower[i + 2..])) {
        Some(i) => format!("{} {}", stem[..i].replace('_', " "), stem[i + 2..].replace('_', ".")),
        None => stem.replace('_', " "),
    }
}

/// The archives and the folders of maps in `top`, also where someone keeps them in folders of
/// their own.
fn places(top: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let inside = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
    for p in inside(top) {
        if is_archive(&p) {
            out.push(p);
        } else if p.is_dir() && !files::is_mod(&p) {
            // (the maps of a mod are found with it)
            let shelf = is_shelf(&p) || inside(&p).any(|q| is_archive(&q));
            if !shelf && is_map(&p) {
                out.push(p);
            } else if depth > 0 {
                places(&p, depth - 1, out);
            }
        }
    }
}

/// Every map among the mods and those they bring, by title.
pub fn all() -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    let folders = files::mod_folders().into_iter().chain(files::maps_of_mods(&crate::world::install_dir()));
    let mut found = Vec::new();
    folders.for_each(|d| places(&d, 2, &mut found));
    for place in found {
        let mut scenarios = inside(&place);
        // a second copy may lie among an author's spare files
        scenarios.sort_by_key(|s| s.to_lowercase().contains("warehouse/"));
        let Some(stem) = (if place.is_dir() { place.file_name() } else { place.file_stem() }).and_then(|n| n.to_str()) else { continue };
        for s in &scenarios {
            let short = scenario_of(s).unwrap_or_default();
            let id = format!("{PREFIX}{stem}/{short}");
            // the same map unpacked beside its archive, or in two folders, is there once
            if !out.iter().any(|m| m.id.eq_ignore_ascii_case(&id)) {
                let title = if scenarios.len() > 1 { format!("{} ({})", title_of(stem), short.replace('_', " ")) } else { title_of(stem) };
                out.push(Found { id, title, place: place.clone(), scenario: s.clone() });
            }
        }
    }
    out.sort_by_cached_key(|m| m.title.to_lowercase());
    out
}

/// Where unpacked maps are kept.
fn store() -> PathBuf {
    cache("UserMaps")
}

fn unix_cache(xdg: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    xdg.filter(|p| p.is_absolute()).or_else(|| home.map(|h| h.join(".cache")))
}

/// The folder for what is made of the player's archives and can be made again.
pub(crate) fn cache(what: &str) -> PathBuf {
    if let Some(dir) = crate::health::user_dir() {
        return dir.join("cache").join(what);
    }
    let of = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(dir) = of("SMR_CACHE_DIR") {
        return if what == "UserMaps" { dir } else { dir.join(what) };
    }
    let caches = if cfg!(windows) {
        of("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        of("HOME").map(|h| h.join("Library/Caches"))
    } else {
        unix_cache(of("XDG_CACHE_HOME"), of("HOME"))
    };
    caches.map_or_else(crate::health::documents, |c| c.join("railroads-re")).join(what)
}

/// Where a file of an archive goes under `top`; None for one the game has no use for, or whose
/// name would lead out of it.
fn target(top: &Path, name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let path = Path::new(&name);
    let kind = path.extension()?.to_str()?;
    let plain = |c: Component| matches!(c, Component::Normal(n) if n.to_str().is_some_and(|n| !n.contains([':', '\0', '<', '>', '|', '"', '?', '*']) && !n.ends_with(['.', ' '])));
    (KINDS.iter().any(|k| kind.eq_ignore_ascii_case(k)) && path.components().all(plain)).then(|| top.join(path))
}

/// Keep the English template and filename until the UI thread displays the worker's error.
#[derive(Debug)]
struct MapError(&'static str, String);

impl std::fmt::Display for MapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::lang::filled(self.0, &self.1))
    }
}

impl std::error::Error for MapError {}

/// Unpacks an archive into `top`; `done` goes from 0 to 1000.
fn unpack(archive: &Path, top: &Path, done: &AtomicU32) -> Result<()> {
    let mut reader = ArchiveReader::open(archive, Password::empty())?;
    let total: u64 = reader.archive().files.iter().map(|f| f.size).sum();
    ensure!(total <= LARGEST, MapError("{} is too large", archive.display().to_string()));
    let mut read = 0;
    let mut failed = None;
    reader.for_each_entries(|entry, data| {
        read += entry.size;
        let write = |data: &mut dyn std::io::Read| -> std::io::Result<()> {
            let Some(to) = target(top, &entry.name).filter(|_| !entry.is_directory) else {
                // one stream holds all files: it has to be read to come to the next
                return std::io::copy(data, &mut std::io::sink()).map(|_| ());
            };
            std::fs::create_dir_all(to.parent().unwrap_or(top))?;
            std::io::copy(data, &mut File::create(to)?).map(|_| ())
        };
        if let Err(e) = write(data) {
            failed = Some(anyhow!("{}: {e}", entry.name));
            return Ok(false);
        }
        done.store((read * 1000 / total.max(1)) as u32, Ordering::Relaxed);
        Ok(true)
    })?;
    failed.map_or(Ok(()), Err)
}

/// The folder with the files of an archive, unpacked now if they are not there.
fn unpacked(archive: &Path, done: &AtomicU32) -> Result<PathBuf> {
    let stem = archive.file_stem().and_then(|n| n.to_str()).context("archive without a name")?;
    let about = std::fs::metadata(archive).with_context(|| archive.display().to_string())?;
    // (a program that has been moved has the same maps)
    let from = format!("{}\n", about.len());
    let store = store();
    let top = store.join(stem);
    if std::fs::read_to_string(top.join(MARK)).is_ok_and(|m| m == from) {
        // written again: the maps played last are kept
        let _ = std::fs::write(top.join(MARK), from);
        return Ok(top);
    }
    let part = store.join(format!("{stem}.part"));
    for old in [&part, &top] {
        if old.exists() {
            std::fs::remove_dir_all(old).with_context(|| old.display().to_string())?;
        }
    }
    std::fs::create_dir_all(&part).with_context(|| part.display().to_string())?;
    let filled = unpack(archive, &part, done)
        .and_then(|_| Ok(std::fs::write(part.join(MARK), from)?))
        .and_then(|_| Ok(std::fs::rename(&part, &top)?));
    if let Err(e) = filled {
        let _ = std::fs::remove_dir_all(&part);
        return Err(e);
    }
    forget_old(&store);
    Ok(top)
}

/// Keeps the maps played last, and nothing that was left half unpacked days ago.
fn forget_old(store: &Path) {
    for e in std::fs::read_dir(store).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "part")) {
        let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if age.is_some_and(|a| a.as_secs() > 86_400) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let mut kept: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((std::fs::metadata(e.path().join(MARK)).ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in kept.into_iter().skip(KEPT) {
        let _ = std::fs::remove_dir_all(old);
    }
}

/// The path that stands for the install while the scenario `id` is played: the install itself for
/// one of the game's own. `done` goes from 0 to 1000 while a map is unpacked.
pub fn open(install: &Path, id: &str, done: &AtomicU32) -> Result<PathBuf> {
    if !id.starts_with(PREFIX) {
        return Ok(files::base(install));
    }
    let all = all();
    // another version of a map does for a saved game when its own is gone
    let same = |m: &&Found| m.id.rsplit('/').next() == id.rsplit('/').next();
    let map = all
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(id))
        .or_else(|| all.iter().find(same))
        .with_context(|| MapError("no map {} among the mods", id[PREFIX.len()..].into()))?;
    let top = if is_archive(&map.place) { unpacked(&map.place, done)? } else { map.place.clone() };
    let scenario = top.join(map.scenario.replace('\\', "/"));
    ensure!(scenario.is_file(), MapError("{} is missing", scenario.display().to_string()));
    Ok(Map::open(install, &top, &scenario))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the original game"]
    fn worker_errors_keep_the_map_name_and_use_the_ui_language() {
        let error = std::thread::spawn(|| anyhow::Error::new(MapError("no map {} among the mods", "World".into()))).join().unwrap();
        crate::lang::speak(&crate::world::install_dir(), "DEU");
        let _editor = crate::lang::editor();
        assert_eq!(format!("{error:#}"), "Die Karte World wurde in den Mods nicht gefunden.");
    }

    #[test]
    fn names_of_maps() {
        assert_eq!(scenario_of("CADIZ/UserMaps/RRT_Scenario_User_CADIZ.xml"), Some("CADIZ"));
        assert_eq!(scenario_of("a\\rrt_scenario_Four_Corners.XML"), Some("Four_Corners"));
        assert_eq!(scenario_of("CustomAssets/XML/_SCENARIOS_/Santa/RRT_Scenario_Santa.xml"), None);
        assert_eq!(scenario_of("RRT_Goods.xml"), None);
        assert_eq!(title_of("Emerald_Coast_v2_00"), "Emerald Coast 2.00");
        assert_eq!(title_of("Alaska_Very_Cold"), "Alaska Very Cold");
    }

    #[test]
    fn maps_may_lie_in_folders_of_their_own() {
        let top = std::env::temp_dir().join(format!("smr-places-{}", std::process::id()));
        let file = |name: &str| {
            let p = top.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        };
        for name in [
            "a.7z",
            "maps/b.7z",
            "maps/c/RRT_Scenario_User_C.xml",
            "d/e/RRT_Scenario_E.xml",
            "mod/CustomAssets/x.nif",
            "mod/UserMaps/f.7z",
            "big/CustomAssets/x.nif",
            "big/UserMaps/g/RRT_Scenario_User_G.xml",
            "big/UserMaps/h/RRT_Scenario_User_H.xml",
            "one/CustomAssets/x.nif",
            "one/UserMaps/i/RRT_Scenario_User_I.xml",
            "UserMaps/j/RRT_Scenario_User_J.xml",
            "UserMaps/k/RRT_Scenario_User_K.xml",
            "readme.txt",
        ] {
            file(name);
        }
        let mut all = Vec::new();
        places(&top, 2, &mut all);
        all.sort();
        assert_eq!(all, ["UserMaps/j", "UserMaps/k", "a.7z", "d", "maps/b.7z", "maps/c", "one"].map(|n| top.join(n)));
        // one with several maps is a mod, and they are found with it
        assert_eq!(["mod", "big", "one", "d"].map(|n| files::is_mod(&top.join(n))), [true, true, false, false]);
        all.clear();
        places(&top.join("big/UserMaps"), 2, &mut all);
        all.sort();
        std::fs::remove_dir_all(&top).unwrap();
        assert_eq!(all, ["g", "h"].map(|n| top.join("big/UserMaps").join(n)));
    }

    #[test]
    fn unix_cache_dir() {
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            assert_eq!(unix_cache(Some("/xdg/cache".into()), Some("/home/u".into())), Some("/xdg/cache".into()));
            assert_eq!(unix_cache(Some("relative".into()), Some("/home/u".into())), Some("/home/u/.cache".into()));
            assert_eq!(unix_cache(None, Some("/home/u".into())), Some("/home/u/.cache".into()));
        }
    }

    #[test]
    fn an_archive_stays_in_its_folder() {
        let top = Path::new("top");
        assert_eq!(target(top, "Map/Model\\horse.NIF"), Some(top.join("Map/Model/horse.NIF")));
        for bad in [
            "../horse.nif",
            "a/../../horse.nif",
            "/horse.nif",
            "C:/horse.nif",
            "C:horse.nif",
            "a/b:c.nif",
            "setup.exe",
            "readme",
            "a./x.nif",
        ] {
            assert_eq!(target(top, bad), None, "{bad}");
        }
    }
}
