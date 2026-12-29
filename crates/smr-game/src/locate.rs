//! Where the player's own copy of the original is. In order: the folder the player named
//! (`--game-dir`, `SMR_GAME_DIR`), the one chosen on the first screen, `data` beside the program,
//! and the places that Steam, GOG and the disc version install to. Only known places are looked at,
//! and nothing is ever written to them.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Why a folder cannot be used.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Nothing is there (any more).
    Gone,
    /// The system does not let us read it.
    Closed,
    /// The downloaded installer or the disc, not an installed game.
    Installer,
    /// Another folder: these parts of the game are not in it.
    Other(Vec<&'static str>),
    /// The game, but not all of it: these files are missing.
    Incomplete(Vec<&'static str>),
    /// All of it, but these files hold something else than they should.
    Damaged(Vec<&'static str>),
}

/// No copy to play with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lost {
    /// The player named the folder for this start: no other copy is taken instead.
    pub told: bool,
    /// The folder that was named or chosen, and what is wrong with it.
    pub tried: Option<(PathBuf, Fault)>,
}

impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Some((dir, fault)) = &self.tried else {
            return write!(f, "The usual folders of the Steam, GOG and disc versions were searched. The game was not found.");
        };
        let dir = dir.display();
        let listed = |parts: &[&str]| {
            let more = if parts.len() > 5 { format!(" and {} more", parts.len() - 5) } else { String::new() };
            format!("{}{more}", parts[..parts.len().min(5)].join(", "))
        };
        match fault {
            Fault::Gone => write!(f, "The folder is not there:\n{dir}\nIf it is on another disk, connect the disk and search again."),
            Fault::Closed => write!(f, "The system does not allow reading this folder:\n{dir}"),
            Fault::Installer => write!(f, "This is the installer, not the installed game:\n{dir}\nRun it first, then search again."),
            Fault::Other(parts) => write!(f, "This is not the folder of the game:\n{dir}\nNot found in it: {}.", listed(parts)),
            Fault::Incomplete(parts) => write!(
                f,
                "The game in this folder is not complete:\n{dir}\nMissing: {}.\nSteam and GOG Galaxy can verify and repair the files; from the disc, install it again.",
                listed(parts)
            ),
            Fault::Damaged(parts) => write!(
                f,
                "Some files of the game in this folder cannot be read:\n{dir}\nNot as expected: {}.\nSteam and GOG Galaxy can verify and repair the files; from the disc, install it again. If that does not help, please report which edition you have.",
                listed(parts)
            ),
        }
    }
}

/// What makes a folder that of the game (`true`: a folder).
const IDENTITY: [(&str, bool); 3] = [("Assets", true), ("Assets/XML", true), ("Resource", true)];

/// What it cannot start without.
const NEEDED: [(&str, bool); 9] = [
    ("Assets/XML/RRT_Goods.xml", false),
    ("Assets/XML/RRT_Trains.xml", false),
    ("Assets/XML/RRT_Industries.xml", false),
    ("Assets/XML/_SCENARIOS_", true),
    ("Assets/Localization", true),
    ("Assets/Interface0.FPK", false),
    ("Assets/Trains0.FPK", false),
    ("Assets/Industries0.FPK", false),
    ("Resource/Themes", true),
];

/// The same for the Mac version, which has folders instead of the archives.
const NEEDED_MAC: [(&str, bool); 9] = [
    ("Assets/XML/RRT_Goods.xml", false),
    ("Assets/XML/RRT_Trains.xml", false),
    ("Assets/XML/RRT_Industries.xml", false),
    ("Assets/XML/_SCENARIOS_", true),
    ("Assets/Localization", true),
    ("Assets/Interface", true),
    ("Assets/Trains", true),
    ("Assets/Industries", true),
    ("Resource/Themes", true),
];

/// Only the Mac version has its last update as a folder.
const MAC_UPDATE: &str = "Assets/Update_1_1_0_0";
/// Its files are here, beside the program.
const MAC_DATA: &str = "SMRailroadsData";

/// How every archive of the game starts.
const ARCHIVE: &[u8; 9] = b"\x04\0\0\0FPK_\0";

/// Folder names of the original: the disc version's has the exclamation mark.
const NAMES: [&str; 2] = ["Sid Meier's Railroads", "Sid Meier's Railroads!"];
const STEAM_APP: &str = "7600";
/// Of the Windows files, for those who fetch them with Steam's own console.
const STEAM_DEPOT: &str = "app_7600/depot_7601";

