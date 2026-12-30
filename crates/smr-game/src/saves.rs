//! The "Saved Games" window: the file chooser of the original's interface library, with the folders in a tree, the files of the open one in a table and a line for
//! the name. Ours shows the .json files that hold a game.

use crate::field::{self, Sel};
use crate::pace::{get_time, next_frame};
use crate::reports::clip;
use crate::ui::{self, Face, Fill, UiTex};
use crate::{
    Behind, enter_pressed, focus, hold, is_key_pressed, is_mouse_button_down, is_mouse_button_pressed, mouse_position, pointer, popmenu,
    reel,
};
use macroquad::prelude::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const EXT: &str = "json";
/// A row of the tree and of the table, the table's header, and a step of the tree to the right.
pub const ROW: f32 = 24.0;
const HEAD: f32 = 22.0;
const STEP: f32 = 24.0;
/// Between the tree and the table; it can be pulled.
const DIVIDER: f32 = 8.0;
/// What the window is known by where its place is kept; its own title says what it is open for.
pub const TITLE: &str = "Saved Games";

thread_local! {
    /// Which column of the table stands where and how wide, as it was left: closing the window only
    /// hides it.
    static COLUMNS: Cell<([usize; 3], [f32; 3])> = const { Cell::new(([0, 1, 2], [3.0, 1.0, 2.0])) };
}
/// Letters in the Folder line and in the name.
const MOST: [usize; 2] = [260, 128];
const COMPUTER: &str = "My Computer";
const INK: Color = Color::new(26.0 / 255.0, 26.0 / 255.0, 26.0 / 255.0, 1.0);

#[cfg(windows)]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeA(root: *const u8) -> u32;
    fn SetErrorMode(mode: u32) -> u32;
}

/// `struct tm`, with room for what some systems add at its end.
#[repr(C)]
#[derive(Default)]
struct Clock {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    rest: [i64; 8],
}

unsafe extern "C" {
    #[cfg(windows)]
    #[link_name = "_localtime64_s"]
    fn local_time(to: *mut Clock, time: *const i64) -> i32;
    #[cfg(not(windows))]
    #[link_name = "localtime_r"]
    fn local_time(time: *const i64, to: *mut Clock) -> *mut Clock;
}

/// A time as the table writes it: `%m/%d/%Y %I:%M %p` where the player is.
fn time_text(t: SystemTime) -> String {
    let s = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let mut c = Clock::default();
    #[cfg(windows)]
    unsafe {
        local_time(&mut c, &s);
    }
    #[cfg(not(windows))]
    unsafe {
        local_time(&s, &mut c);
    }
    let half = if c.hour < 12 { "AM" } else { "PM" };
    format!("{:02}/{:02}/{} {:02}:{:02} {half}", c.month + 1, c.day, c.year + 1900, (c.hour + 11) % 12 + 1, c.minute)
}

/// Its size: bytes below 10,000, else kilobytes.
fn size_text(n: u64) -> String {
    let n = n as i64;
    if n < 10_000 { smr_game::players::grouped(n) } else { format!("{} KB", smr_game::players::grouped((n + 1023) / 1024)) }
}

/// Upper case is as good as lower.
fn key(name: &str) -> String {
    name.to_lowercase()
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy().trim_end_matches('\\').to_string(), |n| n.to_string_lossy().into_owned())
}

/// The folders in `path`, by name; None is the computer with its drives.
fn inside(path: Option<&Path>) -> Vec<PathBuf> {
    let Some(path) = path else {
        #[cfg(windows)]
        return unsafe {
            // no window of the system's for a drive with nothing in it
            SetErrorMode(1);
            let there = GetLogicalDrives();
            (0..26u8).filter(|k| there >> k & 1 == 1).map(|k| PathBuf::from(format!("{}:\\", (b'A' + k) as char))).collect()
        };
        #[cfg(not(windows))]
        return vec!["/".into()];
    };
    let mut all: Vec<PathBuf> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && (cfg!(windows) || !name_of(p).starts_with('.')))
        .collect();
    all.sort_by_key(|p| key(&name_of(p)));
    all
}

/// Has a folder others in it? As the original asks: among its first thirty things,
/// and always yes for a drive of the network.
#[cfg(windows)]
fn more(path: &Path) -> bool {
    let root = path.to_string_lossy();
    if root.len() == 3 && unsafe { GetDriveTypeA(format!("{root}\0").as_ptr()) } == 4 {
        return true;
    }
    let Ok(dir) = std::fs::read_dir(path) else { return false };
    let mut seen = 0;
    for e in dir.flatten().take(30) {
        seen += 1;
        if e.path().is_dir() {
            return true;
        }
    }
    seen == 30
}

/// On a Mac a look into some folders makes the system ask the player: yes for all.
#[cfg(not(windows))]
fn more(_: &Path) -> bool {
    true
}

/// A row of the tree; without a path it is "My Computer".
struct Folder {
    name: String,
    path: Option<PathBuf>,
    depth: usize,
    open: bool,
    more: bool,
}

