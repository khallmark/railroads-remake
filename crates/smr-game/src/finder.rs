//! The first screen when the original is not found: it says what is needed, and the player shows
//! where the game is. Drawn with a font of the system, as the game's own are not there yet.

use crate::pace::next_frame;
use macroquad::prelude::*;
use smr_game::locate::{self, Lost};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const HELP: &str = "github.com/gluchy1/railroads-remake/blob/main/docs/getting-the-game-data.md";
const PAPER: Color = Color::new(0.93, 0.90, 0.82, 1.0);
const GOLD: Color = Color::new(0.84, 0.70, 0.43, 1.0);

/// Until a copy of the game is there; false: the player gives up. `state`: what has been found so far,
/// `found`: it is a copy that can be played.
pub async fn ask(mut state: String, mut found: bool) -> bool {
    if crate::headless::on() {
        eprintln!("{state}");
        crate::headless::exit(2);
    }
    let font = crate::debug::typing_font();
    let mut asked: Option<Receiver<Option<PathBuf>>> = None;
    loop {
        if let Some(answer) = &asked {
            match answer.try_recv() {
                Ok(Some(dir)) => match locate::choose(&dir) {
                    Ok(_) => return true,
                    Err(fault) => (state, asked, found) = (Lost { told: false, tried: Some((dir, fault)) }.to_string(), None, false),
                },
                Ok(None) | Err(TryRecvError::Disconnected) => asked = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        clear_background(Color::from_rgba(38, 30, 22, 255));
        let (w, h) = (screen_width(), screen_height());
        let left = (w * 0.5 - 380.0).max(20.0).round();
        let wide = (w - 2.0 * left).max(200.0);
        let mut y = (h * 0.5 - 220.0).max(40.0).round();
        let mut say = |text: &str, size: u16, color: Color| {
            for line in crate::debug::wrap(text, wide, font.as_ref(), size) {
                draw_text_ex(&line, left, y, TextParams { font: font.as_ref(), font_size: size, color, ..Default::default() });
                y += f32::from(size) * 1.4;
            }
            y += f32::from(size) * 0.8;
        };
        say("Where is your copy of the game?", 32, GOLD);
        say(
            "railroads-re needs the files of the original Sid Meier's Railroads! (2006, the Windows version). They are not included.",
            18,
            PAPER,
        );
        say(&state, 18, WHITE);
        say(
            "If the game is installed somewhere else, choose the folder that has \"Assets\" and \"Resource\" in it. Nothing in that folder will be changed.",
            18,
            PAPER,
        );
        say(&format!("Help: {HELP}"), 15, GRAY);
        let waiting = asked.is_some();
        if waiting {
            say("Choose the folder in the window that has opened.", 18, GOLD);
        }
        let mouse = Vec2::from(mouse_position());
        let button = |k: usize, label: &str, keys: &[KeyCode]| {
            let r = Rect::new(left + 220.0 * k as f32, y + 6.0, 204.0, 40.0);
            let over = !waiting && r.contains(mouse);
            draw_rectangle(r.x, r.y, r.w, r.h, if over { Color::from_rgba(110, 82, 44, 255) } else { Color::from_rgba(74, 56, 34, 255) });
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 2.0, if waiting { DARKGRAY } else { GOLD });
            let at = measure_text(label, font.as_ref(), 18, 1.0);
            let color = if waiting { GRAY } else { WHITE };
            draw_text_ex(
                label,
                (r.x + (r.w - at.width) * 0.5).round(),
                r.y + 26.0,
                TextParams { font: font.as_ref(), font_size: 18, color, ..Default::default() },
            );
            !waiting && (over && is_mouse_button_pressed(MouseButton::Left) || keys.iter().any(|&k| is_key_pressed(k)))
        };
        if button(0, "Choose folder...", &[KeyCode::Enter, KeyCode::KpEnter]) {
            asked = Some(choose_folder());
        }
        // a folder named for this start is looked at again, not replaced by another
        if button(1, if found { "Keep this folder" } else { "Search again" }, &[KeyCode::F5]) {
            match locate::game_dir() {
                Ok(_) => return true,
                Err(lost) => state = lost.to_string(),
            }
        }
        if button(2, "Quit", &[KeyCode::Escape]) {
            return false;
        }
        next_frame().await;
    }
}

/// The system's window for choosing a folder. The game's own goes on being drawn behind it.
fn choose_folder() -> Receiver<Option<PathBuf>> {
    let (tell, answer) = channel();
    #[cfg(windows)]
    let owner = crate::screen::window();
    std::thread::spawn(move || {
        #[cfg(windows)]
        let dir = windows::folder(owner);
        #[cfg(not(windows))]
        let dir = programs::folder();
        let _ = tell.send(dir);
    });
    answer
}

const TITLE: &str = "Choose the folder of Sid Meier's Railroads!";

/// Elsewhere a program of the system asks.
#[cfg(not(windows))]
mod programs {
    use std::path::PathBuf;
    use std::process::Command;

    pub fn folder() -> Option<PathBuf> {
        let mac = format!("POSIX path of (choose folder with prompt \"{}\")", super::TITLE);
        let title = format!("--title={}", super::TITLE);
        let ways: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
            &[("osascript", &["-e", &mac])]
        } else {
            &[("zenity", &["--file-selection", "--directory", &title]), ("kdialog", &["--getexistingdirectory"])]
        };
        // the first that is there; no answer from it: the player has changed their mind
        let said = ways.iter().find_map(|(program, args)| Command::new(program).args(*args).output().ok())?;
        let path = String::from_utf8_lossy(&said.stdout).trim_end_matches(['\r', '\n']).to_string();
        (said.status.success() && !path.is_empty()).then(|| path.into())
    }
}

