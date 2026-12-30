//! Where the game's files are: the install, which nothing is written to, with folders laid over it:
//! the official patch 1.1, the mods beside the game and the player's own. Such a folder has
//! the tree of the install (`Assets`, `Resource`); `CustomAssets` in it stands for `Assets`, as in the
//! original, `Lists` holds what a mod adds to the game's common lists ([`lists`]) and `UserMaps` the
//! maps it brings ([`crate::maps`]).
//!
//! A player's map (`UserMaps` of the original) brings files of its own: [`Map`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// The patch in a folder of its own beside the game's `Assets`.
pub const PATCH: &str = "Patch";

/// Mods for every player of this copy, beside the game's `Assets`.
pub const PACKS: &str = "Packs";

/// What a mod adds to the common lists: files named as they are (`RRT_Trains.xml`, `Names_ENU.xml`,
/// `Audio3DScripts.xml`) with only what is new or changed. A whole list in `CustomAssets/XML` would
/// stand for the game's own and hide what other mods add.
const LISTS: &str = "Lists";

/// Not taken from the patch: it only strikes the fort, which no scenario has, off the table of
/// industries. That moves the others in it, and games begun before would find another map.
const NOT_FROM_PATCH: &str = "Assets/XML/RRT_Industries.xml";

/// `rel` under `root`, if it is there. The letter case does not matter, whatever the disk thinks of
/// it: the game asks for `Grass_Patch01.dds` and ships `Grass_patch01.dds`.
pub fn cased(root: &Path, rel: &str) -> Option<PathBuf> {
    let exact = root.join(rel);
    if exact.exists() {
        return Some(exact);
    }
    // there the disk has already looked
    if cfg!(windows) {
        return None;
    }
    listed(root, &rel.split(['/', '\\']).filter(|p| !p.is_empty()).collect::<Vec<_>>())
}

/// The same from the lists of the folders. Of names that differ in case only (`Assets` beside
/// `assets`) each is looked into, the one that is written the same first.
fn listed(at: &Path, parts: &[&str]) -> Option<PathBuf> {
    let Some((part, rest)) = parts.split_first() else { return Some(at.to_path_buf()) };
    let is = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(part));
    let mut same: Vec<PathBuf> = std::fs::read_dir(at).ok()?.flatten().map(|e| e.path()).filter(is).collect();
    same.sort_by_key(|p| (!p.ends_with(part), p.clone()));
    same.iter().find_map(|p| listed(p, rest))
}

/// The patch: `SMR_PATCH_DIR` (empty = do without), then the one beside the `Assets`.
pub fn patch(install: &Path) -> Option<PathBuf> {
    let found = |p: &PathBuf| p.is_absolute() && cased(p, "Assets").is_some_and(|a| a.is_dir());
    match std::env::var_os("SMR_PATCH_DIR") {
        Some(dir) => Some(PathBuf::from(dir)).filter(found),
        None => cased(install, PATCH).filter(found),
    }
}

/// A map made by a player: a scenario with files of its own (its lists, models, pictures, sounds),
/// each known by its bare name wherever it lies, as in the original. Once made known ([`Map::open`])
/// the path of its scenario file does wherever the install is asked for, and everything the game
/// reads comes from the map first.
#[derive(Debug)]
pub struct Map {
    /// The game it is played with.
    install: PathBuf,
    pub scenario: PathBuf,
    files: HashMap<String, PathBuf>,
}

static MAPS: RwLock<Vec<Arc<Map>>> = RwLock::new(Vec::new());

/// The map this path stands for, if it is not an install.
pub fn map(install: &Path) -> Option<Arc<Map>> {
    MAPS.read().unwrap().iter().find(|m| m.scenario == install).cloned()
}

/// The install itself, also where a player's map stands for it.
pub fn base(install: &Path) -> PathBuf {
    map(install).map_or(install.to_path_buf(), |m| m.install.clone())
}

/// The file's name alone, in small letters.
fn bare_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).trim().to_lowercase()
}