/// The rows in sight, from the top.
struct Tree(Vec<Folder>);

/// Is `path` the folder `of` or somewhere in it?
fn within(path: &Path, of: &Path) -> bool {
    let mut all = path.components();
    of.components().all(|c| all.next().is_some_and(|p| key(&p.as_os_str().to_string_lossy()) == key(&c.as_os_str().to_string_lossy())))
}

impl Tree {
    /// "My Computer" and the folder the game's own stands in.
    fn new() -> Self {
        let mut all = vec![Folder { name: COMPUTER.into(), path: None, depth: 0, open: false, more: true }];
        if let Some(p) = crate::save_dir().parent().filter(|p| p.is_dir()) {
            all.push(Folder { name: name_of(p), path: Some(p.into()), depth: 0, open: false, more: true });
        }
        Self(all)
    }

    fn toggle(&mut self, k: usize) {
        let depth = self.0[k].depth;
        if self.0[k].open {
            let end = (k + 1..self.0.len()).find(|&i| self.0[i].depth <= depth).unwrap_or(self.0.len());
            self.0.drain(k + 1..end);
            self.0[k].open = false;
            return;
        }
        let new: Vec<Folder> = inside(self.0[k].path.as_deref())
            .into_iter()
            .map(|p| Folder { name: name_of(&p), depth: depth + 1, open: false, more: more(&p), path: Some(p) })
            .collect();
        (self.0[k].open, self.0[k].more) = (!new.is_empty(), !new.is_empty());
        self.0.splice(k + 1..k + 1, new);
    }

    /// Open down to the last folder of `path` that is there, from the root nearest to it; its row.
    fn reveal(&mut self, path: &Path) -> Option<usize> {
        let mut at = self.0.iter().position(|f| f.depth == 0 && f.path.as_ref().is_some_and(|p| within(path, p)));
        loop {
            let k = at.unwrap_or(0);
            if self.0[k].path.as_ref().is_some_and(|p| within(p, path)) {
                return at;
            }
            if !self.0[k].open {
                self.toggle(k);
            }
            let depth = self.0[k].depth + 1;
            let next = (k + 1..self.0.len())
                .take_while(|&i| self.0[i].depth >= depth)
                .find(|&i| self.0[i].depth == depth && self.0[i].path.as_ref().is_some_and(|p| within(path, p)));
            if next.is_none() {
                return at;
            }
            at = next;
        }
    }

    /// The row a line typed by the player means: the last folder of
    /// it that is there. It may begin with the name of a root as it is shown.
    fn find(&mut self, line: &str) -> Option<usize> {
        if line.is_empty() {
            return Some(0);
        }
        if line.starts_with(r"\\") {
            return None;
        }
        const CUT: char = std::path::MAIN_SEPARATOR;
        let mut to = line.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR);
        if to.len() > 1 && to.ends_with(CUT) {
            to.pop();
        }
        if cfg!(windows) && to.ends_with(':') {
            to.push(CUT);
        }
        if cfg!(windows) && to.starts_with(CUT) {
            to = std::env::current_dir().ok()?.to_string_lossy().trim_end_matches(CUT).to_string() + &to;
        }
        if let Some(k) = self.reveal(Path::new(&to)) {
            return Some(k);
        }
        let (root, rest) = to.split_once(CUT).unwrap_or((&to, ""));
        let k = self.0.iter().position(|f| f.depth == 0 && key(&f.name) == key(root))?;
        if rest.is_empty() {
            return Some(k);
        }
        let to = self.0[k].path.as_ref()?.join(rest);
        self.reveal(&to)
    }
}

struct File {
    name: String,
    size: u64,
    time: SystemTime,
}

/// The saved games in `folder`: files of the kind that say what scenario they are of.
fn saves(folder: &Path) -> Vec<File> {
    use std::io::Read;
    let is_save = |p: &Path| {
        let mut head = Vec::new();
        let read = std::fs::File::open(p).and_then(|f| f.take(512).read_to_end(&mut head));
        read.is_ok() && head.windows(10).any(|w| w == b"\"scenario\"")
    };
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case(EXT)) && is_save(&e.path()))
        .filter_map(|e| {
            let m = e.path().metadata().ok()?;
            Some(File { name: name_of(&e.path()), size: m.len(), time: m.modified().ok()? })
        })
        .collect()
}

/// By which column, and whether from the least.
type By = (usize, bool);

fn sort(files: &mut [File], by: By) {
    files.sort_by(|a, b| {
        let o = match by.0 {
            0 => key(&a.name).cmp(&key(&b.name)),
            1 => a.size.cmp(&b.size),
            _ => a.time.cmp(&b.time),
        };
        if by.1 { o } else { o.reverse() }
    });
}

/// Can `name` be a file's?
fn good(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
}

/// Can Ok be pressed? "My Computer" is no folder to put a file in.
fn ready(folder: &Path, name: &str) -> bool {
    good(name) && !folder.as_os_str().is_empty()
}