static FOUND: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder of the original game. Looked for once; after a failure the next call looks again.
pub fn game_dir() -> Result<PathBuf, Lost> {
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if found.is_none() {
        *found = Some(look()?);
    }
    Ok(found.clone().unwrap_or_default())
}

/// The folder in use, if one was found. Never waits, so that a crash can be described with it.
pub fn known() -> Option<PathBuf> {
    FOUND.try_lock().ok()?.clone()
}

/// Play with the copy the player points at, now and at later starts.
pub fn choose(picked: &Path) -> Result<PathBuf, Fault> {
    let dir = game_in(picked)?;
    *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.clone());
    if let (Some(note), Some(text)) = (note(), dir.to_str()) {
        let kept = note.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&note, text));
        if let Err(e) = kept {
            eprintln!("the choice of the folder is not kept: {e}");
        }
    }
    Ok(dir)
}

/// The files of the Mac version. (Its small letters are found only where the disk ignores the case.)
pub fn mac_version(dir: &Path) -> bool {
    below(dir, MAC_UPDATE).is_some_and(|p| p.is_dir())
}

/// Version of the original's files: the patches add archives.
pub fn version(dir: &Path) -> &'static str {
    let has = |name: &str| below(dir, name).is_some();
    if has("Assets/Update_1_1_0_00.FPK") || mac_version(dir) {
        "1.1"
    } else if has("Assets/Update_1_0_1_00.FPK") {
        "1.01"
    } else {
        "1.0"
    }
}

#[cfg(target_os = "ios")]
pub fn ipad_data() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("iPad application sandbox")).join("Documents").join(MAC_DATA)
}

#[cfg(target_os = "ios")]
pub fn valid_import(path: &Path) -> bool {
    check(path).is_ok()
}

fn look() -> Result<PathBuf, Lost> {
    #[cfg(target_os = "ios")]
    {
        let dir = ipad_data();
        return check(&dir).map(|()| dir.clone()).map_err(|fault| Lost { told: true, tried: Some((dir, fault)) });
    }
    #[cfg(not(target_os = "ios"))]
    desktop_look()
}

#[cfg_attr(target_os = "ios", allow(dead_code))]
fn desktop_look() -> Result<PathBuf, Lost> {
    let args: Vec<_> = std::env::args_os().collect();
    let asked = args.iter().position(|a| a == "--game-dir").map(|i| args.get(i + 1).cloned().unwrap_or_default());
    let named = asked.or_else(|| std::env::var_os("SMR_GAME_DIR").filter(|d| !d.is_empty()));
    if let Some(dir) = named.map(PathBuf::from) {
        return game_in(&dir).map_err(|fault| Lost { told: true, tried: Some((dir, fault)) });
    }
    let mut lost = Lost::default();
    if let Some(dir) = note().and_then(|n| std::fs::read_to_string(n).ok()).map(|text| PathBuf::from(text.trim())) {
        match game_in(&dir) {
            Ok(dir) => return Ok(dir),
            Err(fault) => lost.tried = Some((dir, fault)),
        }
    }
    let beside = beside().into_iter().find(|d| missing(d, &IDENTITY).is_empty());
    if let Some(dir) = beside {
        return Ok(dir);
    }
    let mut good = Vec::new();
    for dir in places() {
        match check(&dir) {
            Ok(()) => good.push(dir),
            // a copy is there, but not a whole one: better told than "not found"
            Err(fault @ (Fault::Incomplete(_) | Fault::Damaged(_))) if lost.tried.is_none() => lost.tried = Some((dir, fault)),
            Err(_) => {}
        }
    }
    newest(good).ok_or(lost)
}

/// `data` next to the program; in the bundle of a Mac also in its resources and beside it.
fn beside() -> Vec<PathBuf> {
    let program = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    program.into_iter().flat_map(|d| [d.join("data"), d.join("../Resources/data"), d.join("../../../data")]).collect()
}

/// Where the choice is kept. Not with the saved games: that folder may be shared between computers,
/// and the path is of this one.
fn note() -> Option<PathBuf> {
    let at = |var: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from);
    let settings = if cfg!(windows) {
        at("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        at("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        at("XDG_CONFIG_HOME").or_else(|| at("HOME").map(|h| h.join(".config")))
    };
    settings.map(|d| d.join("railroads-re/game-dir.txt"))
}