impl Map {
    /// Everything under `root` belongs to the map with this scenario file. Of files of one name
    /// that nearest to the scenario counts, one from a store for several maps (`Warehouse`) last.
    pub fn open(install: &Path, root: &Path, scenario: &Path) -> PathBuf {
        let home: Vec<_> = scenario.parent().into_iter().flat_map(Path::components).collect();
        let mut files: HashMap<String, ((bool, usize, usize), PathBuf)> = HashMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(dir) = folders.pop() {
            let shared = dir.components().zip(&home).take_while(|(a, b)| a == *b).count();
            let store = dir.components().any(|c| c.as_os_str().eq_ignore_ascii_case("warehouse"));
            let rank = (store, home.len() - shared, dir.components().count());
            let mut inside: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
            inside.sort();
            for p in inside {
                if p.is_dir() {
                    folders.push(p);
                } else if let Some(name) = p.file_name().and_then(|n| n.to_str())
                    && files.get(&bare_name(name)).is_none_or(|(r, _)| rank < *r)
                {
                    files.insert(bare_name(name), (rank, p));
                }
            }
        }
        let install = base(install);
        let files = files.into_iter().map(|(n, (_, p))| (n, p)).collect();
        let mut maps = MAPS.write().unwrap();
        maps.retain(|m| m.scenario != scenario);
        maps.push(Arc::new(Self { install, scenario: scenario.to_path_buf(), files }));
        scenario.to_path_buf()
    }

    /// Its own file of that name.
    pub fn file(&self, name: &str) -> Option<&Path> {
        self.files.get(&bare_name(name)).map(PathBuf::as_path)
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.files.iter().map(|(n, p)| (n.as_str(), p.as_path()))
    }
}

/// The install's own version of a file of the patch.
pub fn unpatched(install: &Path, path: PathBuf) -> PathBuf {
    let own = patch(install).and_then(|p| cased(install, path.strip_prefix(p).ok()?.to_str()?));
    own.unwrap_or(path)
}

/// Whether the install has the patch in it, as the copies sold today have: its table of industries is
/// without the fort.
#[cfg(test)]
pub fn patched_itself(install: &Path) -> bool {
    std::fs::read(install.join(NOT_FROM_PATCH)).is_ok_and(|b| !String::from_utf8_lossy(&b).contains("<szName>Fort<"))
}

/// Folders with mods: `SMR_MODS_DIR`, `mods` next to the program (or beside the bundle of macOS)
/// and `mods` where the saves are.
pub fn mod_folders() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    let beside = beside.into_iter().flat_map(|d| [d.join("mods"), d.join("../../../mods")]);
    std::env::var_os("SMR_MODS_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(beside)
        .chain([crate::health::documents().join("mods")])
        .filter(|d| d.is_dir())
        .collect()
}

/// Where the player's own mods and maps go: a folder beside the saves, made when it is asked for.
pub fn own_folder(documents: &Path) -> std::io::Result<PathBuf> {
    let dir = documents.join("mods");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The mods beside the game's `Assets`.
pub fn packs(install: &Path) -> Option<PathBuf> {
    cased(install, PACKS).filter(|p| p.is_absolute() && p.is_dir())
}

fn scripted(root: &Path) -> bool {
    root.join("Lua/mod.json").is_file() || root.join("Lua/ui.json").is_file()
}

/// The folders a mod is known by.
const PARTS: [&str; 4] = ["Assets", "CustomAssets", "Resource", LISTS];

/// What a mod is called that was unpacked straight into the folder with mods.
const LOOSE: &str = "Files in the mods folder";

/// So deep below a folder with mods their own folders may lie.
const DEPTH: u32 = 3;

/// The folders under `top` (itself, or at most `depth` below) that hold one of `parts`, by name.
fn holding(top: &Path, parts: &[&str], depth: u32, out: &mut Vec<PathBuf>) {
    let mut inside: Vec<PathBuf> =
        std::fs::read_dir(top).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    inside.sort();
    let is = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| parts.iter().any(|x| n.eq_ignore_ascii_case(x)));
    if depth < DEPTH && crate::maps::is_map(top) && !(inside.iter().any(is) && crate::maps::several(top)) {
        // a player's map changes only its own game (but a mod may bring several, unpacked too)
    } else if inside.iter().any(is) || scripted(top) {
        out.push(top.to_path_buf());
        if depth == DEPTH {
            // unpacked straight into the folder with mods: the other folders there are mods all the same
            inside.iter().filter(|p| !is(p)).for_each(|p| holding(p, parts, depth - 1, out));
        }
    } else if depth > 0 {
        inside.iter().for_each(|p| holding(p, parts, depth - 1, out));
    }
}