/// The file the window gives: the kind's ending is added when it is missing.
fn file(folder: &Path, name: &str) -> PathBuf {
    let name = name.trim();
    let has = Path::new(name).extension().is_some_and(|x| x.eq_ignore_ascii_case(EXT));
    folder.join(if has { name.to_string() } else { format!("{name}.{EXT}") })
}

/// Where the keys go.
#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Folder,
    Tree,
    Files,
    Name,
    /// A button has them.
    Button,
}

/// What the mouse pulls.
#[derive(Clone, Copy, PartialEq)]
enum Pull {
    Nothing,
    Divider,
    /// The right edge of a column of the table.
    Column(usize),
    /// A column's header, by the place where it was taken; a click until the mouse moves away.
    Header {
        k: usize,
        at: f32,
        moved: bool,
    },
}

const HEADS: [&str; 3] = ["File Name", "Size", "Modified"];

struct Places {
    labels: [Vec2; 3],
    folder: Rect,
    tree: Rect,
    files: Rect,
    name: Rect,
    kind: Rect,
    buttons: [Rect; 2],
}

const LABELS: [&str; 3] = ["Folder:", "File name:", "File type:"];

/// The window's parts: a row with the folder, the tree and the table over the whole
/// width, and two rows with the name, the kind and the buttons; 8 px between them and around.
fn places(r: Rect, split: f32) -> Places {
    let c = ui::inside(r);
    let wide = |s: &str| ui::said(s, 14.0, Face::Bold) + 2.0;
    let (one, two) = (wide(LABELS[0]), wide(LABELS[1]).max(wide(LABELS[2])));
    let (left, right, bottom) = (c.x + 8.0, c.x + c.w - 8.0, c.y + c.h);
    let button = right - ui::push_width("Ok").max(ui::push_width("Cancel")).ceil();
    let line = |x: f32, y: f32, to: f32, h: f32| Rect::new(x, y, (to - x).max(0.0), h);
    let (top, high) = (c.y + 48.0, (c.h - 48.0 - 87.0).max(0.0));
    let tree = ((c.w - DIVIDER) * split).round();
    let kind = line(left + two + 8.0, bottom - 39.0, button - 8.0, 31.0);
    Places {
        labels: [vec2(left, c.y + 27.0), vec2(left, bottom - 60.0), vec2(left, bottom - 20.0)],
        folder: line(left + one + 8.0, c.y + 8.0, right, field::HEIGHT),
        tree: Rect::new(c.x, top, tree, high),
        files: Rect::new(c.x + tree + DIVIDER, top, c.w - tree - DIVIDER, high),
        name: line(left + two + 8.0, bottom - 79.0, button - 8.0, field::HEIGHT),
        kind: Rect::new(kind.x + 3.0, kind.y + 3.0, kind.w - 6.0, ui::COMBO),
        buttons: [line(button + 3.0, bottom - 76.0, right - 3.0, 26.0), line(button + 3.0, bottom - 36.0, right - 3.0, 25.0)],
    }
}

/// The room for the rows of a table that stands in `r`, and for its scroll bar.
pub fn view(r: Rect, rows: usize) -> (Rect, Rect, bool) {
    let v = Rect::new(r.x + 1.0, r.y + 1.0 + HEAD, r.w - 2.0, (r.h - 2.0 - HEAD).max(0.0));
    let long = rows as f32 * ROW > v.h;
    let bar = Rect::new(v.x + v.w - 16.0, r.y + 1.0, 16.0, r.h - 2.0);
    (Rect::new(v.x, v.y, v.w - if long { 16.0 } else { 0.0 }, v.h), bar, long)
}

/// A table's ground and border (`table.tga`), with a shade at its top.
pub fn ground(tex: &mut UiTex, r: Rect) {
    if let Some(t) = tex.tga("table.tga") {
        let h = t.height() / 3.0;
        let cell = |k: f32| Rect::new(0.0, k * h, t.width(), h);
        nine_in(&t, cell(2.0), Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0), [0.0; 4]);
        nine_in(&t, cell(1.0), r, [1.0; 4]);
        nine_in(&t, cell(0.0), Rect::new(r.x + 1.0, r.y + 1.0 + HEAD, r.w - 2.0, 8.0), [0.0, 3.0, 0.0, 0.0]);
    }
}

fn nine_in(t: &Texture2D, from: Rect, to: Rect, margin: [f32; 4]) {
    ui::nine(t, from, to, margin, Fill::Stretch, WHITE);
}