/// Of several copies the newest version, then the first.
fn newest(copies: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let mut best: Option<PathBuf> = None;
    for dir in copies {
        if best.as_ref().is_none_or(|b| version(&dir) > version(b)) {
            best = Some(dir);
        }
    }
    best
}

/// `rel` under `root`; the letter case does not matter, whatever the disk thinks of it.
pub(crate) fn below(root: &Path, rel: &str) -> Option<PathBuf> {
    rel.split('/').try_fold(root.to_path_buf(), |at, part| {
        let exact = at.join(part);
        if exact.exists() || cfg!(windows) {
            return exact.exists().then_some(exact);
        }
        let same = |e: &std::fs::DirEntry| e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(part));
        std::fs::read_dir(&at).ok()?.flatten().find(same).map(|e| e.path())
    })
}

fn missing(root: &Path, parts: &[(&'static str, bool)]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for &(rel, folder) in parts {
        // a missing folder stands for all that should be in it
        let said = out.iter().any(|m| rel.strip_prefix(m).is_some_and(|rest| rest.starts_with('/')));
        if !said && !below(root, rel).is_some_and(|p| p.is_dir() == folder) {
            out.push(rel);
        }
    }
    out
}

/// Is `dir` itself the folder of the game?
fn check(dir: &Path) -> Result<(), Fault> {
    let gone = missing(dir, &IDENTITY);
    if !gone.is_empty() {
        return Err(Fault::Other(gone));
    }
    let needed = if mac_version(dir) { NEEDED_MAC } else { NEEDED };
    let gone = missing(dir, &needed);
    if !gone.is_empty() {
        return Err(Fault::Incomplete(gone));
    }
    let odd: Vec<_> = needed.iter().filter(|n| !n.1 && !as_expected(dir, n.0)).map(|n| n.0).collect();
    if odd.is_empty() { Ok(()) } else { Err(Fault::Damaged(odd)) }
}

/// Does the file start as an archive of the game, or as XML?
fn as_expected(root: &Path, rel: &str) -> bool {
    use std::io::Read;
    let mut start = Vec::new();
    let read = below(root, rel).and_then(|p| std::fs::File::open(p).ok()).map(|f| f.take(64).read_to_end(&mut start));
    matches!(read, Some(Ok(_))) && if rel.ends_with(".FPK") { start.starts_with(ARCHIVE) } else { start.contains(&b'<') }
}

/// The game's folder for whatever the player pointed at: it, a file or folder in it, or a folder
/// up to two levels above it.
fn game_in(picked: &Path) -> Result<PathBuf, Fault> {
    let picked = &std::path::absolute(picked).map_err(|_| Fault::Gone)?;
    let refused = |e: &std::io::Error| e.kind() == std::io::ErrorKind::PermissionDenied;
    let about = std::fs::metadata(picked).map_err(|e| if refused(&e) { Fault::Closed } else { Fault::Gone })?;
    let mut top = picked.as_path();
    if about.is_file() {
        let name = picked.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("setup") && name.ends_with(".exe") {
            return Err(Fault::Installer);
        }
        top = picked.parent().unwrap_or(picked);
    }
    if std::fs::read_dir(top).is_err_and(|e| refused(&e)) {
        return Err(Fault::Closed);
    }
    let mut fault = None;
    for dir in top.ancestors().take(4).flat_map(|d| [d.to_path_buf(), d.join(MAC_DATA)]) {
        match check(&dir) {
            Ok(()) => return Ok(dir),
            Err(found @ (Fault::Incomplete(_) | Fault::Damaged(_))) => fault = fault.or(Some(found)),
            Err(_) => {}
        }
    }
    // below it, but never through a whole disk
    let (levels, mut left) = (if top.parent().is_none() { 1 } else { 2 }, 500);
    let mut level = vec![top.to_path_buf()];
    for _ in 0..levels {
        let (mut good, mut next) = (Vec::new(), Vec::new());
        for entry in level.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
            let dir = entry.path();
            if left == 0 || !dir.is_dir() {
                continue;
            }
            left -= 1;
            match check(&dir) {
                Ok(()) => good.push(dir),
                Err(found @ (Fault::Incomplete(_) | Fault::Damaged(_))) => fault = fault.or(Some(found)),
                Err(_) => next.push(dir),
            }
        }
        good.sort();
        if let Some(dir) = newest(good) {
            return Ok(dir);
        }
        level = next;
    }
    let disc = ["setup.exe", "data1.cab"].iter().all(|f| below(top, f).is_some());
    Err(fault.unwrap_or_else(|| if disc { Fault::Installer } else { Fault::Other(missing(top, &IDENTITY)) }))
}