/// Is this folder a mod?
pub fn is_mod(folder: &Path) -> bool {
    let mut found = Vec::new();
    holding(folder, &PARTS, 0, &mut found);
    !found.is_empty()
}

/// A mod as the player sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    /// The folder with its `Assets`, `CustomAssets`, `Resource` or `Lists`.
    pub(crate) root: PathBuf,
    /// What [`leave_out`] knows it by: where it lies below the folder with mods.
    pub id: String,
    /// The first line of its `about.txt`, or its folder's name; and the rest of that file.
    pub title: String,
    pub about: String,
    /// It has an `off.txt`: the player is to ask for it. So are those that change how the game
    /// itself looks.
    pub waits: bool,
    /// Executable mods require their own explicit opt-in.
    pub scripted: bool,
}

/// A path from the folder with mods on.
fn below(top: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(top).ok().and_then(Path::to_str).filter(|id| !id.is_empty()).map(|id| id.replace('\\', "/"))
}

impl Mod {
    fn new(top: &Path, root: PathBuf) -> Self {
        let id = below(top, &root).unwrap_or(LOOSE.into());
        let said = |file: &str| root.ancestors().take_while(|d| *d != top).find_map(|d| std::fs::read_to_string(d.join(file)).ok());
        let text = said("about.txt").unwrap_or_default();
        let (title, about) = text.trim().split_once('\n').unwrap_or((text.trim(), ""));
        let title = if title.is_empty() { id.clone() } else { title.trim().to_string() };
        let scripted = scripted(&root);
        Self {
            title: if scripted { format!("[Lua] {title}") } else { title },
            scripted,
            about: about.split_whitespace().collect::<Vec<_>>().join(" "),
            id,
            waits: scripted || said("off.txt").is_some(),
            root,
        }
    }

    /// What it adds to the common list of that name.
    pub fn list(&self, name: &str) -> Option<PathBuf> {
        cased(&self.root, &format!("{LISTS}/{name}")).filter(|p| p.is_file())
    }
}

/// Every mod there is, in use or not: the player's own, then those beside the game's `Assets`.
pub fn mods(install: &Path) -> Vec<Mod> {
    if !with_mods() {
        return Vec::new();
    }
    let install = base(install);
    let mut all: Vec<Mod> = Vec::new();
    for top in mod_folders().into_iter().chain(packs(&install)) {
        let mut found = Vec::new();
        holding(&top, &PARTS, DEPTH, &mut found);
        // (an installer counts as soon as it is unpacked, under its own name)
        let unpacked = |p: PathBuf| Some(Mod { id: below(&top, &p)?, ..Mod::new(&top, crate::installers::unpacked(&p)?) });
        let installed = crate::installers::all(&top).into_iter().filter_map(unpacked);
        for m in found.into_iter().map(|root| Mod::new(&top, root)).chain(installed) {
            // of two copies the player's own counts
            if !all.iter().any(|o| o.id == m.id) {
                all.push(m);
            }
        }
    }
    all
}

/// What is laid over the install, the strongest first: the mods in use, then the patch.
#[derive(Debug)]
struct Laid {
    install: PathBuf,
    all: Vec<PathBuf>,
    mods: usize,
}

/// The mods switched off, and what is laid without them, once somebody has asked.
static LAID: RwLock<(Vec<String>, Option<Arc<Laid>>)> = RwLock::new((Vec::new(), None));

/// The game does without these mods from now on; true when it has others in use than before, also
/// because one was put into its folder since. What has been read already stays as it is.
pub fn leave_out(off: &[String]) -> bool {
    let mut now = LAID.write().unwrap();
    let new = now.0 != off || now.1.as_ref().is_some_and(|l| l.all[..l.mods] != in_use(&l.install, off));
    if new {
        *now = (off.to_vec(), None);
    }
    new
}