/// A column's header: dark letters, `arrow` when the rows go by it.
pub fn header(tex: &mut UiTex, r: Rect, label: &str, right: bool, arrow: Option<bool>, mouse: Vec2) {
    if let Some(t) = tex.tga("header.tga") {
        let h = t.height() / 4.0;
        let row = if !r.contains(mouse) {
            0.0
        } else if is_mouse_button_down(MouseButton::Left) {
            2.0
        } else {
            1.0
        };
        nine_in(&t, Rect::new(0.0, row * h, t.width(), h), r, [6.0; 4]);
    }
    let sign = arrow.and_then(|up| Some((up, tex.tga("sortarrow.tga")?)));
    let room = if sign.is_some() { 8.0 } else { 0.0 };
    let label = ui::dotted(label, r.w - 10.0 - room, 14.0, Face::Bold);
    let wide = ui::said(&label, 14.0, Face::Bold).ceil() + 2.0;
    let x = if right { r.x + r.w - 2.0 - wide - room } else { r.x + 6.0 };
    ui::dropped(&label, x.round(), r.y + 16.0, 14.0, Face::Bold, INK, WHITE);
    if let Some((up, t)) = sign {
        let (w, h) = (t.width() / 2.0, t.height() / 2.0);
        let from = Rect::new(0.0, if up { 0.0 } else { h }, w, h);
        draw_texture_ex(&t, (x + wide).round(), r.y + 7.0, WHITE, DrawTextureParams { source: Some(from), ..Default::default() });
    }
}

/// Text of a row, its feet at `y`; yellow in the chosen one.
pub fn cell(s: &str, x: f32, y: f32, chosen: bool) {
    ui::soft(s, x, y, Face::Normal, if chosen { ui::CHOSEN } else { WHITE }, ui::SHADE);
}

/// Pull the edge after column `k` to `at`, counted from the column's left side; `both`: the width
/// of it and the next one, `unit`: the pixels of a share of 1. Each keeps 10 px; where there is no
/// room for that the edge stays.
fn pull_edge(columns: &mut [f32; 3], k: usize, at: f32, both: f32, unit: f32) {
    if both >= 20.0 {
        let sum = columns[k] + columns[k + 1];
        columns[k] = at.clamp(10.0, both - 10.0) / unit;
        columns[k + 1] = sum - columns[k];
    }
}

/// Column `k` goes to stand before the one now at `to`, or last.
fn shift<T>(columns: &mut [T; 3], k: usize, to: usize) {
    if to > k {
        columns[k..to].rotate_left(1);
    } else {
        columns[to..=k].rotate_right(1);
    }
}

/// The open window.
struct Chooser {
    tree: Tree,
    /// The row chosen in the tree.
    at: Option<usize>,
    /// It is to be shown in the middle of the tree.
    found: bool,
    /// The folder the files are of, and the line with it.
    folder: PathBuf,
    line: String,
    files: Vec<File>,
    by: By,
    /// Name of the file chosen in the table.
    pick: Option<String>,
    name: String,
    sel: [Sel; 2],
    focus: Focus,
    /// The first rows in sight of the tree and of the table.
    tops: [usize; 2],
    split: f32,
    /// Which column stands where, and how wide.
    order: [usize; 3],
    columns: [f32; 3],
    pull: Pull,
    /// The last click on a row, for a second one.
    last: (Focus, usize, f64),
}

impl Chooser {
    fn new() -> Self {
        let (order, columns) = COLUMNS.get();
        let mut c = Self {
            tree: Tree::new(),
            at: None,
            found: true,
            folder: PathBuf::new(),
            line: String::new(),
            files: Vec::new(),
            by: (0, true),
            pick: None,
            name: String::new(),
            sel: [Sel::new(0, 0); 2],
            focus: Focus::Name,
            tops: [0; 2],
            split: 0.35,
            order,
            columns,
            pull: Pull::Nothing,
            last: (Focus::Name, 0, f64::MIN),
        };
        let _ = std::fs::create_dir_all(crate::save_dir());
        c.at = c.tree.reveal(&crate::save_dir());
        c.go(crate::save_dir());
        c
    }

    /// Show the files of `folder`, none for the computer itself; the name typed stays, the rows go
    /// by name again.
    fn go(&mut self, folder: PathBuf) {
        let none = folder.as_os_str().is_empty();
        self.line = match folder.to_string_lossy() {
            _ if none => COMPUTER.into(),
            p if cfg!(windows) => p.trim_end_matches('\\').into(),
            p => p.into(),
        };
        self.files = if none { Vec::new() } else { saves(&folder) };
        self.folder = folder;
        (self.by, self.pick, self.tops[1], self.sel[0]) = ((0, true), None, 0, Sel::end(&self.line));
        sort(&mut self.files, self.by);
    }

    /// Row `k` of the tree becomes the chosen one.
    fn choose_folder(&mut self, k: usize) {
        self.at = Some(k);
        self.go(self.tree.0[k].path.clone().unwrap_or_default());
    }

    fn choose_file(&mut self, k: usize) {
        self.name = self.files[k].name.clone();
        (self.sel[1], self.pick) = (Sel::end(&self.name), Some(self.name.clone()));
    }

    /// Row `row` shall be in sight in a list `h` high.
    fn show(&mut self, list: usize, row: usize, h: f32) {
        let seen = ((h / ROW) as usize).max(1);
        self.tops[list] = self.tops[list].clamp((row + 1).saturating_sub(seen), row);
    }

    /// A second click on the same row soon after the first?
    fn twice(&mut self, on: Focus, row: usize) -> bool {
        let now = get_time();
        let twice = (self.last.0, self.last.1) == (on, row) && now - self.last.2 < 0.5;
        self.last = (on, row, if twice { f64::MIN } else { now });
        twice
    }