/// The values in Valve's text files (`libraryfolders.vdf`, `appmanifest_*.acf`) whose key is `wanted`.
fn vdf(text: &str, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let (mut out, mut key) = (Vec::new(), None::<String>);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut word = String::new();
                while let Some(c) = chars.next().filter(|&c| c != '"') {
                    word.extend(if c == '\\' { chars.next() } else { Some(c) });
                }
                match key.take() {
                    None => key = Some(word),
                    Some(k) if wanted(&k) => out.push(word),
                    Some(_) => {}
                }
            }
            // `"0" {` opens a block: that was no key with a value
            '{' | '}' => key = None,
            _ => {}
        }
    }
    out
}

/// Where a Steam installation may hold the game: in each of its libraries, which may be on other disks.
fn steam(root: &Path) -> Vec<PathBuf> {
    let text = |p: PathBuf| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut libraries = vec![root.to_path_buf()];
    for list in ["steamapps/libraryfolders.vdf", "config/libraryfolders.vdf"] {
        // "path" "D:\\Games"; before 2021 "1" "D:\\Games". Pairs of numbers in it are no paths
        let found = vdf(&text(root.join(list)), |k| k.eq_ignore_ascii_case("path") || k.parse::<u32>().is_ok());
        libraries.extend(found.into_iter().map(PathBuf::from).filter(|p| p.is_absolute()));
    }
    let mut out = Vec::new();
    for apps in libraries.iter().filter_map(|l| below(l, "steamapps")) {
        let named = vdf(&text(apps.join(format!("appmanifest_{STEAM_APP}.acf"))), |k| k == "installdir");
        let folders = named.iter().map(String::as_str).chain(NAMES).map(|name| apps.join("common").join(name));
        out.extend(folders.flat_map(|dir| [dir.clone(), dir.join(MAC_DATA)]));
    }
    let fetched = ["steamapps/content", "ubuntu12_32/steamapps/content", "Steam.AppBundle/Steam/Contents/MacOS/steamapps/content"];
    out.extend(fetched.iter().map(|at| root.join(at).join(STEAM_DEPOT)));
    out
}