fn in_use(install: &Path, off: &[String]) -> Vec<PathBuf> {
    mods(install).into_iter().filter(|m| !off.contains(&m.id)).map(|m| m.root).collect()
}

fn laid(install: &Path) -> Arc<Laid> {
    let (off, known) = LAID.read().unwrap().clone();
    if let Some(known) = known.filter(|_| !cfg!(test)) {
        return known;
    }
    let mut all = in_use(install, &off);
    let mods = all.len();
    all.extend(patch(install));
    let laid = Arc::new(Laid { install: install.to_path_buf(), all, mods });
    LAID.write().unwrap().1 = Some(laid.clone());
    laid
}

/// What the mods in use add to the common list of that name, the weakest first.
pub fn lists(install: &Path, name: &str) -> Vec<PathBuf> {
    if bare() {
        return Vec::new();
    }
    let laid = laid(&base(install));
    laid.all[..laid.mods].iter().rev().filter_map(|root| cased(root, &format!("{LISTS}/{name}"))).filter(|p| p.is_file()).collect()
}

/// The folders with maps of the mods in use.
pub fn maps_of_mods(install: &Path) -> Vec<PathBuf> {
    let laid = laid(&base(install));
    laid.all[..laid.mods].iter().filter_map(|root| cased(root, "UserMaps")).filter(|p| p.is_dir()).collect()
}

#[cfg(not(test))]
fn with_mods() -> bool {
    true
}

#[cfg(not(test))]
fn bare() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static BARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WITH_MODS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests ask for the mods ([`Modded`]): what was measured on the original knows nothing of them.
#[cfg(test)]
fn with_mods() -> bool {
    WITH_MODS.get()
}