    /// One frame of keys: true when Enter takes the file.
    fn keys(&mut self, p: &Places) -> bool {
        let step = field::struck(KeyCode::Down) as i32 - field::struck(KeyCode::Up) as i32;
        let next = |at: Option<usize>, n: usize| at.map_or(0, |k| (k as i32 + step).clamp(0, n as i32 - 1) as usize);
        match self.focus {
            Focus::Tree => {
                if step != 0 {
                    self.choose_folder(next(self.at, self.tree.0.len()));
                }
                if let Some(k) = self.at {
                    let (open, more) = (self.tree.0[k].open, self.tree.0[k].more);
                    let turn = is_key_pressed(KeyCode::Right) && more && !open || is_key_pressed(KeyCode::Left) && open;
                    if turn {
                        self.tree.toggle(k);
                    }
                    if step != 0 || turn {
                        self.show(0, k, view(p.tree, 0).0.h);
                    }
                }
            }
            Focus::Files if step != 0 && !self.files.is_empty() => {
                let at = self.files.iter().position(|f| Some(&f.name) == self.pick.as_ref());
                let k = next(at, self.files.len());
                self.choose_file(k);
                self.show(1, k, view(p.files, 0).0.h);
            }
            Focus::Folder => {
                field::typed(&mut self.line, &mut self.sel[0], MOST[0]);
                if enter_pressed() {
                    if let Some(k) = self.tree.find(&self.line) {
                        self.choose_folder(k);
                        self.found = true;
                    }
                    return false;
                }
            }
            Focus::Name => _ = field::typed(&mut self.name, &mut self.sel[1], MOST[1]),
            Focus::Files | Focus::Button => {}
        }
        enter_pressed()
    }

    /// The right edges of the table's columns in `v`.
    fn edges(&self, v: Rect) -> [f32; 3] {
        let all: f32 = self.columns.iter().sum();
        let mut x = v.x;
        self.columns.map(|c| {
            x += v.w * c / all;
            x.round()
        })
    }

    /// The place a header pulled to `x` goes before.
    fn place_at(&self, v: Rect, x: f32) -> usize {
        let edges = self.edges(v);
        (0..3).filter(|&k| x > (edges[k] + if k == 0 { v.x } else { edges[k - 1] }) * 0.5).count()
    }

    /// Mouse on what can be pulled: the divider, the columns' edges and their headers. A header
    /// let go where it was sorts the rows, elsewhere its column stands from now on.
    fn pulls(&mut self, p: &Places, c: Rect, mouse: Vec2) {
        let (v, ..) = view(p.files, self.files.len());
        let edges = self.edges(v);
        let over = if Rect::new(p.tree.x + p.tree.w, p.tree.y, DIVIDER, p.tree.h).contains(mouse) {
            Pull::Divider
        } else if let Some(k) = (0..2).find(|&k| (mouse.x - edges[k]).abs() < 4.0 && mouse.y > p.files.y && mouse.y < v.y) {
            Pull::Column(k)
        } else {
            Pull::Nothing
        };
        let head = |mouse: Vec2| (0..3).find(|&k| mouse.x >= v.x && mouse.x < edges[k] && mouse.y > p.files.y && mouse.y < v.y);
        if is_mouse_button_pressed(MouseButton::Left) {
            self.pull = match head(mouse) {
                Some(k) if over == Pull::Nothing => Pull::Header { k, at: mouse.x, moved: false },
                _ => over,
            };
        } else if !is_mouse_button_down(MouseButton::Left) {
            match std::mem::replace(&mut self.pull, Pull::Nothing) {
                Pull::Header { k, moved: true, .. } => {
                    let to = self.place_at(v, mouse.x);
                    shift(&mut self.order, k, to);
                    shift(&mut self.columns, k, to);
                }
                Pull::Header { k, .. } if head(mouse) == Some(k) => {
                    let c = self.order[k];
                    self.by = (c, self.by.0 != c || !self.by.1);
                    sort(&mut self.files, self.by);
                }
                _ => {}
            }
        }
        match self.pull {
            Pull::Divider => self.split = ((mouse.x - c.x - DIVIDER * 0.5) / (c.w - DIVIDER)).clamp(0.1, 0.9),
            Pull::Column(k) => {
                let from = if k == 0 { v.x } else { edges[0] };
                let all: f32 = self.columns.iter().sum();
                pull_edge(&mut self.columns, k, mouse.x - from, edges[k + 1] - from, v.w / all);
            }
            Pull::Header { k, at, moved } => self.pull = Pull::Header { k, at, moved: moved || (mouse.x - at).abs() > 4.0 },
            Pull::Nothing => {}
        }
        COLUMNS.set((self.order, self.columns));
        if over != Pull::Nothing && self.pull == Pull::Nothing || matches!(self.pull, Pull::Divider | Pull::Column(_)) {
            pointer::want(pointer::Kind::Split);
        }
    }