/// The places the original installs to.
#[cfg(windows)]
fn places() -> Vec<PathBuf> {
    use registry::{MACHINE, USER, text};
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut out = Vec::new();
    let mut roots: Vec<PathBuf> = [text(USER, r"Software\Valve\Steam", "SteamPath"), text(MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath")]
        .into_iter()
        .flatten()
        .collect();
    let programs: Vec<PathBuf> = ["ProgramFiles(x86)", "ProgramFiles"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    roots.extend(programs.iter().map(|p| p.join("Steam")));
    roots.iter().for_each(|r| out.extend(steam(r)));
    let known = [
        (format!(r"{UNINSTALL}\Steam App {STEAM_APP}"), "InstallLocation"),
        (r"SOFTWARE\GOG.com\Games\1445250539".into(), "path"),
        (r"SOFTWARE\Firaxis Games\Sid Meier's Railroads!".into(), "INSTALLDIR"),
        (format!(r"{UNINSTALL}\{{EE3FBD3C-782E-4A90-9507-0ECFE1FECCE4}}"), "InstallLocation"),
    ];
    out.extend(known.iter().flat_map(|(key, value)| [MACHINE, USER].map(|top| text(top, key, value))).flatten());
    for name in NAMES {
        out.extend(programs.iter().flat_map(|p| [p.join("2K Games/Firaxis Games").join(name), p.join("GOG Galaxy/Games").join(name)]));
        out.push(Path::new("C:/GOG Games").join(name));
    }
    out
}

#[cfg(not(windows))]
fn places() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    // not Documents, Downloads or other disks: a Mac would ask the player for leave
    let (steams, own): (&[&str], &str) = if cfg!(target_os = "macos") {
        (&["Library/Application Support/Steam"], "Library/Application Support/railroads-re/data")
    } else {
        (
            &[
                ".local/share/Steam",
                ".steam/steam",
                "snap/steam/common/.local/share/Steam",
                ".var/app/com.valvesoftware.Steam/.local/share/Steam",
            ],
            ".local/share/railroads-re/data",
        )
    };
    let mut out: Vec<PathBuf> = steams.iter().flat_map(|s| steam(&home.join(s))).collect();
    out.push(home.join(own));
    for name in NAMES {
        let wine = home.join(".wine/drive_c");
        out.extend([
            home.join("Games/Heroic").join(name),
            wine.join("GOG Games").join(name),
            wine.join("Program Files (x86)/2K Games/Firaxis Games").join(name),
        ]);
    }
    out
}

#[cfg(windows)]
mod registry {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;

    pub const MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    pub const USER: isize = 0x8000_0001_u32 as i32 as isize;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(top: isize, key: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut u16, bytes: *mut u32)
        -> i32;
    }

    /// The folder a value names, in the registry of 32-bit programs or that of 64-bit ones.
    pub fn text(top: isize, key: &str, value: &str) -> Option<PathBuf> {
        const TEXT: u32 = 0x2;
        const VIEWS: [u32; 2] = [0x2_0000, 0x1_0000];
        let wide = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain([0]).collect::<Vec<u16>>();
        let (key, value) = (wide(key), wide(value));
        VIEWS.iter().find_map(|view| {
            let mut room = [0u16; 1024];
            let mut bytes = size_of_val(&room) as u32;
            // SAFETY: both names end with a zero, and `bytes` is the size of `room`
            let error = unsafe {
                RegGetValueW(top, key.as_ptr(), value.as_ptr(), TEXT | view, std::ptr::null_mut(), room.as_mut_ptr(), &mut bytes)
            };
            let end = room.iter().position(|&c| c == 0)?;
            (error == 0 && end > 0).then(|| std::ffi::OsString::from_wide(&room[..end]).into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Disk(PathBuf);

    impl Disk {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("smr-locate-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        /// A copy of the game with nothing but the beginnings of its files.
        fn game(&self, at: &str) -> PathBuf {
            for (rel, folder) in IDENTITY.iter().chain(&NEEDED) {
                let rel = format!("{at}/{rel}");
                if *folder {
                    std::fs::create_dir_all(self.0.join(rel)).unwrap();
                } else {
                    self.file(&rel, if rel.ends_with(".FPK") { std::str::from_utf8(ARCHIVE).unwrap() } else { "<x/>" });
                }
            }
            self.0.join(at)
        }
    }

    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_player_may_point_near_the_game() {
        let disk = Disk::new("near");
        let game = disk.game("2K Games/Firaxis Games/Sid Meier's Railroads!");
        disk.file("2K Games/Firaxis Games/Sid Meier's Railroads!/RailRoads.exe", "");
        for picked in [
            game.clone(),
            game.join("Assets"),
            game.join("Assets/XML"),
            game.join("RailRoads.exe"),
            disk.0.join("2K Games/Firaxis Games"),
            disk.0.join("2K Games"),
        ] {
            assert_eq!(game_in(&picked), Ok(game.clone()), "{picked:?}");
        }
    }

    /// The Mac version: unpacked, and beside its program.
    #[test]
    fn the_mac_version_is_found() {
        let disk = Disk::new("mac");
        let at = "Steam/steamapps/common/Sid Meier's Railroads";
        for (rel, folder) in IDENTITY.iter().chain(&NEEDED_MAC) {
            let rel = format!("{at}/{MAC_DATA}/{}", rel.to_lowercase());
            if *folder {
                std::fs::create_dir_all(disk.0.join(rel)).unwrap();
            } else {
                disk.file(&rel, "<x/>");
            }
        }
        let (top, game) = (disk.0.join(at), disk.0.join(at).join(MAC_DATA));
        assert_eq!(game_in(&game), Err(Fault::Incomplete(NEEDED[5..8].iter().map(|n| n.0).collect())));
        std::fs::create_dir_all(game.join("assets/update_1_1_0_0")).unwrap();
        std::fs::create_dir_all(top.join("Sid Meiers Railroads.app/Contents/MacOS")).unwrap();
        for picked in [&game, &top, &top.join("Sid Meiers Railroads.app"), &top.join("Sid Meiers Railroads.app/Contents/MacOS")] {
            assert_eq!(game_in(picked), Ok(game.clone()), "{picked:?}");
        }
        assert_eq!(version(&game), "1.1");
        assert_eq!(steam(&disk.0.join("Steam")).into_iter().find(|p| check(p).is_ok()), Some(game));
    }

    #[test]
    fn what_is_wrong_with_a_folder_is_said() {
        let disk = Disk::new("wrong");
        std::fs::create_dir_all(disk.0.join("Photos/2024")).unwrap();
        assert_eq!(game_in(&disk.0.join("Photos")), Err(Fault::Other(vec!["Assets", "Resource"])));
        assert_eq!(game_in(&disk.0.join("nowhere")), Err(Fault::Gone));
        let game = disk.game("game");
        std::fs::remove_file(game.join("Assets/Trains0.FPK")).unwrap();
        let lost = Lost { told: false, tried: Some((game.clone(), game_in(&game).unwrap_err())) };
        assert!(lost.to_string().contains("Missing: Assets/Trains0.FPK."), "{lost}");
        std::fs::remove_dir_all(game.join("Resource")).unwrap();
        disk.file("game/Resource", "a file, not a folder");
        assert_eq!(check(&game), Err(Fault::Other(vec!["Resource"])));
    }

    #[test]
    fn files_that_hold_something_else_are_named() {
        let disk = Disk::new("damaged");
        let game = disk.game("game");
        disk.file("game/Assets/Trains0.FPK", "");
        disk.file("game/Assets/XML/RRT_Goods.xml", "nothing of the kind");
        let fault = game_in(&game).unwrap_err();
        assert_eq!(fault, Fault::Damaged(vec!["Assets/XML/RRT_Goods.xml", "Assets/Trains0.FPK"]));
        let said = Lost { told: false, tried: Some((game, fault)) }.to_string();
        assert!(said.contains("Not as expected: Assets/XML/RRT_Goods.xml, Assets/Trains0.FPK."), "{said}");
    }

    #[test]
    fn an_installer_and_a_disc_are_not_the_game() {
        let disk = Disk::new("installer");
        disk.file("downloads/setup_sid_meiers_railroads.exe", "");
        disk.file("disc/SETUP.EXE", "");
        disk.file("disc/data1.cab", "");
        assert_eq!(game_in(&disk.0.join("downloads/setup_sid_meiers_railroads.exe")), Err(Fault::Installer));
        assert_eq!(game_in(&disk.0.join("disc")), Err(Fault::Installer));
    }

    #[test]
    fn of_two_copies_the_newer_version_is_taken() {
        let disk = Disk::new("newer");
        let (old, new) = (disk.game("games/a"), disk.game("games/b"));
        assert_eq!(game_in(&disk.0.join("games")), Ok(old.clone()));
        disk.file("games/b/assets/update_1_1_0_00.fpk", "");
        assert_eq!((version(&old), version(&new)), ("1.0", "1.1"));
        assert_eq!(game_in(&disk.0.join("games")), Ok(new));
    }

    #[test]
    fn steam_libraries_on_other_disks_are_found() {
        let disk = Disk::new("steam");
        let library = disk.0.join("other").display().to_string().replace('\\', r"\\");
        disk.file(
            "steam/steamapps/libraryfolders.vdf",
            &format!("\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{library}\"\n\t\t\"apps\" {{ \"7600\" \"5\" }}\n\t}}\n}}\n"),
        );
        disk.file("other/steamapps/appmanifest_7600.acf", "\"AppState\" { \"appid\" \"7600\" \"installdir\" \"Railroads\" }");
        let game = disk.game("other/steamapps/common/Railroads");
        assert_eq!(newest(steam(&disk.0.join("steam")).into_iter().filter(|p| check(p).is_ok())), Some(game));
    }

    #[test]
    fn valve_lists_are_read_old_new_and_cut_short() {
        let new = "\"libraryfolders\" { \"0\" { \"path\" \"C:\\\\Steam\" \"label\" \"\" \"apps\" { \"228980\" \"1\" } } \"1\" { \"path\" \"D:\\\\Spiele \u{fc}\" } }";
        assert_eq!(vdf(new, |k| k == "path"), [r"C:\Steam", "D:\\Spiele \u{fc}"]);
        assert_eq!(
            vdf("\"LibraryFolders\" { \"TimeNextStatsReport\" \"1550000000\" \"1\" \"D:\\\\Library\" }", |k| k == "1"),
            [r"D:\Library"]
        );
        for (cut, _) in new.char_indices() {
            vdf(&new[..cut], |k| k == "path");
        }
    }
}