/// While it lives this thread's game has its mods, at first all of them; one test at a time.
#[cfg(test)]
pub struct Modded(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Modded {
    pub fn game() -> Self {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        WITH_MODS.set(true);
        Self(one)
    }
}

#[cfg(test)]
impl Drop for Modded {
    fn drop(&mut self) {
        leave_out(&[]);
        WITH_MODS.set(false);
    }
}

#[cfg(test)]
fn bare() -> bool {
    BARE.get()
}

/// While it lives this thread reads the install alone: what was measured on version 1.0.
#[cfg(test)]
pub struct First;

#[cfg(test)]
impl First {
    pub fn version() -> Self {
        BARE.set(true);
        Self
    }
}

#[cfg(test)]
impl Drop for First {
    fn drop(&mut self) {
        BARE.set(false);
    }
}

/// Where `path` may be in the game, each a folder and the way from it, the strongest first; the
/// install last.
fn places(install: &Path, path: &str) -> Vec<(PathBuf, String)> {
    let mut all = Vec::new();
    if !bare() {
        let laid = laid(install);
        let over = if path == NOT_FROM_PATCH { laid.mods } else { laid.all.len() };
        for root in &laid.all[..over] {
            all.extend(path.strip_prefix("Assets").map(|rest| (root.clone(), format!("CustomAssets{rest}"))));
            all.push((root.clone(), path.to_string()));
        }
    }
    all.push((install.to_path_buf(), path.to_string()));
    all
}

/// The file the game means by a path from the root of the install.
pub fn file(install: &Path, path: &str) -> PathBuf {
    let map = map(install);
    if let Some(own) = map.as_ref().and_then(|m| m.file(path)) {
        return own.to_path_buf();
    }
    let install = map.as_ref().map_or(install, |m| m.install.as_path());
    places(install, path).iter().find_map(|(root, rel)| cased(root, rel)).unwrap_or_else(|| install.join(path))
}

/// A folder of the game with all that is laid over it, the strongest first. On a player's map its
/// files are found through it too.
#[derive(Clone, Debug)]
pub struct Folder {
    all: Vec<PathBuf>,
    map: Option<Arc<Map>>,
}

impl Folder {
    pub fn new(install: &Path, path: &str) -> Self {
        let map = map(install);
        let install = map.as_ref().map_or(install, |m| m.install.as_path());
        let all = places(install, path).iter().filter_map(|(root, rel)| cased(root, rel)).filter(|p| p.is_dir()).collect();
        Self { all, map: map.clone() }
    }

    pub fn all(&self) -> &[PathBuf] {
        &self.all
    }

    pub fn exists(&self) -> bool {
        !self.all.is_empty()
    }

    /// The file of that name.
    pub fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        let name = name.as_ref();
        if let Some(own) = self.map.as_ref().and_then(|m| m.file(name.to_str()?)) {
            return own.to_path_buf();
        }
        let there = |d: &PathBuf| name.to_str().and_then(|n| cased(d, n));
        self.all.iter().find_map(there).or_else(|| self.all.last().map(|d| d.join(name))).unwrap_or_default()
    }

    /// Everything in it but what a map brings, a name that is there more than once from the
    /// strongest only.
    pub fn list(&self) -> Vec<PathBuf> {
        let mut seen = std::collections::HashSet::new();
        let inside = |d: &PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
        self.all.iter().flat_map(inside).filter(|p| seen.insert(p.file_name().map(|n| n.to_ascii_lowercase()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letter_case_of_names_does_not_matter() {
        let _alone = First::version();
        let top = std::env::temp_dir().join(format!("smr-case-{}", std::process::id()));
        std::fs::create_dir_all(top.join("Assets/Terrain")).unwrap();
        std::fs::write(top.join("Assets/Terrain/Grass_patch01.dds"), "").unwrap();
        let there = Some(top.join("Assets/Terrain/Grass_patch01.dds"));
        assert_eq!(listed(&top, &["assets", "TERRAIN", "Grass_Patch01.dds"]), there);
        assert_eq!(listed(&top, &["Assets", "Terrain", "Grass_patch02.dds"]), None);
        for asked in ["Assets/Terrain/Grass_patch01.dds", "Assets/Terrain/Grass_Patch01.dds", "assets/terrain/grass_patch01.DDS"] {
            assert!(cased(&top, asked).is_some_and(|p| p.is_file()), "{asked}");
            assert!(file(&top, asked).is_file(), "{asked}");
        }
        assert!(Folder::new(&top, "Assets/terrain").join("GRASS_patch01.dds").is_file());
        assert_eq!(cased(&top, "Assets/Grass_patch01.dds"), None);
        std::fs::remove_dir_all(&top).unwrap();
    }

    // Only where the disk tells the case apart can both be there.
    #[test]
    #[cfg(target_os = "linux")]
    fn of_two_folders_with_one_name_both_are_looked_into() {
        let top = std::env::temp_dir().join(format!("smr-twins-{}", std::process::id()));
        for f in ["Assets/XML/a.xml", "assets/xml/b.xml", "assets/xml/A.xml"] {
            std::fs::create_dir_all(top.join(f).parent().unwrap()).unwrap();
            std::fs::write(top.join(f), "").unwrap();
        }
        assert_eq!(cased(&top, "Assets/XML/B.xml"), Some(top.join("assets/xml/b.xml")));
        assert_eq!(cased(&top, "Assets/XML/A.XML"), Some(top.join("Assets/XML/a.xml")));
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn mods_are_found_below_their_folder() {
        let top = std::env::temp_dir().join(format!("smr-mods-{}", std::process::id()));
        for d in ["b/deep/er/CustomAssets/XML", "a/Assets", "c/readme", "d/1/2/3/4/Assets"] {
            std::fs::create_dir_all(top.join(d)).unwrap();
        }
        let mut found = Vec::new();
        holding(&top, &["Assets", "CustomAssets"], 3, &mut found);
        assert_eq!(found, [top.join("a"), top.join("b/deep/er")]);
        // one unpacked straight into the folder does not hide the others, and has a name
        std::fs::create_dir_all(top.join("CustomAssets/a/Assets")).unwrap();
        found.clear();
        holding(&top, &["Assets", "CustomAssets"], 3, &mut found);
        assert_eq!(found, [top.clone(), top.join("a"), top.join("b/deep/er")]);
        assert_eq!(Mod::new(&top, top.clone()).title, LOOSE);
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn the_players_folder_is_made_once_asked_for() {
        let home = std::env::temp_dir().join(format!("smr-own-{}", std::process::id()));
        let dir = own_folder(&home).unwrap();
        assert!(dir.is_dir() && dir == home.join("mods"));
        // it is there now, and what lies in it stays
        std::fs::create_dir_all(dir.join("Trains/Assets")).unwrap();
        assert_eq!(own_folder(&home).unwrap(), dir);
        assert!(is_mod(&dir.join("Trains")));
        // a file in its place is no folder
        std::fs::remove_dir_all(&home).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("mods"), "").unwrap();
        assert!(own_folder(&home).is_err());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_mod_says_what_it_is() {
        let top = std::env::temp_dir().join(format!("smr-about-{}", std::process::id()));
        std::fs::create_dir_all(top.join("Trains/files/CustomAssets")).unwrap();
        std::fs::create_dir_all(top.join("Plain/Lists")).unwrap();
        std::fs::write(top.join("Trains/about.txt"), "More Trains\r\nForty of them,\r\nby many hands.\r\n").unwrap();
        let trains = Mod::new(&top, top.join("Trains/files"));
        assert_eq!(
            (trains.id.as_str(), trains.title.as_str(), trains.about.as_str()),
            ("Trains/files", "More Trains", "Forty of them, by many hands.")
        );
        std::fs::write(top.join("Trains/off.txt"), "").unwrap();
        assert!(!trains.waits && Mod::new(&top, top.join("Trains/files")).waits);
        let plain = Mod::new(&top, top.join("Plain"));
        assert_eq!((plain.id.as_str(), plain.title.as_str(), plain.about.as_str()), ("Plain", "Plain", ""));
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_map_brings_its_own_files() {
        let top = std::env::temp_dir().join(format!("smr-map-{}", std::process::id()));
        for (f, text) in [
            ("UserMaps/One/RRT_Scenario_User_One.xml", ""),
            ("UserMaps/One/RRT_Goods.xml", "one"),
            ("UserMaps/Two/RRT_Goods.xml", "two"),
            ("UserMaps/Two/Horse.NIF", "two"),
            ("UserMaps/Warehouse/horse.nif", "store"),
            ("UserMaps/Warehouse/cow.nif", "store"),
        ] {
            std::fs::create_dir_all(top.join(f).parent().unwrap()).unwrap();
            std::fs::write(top.join(f), text).unwrap();
        }
        let game = Path::new("no such game");
        let at = Map::open(game, &top, &top.join("UserMaps/One/RRT_Scenario_User_One.xml"));
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
        assert_eq!(read(file(&at, "Assets/XML/RRT_Goods.xml")), "one", "the nearest");
        assert_eq!(read(Folder::new(&at, "Assets").join("horse.nif")), "two", "the store last");
        assert_eq!(read(file(&at, "cow.nif")), "store");
        assert_eq!(file(&at, "Assets/XML/RRT_Eras.xml"), game.join("Assets/XML/RRT_Eras.xml"), "the rest from the game");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    #[ignore = "needs the original game"]
    fn the_patch_stands_before_the_install() {
        let install = crate::world::install_dir();
        let Some(patch) = patch(&install) else { return };
        assert_eq!(file(&install, "Assets/XML/RRT_Difficulty.xml"), patch.join("Assets/XML/RRT_Difficulty.xml"));
        assert_eq!(file(&install, "Assets/XML/RRT_Goods.xml"), install.join("Assets/XML/RRT_Goods.xml"));
        let xml = Folder::new(&install, "Assets/XML");
        assert_eq!(xml.join("RRT_Patents.xml"), patch.join("Assets/XML/RRT_Patents.xml"));
        assert_eq!(xml.join("RRT_Eras.xml"), install.join("Assets/XML/RRT_Eras.xml"));
        assert_eq!(file(&install, NOT_FROM_PATCH), install.join(NOT_FROM_PATCH));
        assert_eq!(xml.list().iter().filter(|p| p.ends_with("RRT_Cities.xml")).count(), 1);
    }
}