    fn draw_tree(&mut self, tex: &mut UiTex, r: Rect, mouse: Vec2) {
        ground(tex, r);
        hold::control(Rect::new(r.x, r.y, r.w + DIVIDER, r.h));
        header(tex, Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, HEAD), "Folder", false, None, vec2(-1.0, -1.0));
        let (v, bar, long) = view(r, self.tree.0.len());
        if long {
            self.tops[0] = ui::scroll(tex, bar, r, self.tree.0.len(), (v.h / ROW) as usize, self.tops[0], mouse);
        } else {
            self.tops[0] = 0;
        }
        let click = is_mouse_button_pressed(MouseButton::Left);
        let icons = tex.tga("tree_icons.tga");
        let (mut toggle, mut choose) = (None, None);
        for (k, f) in self.tree.0.iter().enumerate().skip(self.tops[0]).take((v.h / ROW).ceil() as usize) {
            let row = Rect::new(v.x, v.y + (k - self.tops[0]) as f32 * ROW, v.w, ROW);
            crate::monkey::spot(row);
            clip(Some(v));
            let chosen = self.at == Some(k);
            if chosen {
                ui::bar(tex, row, if self.focus == Focus::Tree { 0 } else { 3 });
            }
            let x = row.x + f.depth as f32 * STEP;
            if f.more
                && let Some(t) = &icons
            {
                let (w, h) = (t.width() / 2.0, t.height() / 2.0);
                let from = Rect::new(0.0, if f.open { h } else { 0.0 }, w, h);
                draw_texture_ex(
                    t,
                    x + ((STEP - w) * 0.5).floor(),
                    row.y + ((ROW - h) * 0.5).floor(),
                    WHITE,
                    DrawTextureParams { source: Some(from), ..Default::default() },
                );
            }
            cell(&f.name, x + STEP + 2.0, row.y + 17.0, chosen);
            if click && v.contains(mouse) && row.contains(mouse) {
                if f.more && mouse.x >= x && mouse.x < x + STEP {
                    toggle = Some(k)
                } else if mouse.x >= x {
                    choose = Some(k)
                }
            }
        }
        clip(None);
        if click && r.contains(mouse) {
            self.focus = Focus::Tree;
        }
        if let Some(k) = choose {
            if self.at != Some(k) {
                self.choose_folder(k);
            }
            if self.twice(Focus::Tree, k) && self.tree.0[k].more {
                toggle = Some(k);
            }
        }
        if let Some(k) = toggle {
            let chosen = self.at.and_then(|a| self.tree.0.get(a)).map(|f| (f.path.clone(), f.depth));
            self.tree.toggle(k);
            // the chosen row may stand elsewhere now, or have gone with its folder
            self.at = chosen.map(|c| self.tree.0.iter().position(|f| (f.path.clone(), f.depth) == c).unwrap_or(k));
            if self.at == Some(k) && self.tree.0[k].path.as_ref() != Some(&self.folder) {
                self.choose_folder(k);
            }
        }
    }

    /// True when a file was clicked twice.
    fn draw_files(&mut self, tex: &mut UiTex, r: Rect, mouse: Vec2) -> bool {
        ground(tex, r);
        hold::control(r);
        let (v, bar, long) = view(r, self.files.len());
        let free = if matches!(self.pull, Pull::Nothing | Pull::Header { moved: false, .. }) { mouse } else { vec2(-1.0, -1.0) };
        let click = is_mouse_button_pressed(MouseButton::Left) && self.pull == Pull::Nothing;
        let edges = self.edges(v);
        let mut left = v.x;
        let mut heads = [Rect::default(); 3];
        for (k, &c) in self.order.iter().enumerate() {
            heads[k] = Rect::new(left, r.y + 1.0, edges[k] - left, HEAD);
            header(tex, heads[k], HEADS[c], c == 1, (self.by.0 == c).then_some(self.by.1), free);
            crate::monkey::spot(heads[k]);
            left = edges[k];
        }
        if long {
            self.tops[1] = ui::scroll(tex, bar, r, self.files.len(), (v.h / ROW) as usize, self.tops[1], mouse);
        } else {
            self.tops[1] = 0;
        }
        let mut hit = None;
        for (k, f) in self.files.iter().enumerate().skip(self.tops[1]).take((v.h / ROW).ceil() as usize) {
            let row = Rect::new(v.x, v.y + (k - self.tops[1]) as f32 * ROW, v.w, ROW);
            crate::monkey::spot(row);
            let chosen = self.pick.as_ref() == Some(&f.name);
            if chosen {
                clip(Some(v));
                ui::bar(tex, row, if self.focus == Focus::Files { 0 } else { 3 });
            }
            let texts = [f.name.clone(), size_text(f.size), time_text(f.time)];
            let mut left = v.x;
            for (k, &c) in self.order.iter().enumerate() {
                let bottom = (row.y + ROW).min(v.y + v.h);
                clip(Some(Rect::new(left, row.y, edges[k] - left - 4.0, bottom - row.y)));
                let x = if c == 1 { edges[k] - 8.0 - ui::said(&texts[c], 14.0, Face::Normal) } else { left + 8.0 };
                cell(&texts[c], x.round(), row.y + 16.0, chosen);
                left = edges[k];
            }
            clip(None);
            if click && v.contains(mouse) && row.contains(mouse) {
                hit = Some(k);
            }
        }
        // a column on its way: its header under the mouse and a mark where it would go
        if let Pull::Header { k, at, moved: true } = self.pull {
            let h = heads[k].offset(vec2(mouse.x - at, 0.0));
            header(tex, h, HEADS[self.order[k]], self.order[k] == 1, None, vec2(-1.0, -1.0));
            draw_rectangle(h.x, h.y, h.w, h.h, Color::from_rgba(50, 100, 150, 128));
            let to = self.place_at(v, mouse.x);
            if let Some(t) = tex.tga("table_insert_h.tga") {
                let x = if to == 0 { v.x } else { edges[to - 1] };
                ui::nine(
                    &t,
                    Rect::new(0.0, 0.0, t.width(), t.height()),
                    Rect::new((x - 2.5).round(), h.y, 5.0, HEAD),
                    [0.0, 7.0, 0.0, 7.0],
                    Fill::Stretch,
                    WHITE,
                );
            }
        }
        if click && r.contains(mouse) {
            self.focus = Focus::Files;
        }
        hit.is_some_and(|k| {
            self.choose_file(k);
            self.twice(Focus::Files, k)
        })
    }
}