/// `IFileOpenDialog` that picks folders.
#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};

    type Object = *mut *const Methods;
    /// The table of functions a COM object starts with; each takes the object first.
    type Methods = [*const c_void; 21];

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);

    const DIALOG: Guid = Guid(0xDC1C_5A9C, 0xE88A, 0x4DDE, [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7]);
    const OPEN_DIALOG: Guid = Guid(0xD57C_7288, 0xD4AD, 0x4768, [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60]);

    const RELEASE: usize = 2;
    const SHOW: usize = 3;
    const PATH_OF: usize = 5;
    const SET_OPTIONS: usize = 9;
    const GET_OPTIONS: usize = 10;
    const SET_TITLE: usize = 17;
    const RESULT: usize = 20;

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const c_void, how: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(class: *const Guid, outer: *const c_void, context: u32, interface: *const Guid, out: *mut Object) -> i32;
        fn CoTaskMemFree(memory: *const c_void);
    }

    /// Method `which` of `object`, called with one argument.
    ///
    /// # Safety
    /// The object is alive, and its method `which` takes one argument of the size of a pointer.
    unsafe fn call(object: Object, which: usize, argument: usize) -> i32 {
        // SAFETY: as above
        unsafe {
            let method: unsafe extern "system" fn(Object, usize) -> i32 = std::mem::transmute((**object)[which]);
            method(object, argument)
        }
    }

    pub fn folder(owner: isize) -> Option<PathBuf> {
        const OWN_THREAD_NO_DDE: u32 = 0x2 | 0x4;
        // SAFETY: a thread of its own, which nothing else has set up; undone below
        unsafe {
            if CoInitializeEx(null(), OWN_THREAD_NO_DDE) < 0 {
                return None;
            }
            let dir = pick(owner);
            CoUninitialize();
            dir
        }
    }

    /// # Safety
    /// COM is set up on this thread.
    unsafe fn pick(owner: isize) -> Option<PathBuf> {
        const IN_PROCESS: u32 = 1;
        const FOLDERS_ON_DISKS: u32 = 0x20 | 0x40;
        const PATH: usize = 0x8005_8000;
        let title: Vec<u16> = super::TITLE.encode_utf16().chain([0]).collect();
        // SAFETY: the methods are those of IFileDialog and IShellItem with their arguments, and each
        // object is released once
        unsafe {
            let mut dialog: Object = null_mut();
            if CoCreateInstance(&DIALOG, null(), IN_PROCESS, &OPEN_DIALOG, &mut dialog) < 0 {
                return None;
            }
            let mut options = 0u32;
            call(dialog, GET_OPTIONS, &raw mut options as usize);
            call(dialog, SET_OPTIONS, (options | FOLDERS_ON_DISKS) as usize);
            call(dialog, SET_TITLE, title.as_ptr() as usize);
            let mut item: Object = null_mut();
            let mut dir = None;
            if call(dialog, SHOW, owner as usize) >= 0 && call(dialog, RESULT, &raw mut item as usize) >= 0 {
                let mut path: *const u16 = null();
                let path_of: unsafe extern "system" fn(Object, u32, *mut *const u16) -> i32 = std::mem::transmute((**item)[PATH_OF]);
                if path_of(item, PATH as u32, &mut path) >= 0 {
                    let long = (0..).take_while(|&k| *path.add(k) != 0).count();
                    dir = Some(std::ffi::OsString::from_wide(std::slice::from_raw_parts(path, long)).into());
                    CoTaskMemFree(path.cast());
                }
                let release: unsafe extern "system" fn(Object) -> u32 = std::mem::transmute((**item)[RELEASE]);
                release(item);
            }
            let release: unsafe extern "system" fn(Object) -> u32 = std::mem::transmute((**dialog)[RELEASE]);
            release(dialog);
            dir
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The table of functions is the one meant: what is set is read back.
        #[test]
        fn the_dialog_takes_its_options() {
            // SAFETY: as in `pick`; nothing is shown
            unsafe {
                assert!(CoInitializeEx(null(), 2) >= 0);
                let mut dialog: Object = null_mut();
                assert!(CoCreateInstance(&DIALOG, null(), 1, &OPEN_DIALOG, &mut dialog) >= 0);
                let (mut before, mut after) = (0u32, 0u32);
                assert!(call(dialog, GET_OPTIONS, &raw mut before as usize) >= 0);
                assert!(call(dialog, SET_OPTIONS, (before | 0x60) as usize) >= 0);
                assert!(call(dialog, GET_OPTIONS, &raw mut after as usize) >= 0);
                assert_eq!(after, before | 0x60);
                call(dialog, RELEASE, 0);
                CoUninitialize();
            }
        }
    }
}