/// The window to save in or to load from; the file chosen or named, None after Cancel. From the main
/// menu its `film` goes on behind. A file that is not there cannot be loaded, and one that is
/// there is only written over after a question.
pub async fn choose(save: bool, tex: &mut UiTex, mut film: Option<&mut reel::Reel>) -> Option<PathBuf> {
    let mut back = Behind::new();
    field::forget();
    let mut c = Chooser::new();
    next_frame().await;
    let mut behind = |back: &Behind, tex: &mut UiTex| match &mut film {
        Some(film) => _ = crate::menu::page(film, tex, vec2(-1.0, -1.0)),
        None => back.draw(),
    };
    loop {
        behind(&back, tex);
        let (w, h) = ((screen_width() * 800.0 / 1024.0).floor(), (screen_height() * 600.0 / 768.0).floor());
        let r = ui::centred(w.max(480.0).min(screen_width()), h.max(360.0).min(screen_height()));
        let mouse = Vec2::from(mouse_position());
        hold::drag_or_size(TITLE, hold::moved(TITLE, r), mouse);
        let r = hold::moved(TITLE, r);
        ui::window(r, if save { "Save game as..." } else { "Choose save game to load." });
        let client = ui::inside(r);
        c.pulls(&places(r, c.split), client, mouse);
        let p = places(r, c.split);
        let own = [(Focus::Folder, p.folder), (Focus::Tree, p.tree), (Focus::Files, p.files), (Focus::Name, p.name)];
        for (_, r) in own {
            focus::add(r, focus::LINE);
        }
        focus::first(p.name);
        c.focus = match own.iter().find(|o| focus::on(o.1)) {
            Some(o) => o.0,
            None => Focus::Button,
        };
        let enter = c.keys(&p);
        if std::mem::take(&mut c.found)
            && let Some(k) = c.at
        {
            // the open folder in the middle of the tree
            let seen = (view(p.tree, 0).0.h / ROW) as usize;
            c.tops[0] = k.saturating_sub(seen / 2).min(c.tree.0.len().saturating_sub(seen));
        }
        for (s, at) in LABELS.iter().zip(p.labels) {
            ui::bright(s, at.x, at.y);
        }
        c.draw_tree(tex, p.tree, mouse);
        if let Some(t) = tex.tga("split_panel.tga") {
            let h = t.height() / 2.0;
            nine_in(&t, Rect::new(0.0, 0.0, t.width(), h), Rect::new(p.tree.x + p.tree.w, p.tree.y, DIVIDER, p.tree.h), [0.0; 4]);
        }
        let twice = c.draw_files(tex, p.files, mouse);
        for (k, (on, line, r)) in [(Focus::Folder, &mut c.line, p.folder), (Focus::Name, &mut c.name, p.name)].into_iter().enumerate() {
            if field::picked(r, line, &mut c.sel[k], c.focus == on, MOST[k]) {
                c.focus = on;
            }
            field::draw(tex, r, line, &mut c.sel[k], c.focus == on);
        }
        ui::combo(tex, p.kind, &format!("Saved Games (*.{EXT})"), ui::Combo::Off);
        let ready = ready(&c.folder, &c.name);
        ui::button_if(p.buttons[0], "Ok", ready, mouse);
        ui::button(p.buttons[1], "Cancel", mouse);
        let hit = |k: usize| is_mouse_button_pressed(MouseButton::Left) && p.buttons[k].contains(mouse);
        let path = file(&c.folder, &c.name);
        if ready && (twice || enter || hit(0)) && crate::monkey::may(&path) {
            let there = path.exists();
            let done = if save && there {
                let q = format!("The file '{}' already exists.\nPress Ok to proceed, overwriting the file.", name_of(&path));
                crate::ask("Overwrite Warning", &q, &["Ok", "Cancel"], true).await == 0
            } else if !save && !there {
                crate::ask("File Warning", "The specified file does not exist.\nPlease select a valid file name.", &["Ok"], true).await;
                false
            } else {
                true
            };
            if done {
                behind(&back, tex);
                return Some(path);
            }
            // the key or click that answered does nothing else
            next_frame().await;
            continue;
        }
        if is_key_pressed(KeyCode::Escape) || hit(1) {
            behind(&back, tex);
            return None;
        }
        popmenu::show(tex);
        back.next().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_writes_sizes_and_sorts_as_the_original() {
        assert_eq!([size_text(9_999), size_text(10_000), size_text(3_500_000)], ["9,999", "10 KB", "3,418 KB"]);
        let f = |name: &str, size, s| File { name: name.into(), size, time: UNIX_EPOCH + std::time::Duration::from_secs(s) };
        let mut all = vec![f("b.json", 1, 30), f("A.json", 3, 10), f("c.json", 2, 20)];
        let names = |all: &[File]| all.iter().map(|f| f.name.clone()).collect::<Vec<_>>().join(" ");
        sort(&mut all, (0, true));
        assert_eq!(names(&all), "A.json b.json c.json");
        sort(&mut all, (1, false));
        assert_eq!(names(&all), "A.json c.json b.json");
        sort(&mut all, (2, true));
        assert_eq!(names(&all), "A.json c.json b.json");
    }

    #[test]
    fn columns_keep_ten_pixels() {
        let mut c = [3.0, 1.0, 2.0];
        pull_edge(&mut c, 0, 500.0, 400.0, 100.0);
        assert_eq!(c.map(|c| (c * 100.0).round()), [390.0, 10.0, 200.0]);
        pull_edge(&mut c, 1, -5.0, 210.0, 100.0);
        assert_eq!(c.map(|c| (c * 100.0).round()), [390.0, 10.0, 200.0]);
        // both squeezed, then the table made narrower: no room for 10 px each
        let narrow = [0.1, 0.1, 5.8];
        let mut c = narrow;
        pull_edge(&mut c, 0, 3.0, 8.0, 40.0);
        assert_eq!(c, narrow);
    }

    #[test]
    fn a_column_goes_where_its_header_is_let_go() {
        let order = |k, to| {
            let mut v = [0, 1, 2];
            shift(&mut v, k, to);
            v
        };
        assert_eq!(
            [order(0, 3), order(0, 2), order(2, 0), order(1, 1), order(1, 2)],
            [[1, 2, 0], [1, 0, 2], [2, 0, 1], [0, 1, 2], [0, 1, 2]]
        );
    }

    #[test]
    fn names_and_times() {
        assert!(good("Eloy 1870") && good("a.b") && !good(" ") && !good("a/b") && !good("what?"));
        let dir = Path::new("d");
        // "My Computer" is no folder to save in
        assert!(ready(dir, "Eloy") && !ready(dir, " ") && !ready(Path::new(""), "Eloy"));
        assert_eq!(file(dir, " Eloy 1870 "), dir.join("Eloy 1870.json"));
        assert_eq!(file(dir, "Eloy 1870.JSON"), dir.join("Eloy 1870.JSON"));
        assert_eq!(file(dir, "v1.2"), dir.join("v1.2.json"));
        let t = time_text(UNIX_EPOCH + std::time::Duration::from_secs(1_766_534_400));
        assert!(t.starts_with("12/2") && t.len() == 19 && t.contains("/2025 "), "{t}");
    }

    #[test]
    fn the_tree_opens_down_to_a_folder() {
        // Hidden directories (including .worktrees) are intentionally absent from the tree.
        // Windows temp paths can use short names (RUNNER~1), so keep the executable's directory there.
        #[cfg(windows)]
        let parent = std::env::current_exe().unwrap().parent().unwrap().to_owned();
        #[cfg(not(windows))]
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let base = parent.join(format!("smr-saves-{}", std::process::id()));
        let deep = base.join("One").join("Two");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("a.json"), r#"{"version":1,"scenario":"US_East"}"#).unwrap();
        std::fs::write(deep.join("options.json"), r#"{"mute":true}"#).unwrap();
        assert_eq!(saves(&deep).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.json"]);
        let mut tree = Tree::new();
        let k = tree.find(&format!("{}/", deep.display())).expect("a row for the folder");
        assert_eq!((tree.0[k].name.as_str(), tree.0[k].open), ("Two", false));
        assert_eq!((tree.find(&deep.join("Three/Four").to_string_lossy()), tree.find(r"\\there\Two")), (Some(k), None));
        assert_eq!((tree.find(""), tree.find("my computer"), tree.find("nowhere/Two")), (Some(0), Some(0), None));
        let rows = tree.0.len();
        let one = tree.0.iter().position(|f| f.name == "One" && f.open).unwrap();
        tree.toggle(one);
        assert!(tree.0.len() < rows && !tree.0[one].open);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
