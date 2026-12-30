//! The window, the screen it is on and the graphics card, for the options.

#[cfg(target_os = "macos")]
use macroquad::miniquad::native::apple::frameworks::*;
use macroquad::miniquad::{gl, window};

/// The most samples a dot can have, for [`card_number`].
pub const MAX_SAMPLES: u32 = 0x8D57;
/// How many it has where one draws now.
pub const SAMPLES: u32 = 0x80A9;

/// Size of the whole screen, in what windows are measured in: dots, on a Mac points.
pub fn size() -> (u32, u32) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        found().unwrap_or(SMALL)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        chosen(found())
    }
}

/// The screen the options compare window sizes with. When Linux cannot ask the display,
/// a large one, so a big screen does not lose sizes from the list.
pub fn for_list() -> (u32, u32) {
    listed(found())
}

/// What the options use: the screen that was found, or 3840x2160 when it was not.
fn listed(found: Option<(u32, u32)>) -> (u32, u32) {
    found.filter(|&(w, h)| w > 0 && h > 0).unwrap_or((3840, 2160))
}

/// A small common screen, used when the display cannot be asked: a first window of 1280x900
/// would be taller than 1366x768.
const SMALL: (u32, u32) = (1366, 768);

/// What the display reports, if it can be asked.
fn found() -> Option<(u32, u32)> {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetSystemMetrics(which: i32) -> i32;
        }
        // SAFETY: asks for two numbers
        let [w, h] = [0, 1].map(|k| unsafe { GetSystemMetrics(k) } as u32);
        Some((w, h))
    }
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGMainDisplayID() -> u32;
            fn CGDisplayPixelsWide(display: u32) -> usize;
            fn CGDisplayPixelsHigh(display: u32) -> usize;
        }
        // SAFETY: asks for two numbers of the display there always is
        unsafe {
            let display = CGMainDisplayID();
            Some((CGDisplayPixelsWide(display) as u32, CGDisplayPixelsHigh(display) as u32))
        }
    }
    #[cfg(target_os = "linux")]
    {
        linux::found()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// The size to use: what was found, or [`SMALL`] when nothing usable was.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn chosen(found: Option<(u32, u32)>) -> (u32, u32) {
    found.filter(|&(w, h)| w > 0 && h > 0).unwrap_or(SMALL)
}

/// Sizes of common screens, for the window.
pub const COMMON: [(u32, u32); 15] = [
    (1024, 768),
    (1152, 864),
    (1280, 720),
    (1280, 800),
    (1280, 960),
    (1280, 1024),
    (1366, 768),
    (1440, 900),
    (1600, 900),
    (1600, 1200),
    (1680, 1050),
    (1920, 1080),
    (1920, 1200),
    (2560, 1440),
    (3840, 2160),
];

/// The window's size on a screen that big: one of [`COMMON`] was picked in the options and stays while
/// the screen holds it; any other leaves room for the frame, the title and the bar at the screen's edge.
pub fn fitting(window: (u32, u32), screen: (u32, u32)) -> (u32, u32) {
    if COMMON.contains(&window) && window.0 <= screen.0 && window.1 <= screen.1 {
        return window;
    }
    let high = if cfg!(target_os = "macos") { 140 } else { 90 };
    (window.0.min(screen.0.saturating_sub(16).max(640)), window.1.min(screen.1.saturating_sub(high).max(480)))
}

/// Size of the window's inside.
pub fn window_size() -> (u32, u32) {
    let (w, h) = window::screen_size();
    let k = if cfg!(target_os = "macos") { window::native_dpi_scale() } else { 1.0 };
    ((w / k).round() as u32, (h / k).round() as u32)
}

pub fn set_window_size((w, h): (u32, u32)) {
    if crate::headless::on() {
        return;
    }
    // a Mac counts the title in
    window::set_window_size(w, h + if cfg!(target_os = "macos") { 28 } else { 0 });
}

/// The window with an inside that big, even beyond the edges of the screen, where Windows would stop it:
/// for pictures to set beside the original's (`--size`).
pub fn stretch((w, h): (u32, u32)) {
    if crate::headless::on() {
        return;
    }
    #[cfg(windows)]
    {
        #[link(name = "opengl32")]
        unsafe extern "system" {
            fn wglGetCurrentDC() -> isize;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn WindowFromDC(dc: isize) -> isize;
            fn GetWindowRect(window: isize, edges: *mut [i32; 4]) -> i32;
            fn SetWindowPos(window: isize, after: isize, x: i32, y: i32, w: i32, h: i32, how: u32) -> i32;
        }
        const NOMOVE_NOZORDER_NOSENDCHANGING: u32 = 0x2 | 0x4 | 0x400;
        let (mut all, mut inside) = ([0; 4], [0; 4]);
        // SAFETY: render thread; the program's own window
        unsafe {
            let window = WindowFromDC(wglGetCurrentDC());
            if GetWindowRect(window, &mut all) != 0 && GetClientRect(window, &mut inside) != 0 {
                let rim = [all[2] - all[0] - inside[2], all[3] - all[1] - inside[3]];
                SetWindowPos(window, 0, 0, 0, w as i32 + rim[0], h as i32 + rim[1], NOMOVE_NOZORDER_NOSENDCHANGING);
            }
        }
    }
    #[cfg(not(windows))]
    set_window_size((w, h));
}

/// What the program prints goes to the console it was started from, if any: Windows does not see to
/// that for a program with a window.
#[cfg(windows)]
pub fn use_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
    }
    const PARENT: u32 = u32::MAX;
    // SAFETY: changes nothing when the parent has no console
    unsafe { AttachConsole(PARENT) };
}

/// The program's own window.
#[cfg(windows)]
pub fn window() -> isize {
    // SAFETY: asks for this thread's own window
    unsafe { GetActiveWindow() }
}

/// Nothing can be dropped on the window: miniquad reads what is dropped as a file, and a folder
/// ends the program.
pub fn take_no_drops() {
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn DragAcceptFiles(window: isize, accept: i32);
        }
        #[link(name = "opengl32")]
        unsafe extern "system" {
            fn wglGetCurrentDC() -> isize;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn WindowFromDC(dc: isize) -> isize;
        }
        // SAFETY: render thread; the program's own window
        unsafe { DragAcceptFiles(WindowFromDC(wglGetCurrentDC()), 0) };
    }
}

/// The program's window is the one in front (elsewhere than on Windows and a Mac it always is).
pub fn in_front() -> bool {
    #[cfg(windows)]
    // SAFETY: asks for this thread's own window
    return unsafe { GetActiveWindow() != 0 };
    #[cfg(target_os = "macos")]
    // SAFETY: the thread of the window
    unsafe {
        let app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
        let active: BOOL = msg_send![app, isActive];
        active != NO
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    true
}

/// Out of the task bar or the Dock, with the window in front; `false`: it was not there.
pub fn restore() -> bool {
    if crate::headless::on() {
        return false;
    }
    #[cfg(windows)]
    {
        #[link(name = "opengl32")]
        unsafe extern "system" {
            fn wglGetCurrentDC() -> isize;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn WindowFromDC(dc: isize) -> isize;
            fn IsIconic(window: isize) -> i32;
            fn ShowWindow(window: isize, how: i32) -> i32;
        }
        const RESTORE: i32 = 9;
        // SAFETY: render thread; the program's own window
        unsafe {
            let window = WindowFromDC(wglGetCurrentDC());
            let small = IsIconic(window) != 0;
            if small {
                ShowWindow(window, RESTORE);
            }
            small
        }
    }
    #[cfg(target_os = "macos")]
    // SAFETY: the thread of the window
    unsafe {
        let app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
        let windows: ObjcId = msg_send![app, windows];
        let window: ObjcId = msg_send![windows, firstObject];
        let small: BOOL = msg_send![window, isMiniaturized];
        if small != NO {
            let () = msg_send![window, deminiaturize: window];
        }
        small != NO
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

/// Where the pointer is in the window, right and down, and how large the window's inside is. It may
/// be outside; nothing while the window is not in front.
pub fn pointer() -> Option<([f32; 2], [f32; 2])> {
    if crate::headless::on() {
        return None;
    }
    if crate::monkey::on() {
        return crate::monkey::pointer();
    }
    #[cfg(windows)]
    {
        let (_, at, size) = place()?;
        Some((at.map(|v| v as f32), size.map(|v| v as f32)))
    }
    #[cfg(target_os = "macos")]
    // SAFETY: the thread of the window
    unsafe {
        let app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
        let window: ObjcId = msg_send![app, keyWindow];
        if window.is_null() || !in_front() {
            return None;
        }
        // in points from the bottom left; the title is above the window's inside
        let at: NSPoint = msg_send![window, mouseLocationOutsideOfEventStream];
        let (w, h) = window_size();
        Some(([at.x as f32, h as f32 - at.y as f32], [w as f32, h as f32]))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    Some((macroquad::input::mouse_position().into(), [window::screen_size().0, window::screen_size().1]))
}

/// The edges of the window the pointer is at or past, right and down: -1, 0 or 1 each
/// (in a window the map scrolls on while the pointer is outside).
pub fn edges() -> [f32; 2] {
    let Some((at, size)) = pointer().filter(|_| !*crate::script::ON) else { return [0.0; 2] };
    [0, 1].map(|k| {
        if at[k] < 1.0 {
            -1.0
        } else if at[k] >= size[k] - 1.0 {
            1.0
        } else {
            0.0
        }
    })
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetActiveWindow() -> isize;
    fn GetCursorPos(at: *mut [i32; 2]) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn ScreenToClient(window: isize, at: *mut [i32; 2]) -> i32;
    fn ClientToScreen(window: isize, at: *mut [i32; 2]) -> i32;
    fn GetClientRect(window: isize, edges: *mut [i32; 4]) -> i32;
}

/// The window, the pointer in it and the size of its inside, in dots.
#[cfg(windows)]
fn place() -> Option<(isize, [i32; 2], [i32; 2])> {
    let (mut at, mut edges) = ([0; 2], [0; 4]);
    // SAFETY: writes two and four numbers
    unsafe {
        let window = GetActiveWindow();
        let known =
            window != 0 && GetCursorPos(&mut at) != 0 && ScreenToClient(window, &mut at) != 0 && GetClientRect(window, &mut edges) != 0;
        (known && edges[2] > 1 && edges[3] > 1).then_some((window, at, [edges[2], edges[3]]))
    }
}

/// In full screen the pointer does not go on to another screen.
pub fn hold_pointer() {
    if crate::headless::on() {
        return;
    }
    #[cfg(windows)]
    if FULL.get()
        && let Some((window, at, size)) = place()
    {
        let mut to = [0, 1].map(|k: usize| at[k].clamp(0, size[k] - 1));
        if to != at {
            // SAFETY: moves the pointer into the program's own window
            unsafe {
                ClientToScreen(window, &mut to);
                SetCursorPos(to[0], to[1]);
            }
        }
    }
}

thread_local!(static FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Actual drawable dimensions, including Retina backing pixels.
pub fn pixels() -> (u32, u32) {
    let (w, h) = window::screen_size();
    (w as u32, h as u32)
}

pub const SCALES: [u16; 12] = [0, 75, 100, 110, 125, 150, 175, 200, 225, 250, 275, 300];

fn scale((w, h): (u32, u32), percent: u16) -> f32 {
    // Keep fixed-size dialogs accessible. Auto targets a comfortable HUD on
    // large displays and preserves the original layout on small windows.
    let fit = (w as f32 / 1024.0).min(h as f32 / 768.0);
    let wanted = if percent == 0 { (w as f32 / 1280.0).min(h as f32 / 800.0).clamp(1.0, 3.0) } else { percent as f32 / 100.0 };
    wanted.min(fit).max(0.625)
}

#[test]
fn scale_respects_fixed_dialogs() {
    assert_eq!(scale((1728, 1117), 0), 1.35);
    assert_eq!(scale((1280, 900), 100), 1.0);
    assert_eq!(scale((1024, 768), 200), 1.0);
    assert_eq!(scale((3456, 2234), 0), 2.7);
    assert_eq!(scale((640, 480), 0), 0.625);
}

pub fn ui_scale(percent: u16) -> f32 {
    let (w, h) = window::screen_size();
    let dpi = window::native_dpi_scale();
    scale(((w / dpi) as u32, (h / dpi) as u32), percent)
}

/// Apply settings each frame so resizes and display changes update layout.
pub fn fill(full: bool, window: (u32, u32), percent: u16) {
    if crate::headless::on() {
        return;
    }
    window::set_ui_scale(if crate::monkey::on() { 1.0 } else { ui_scale(percent) });
    if FULL.replace(full) != full {
        window::set_fullscreen(full);
        // on Windows it would keep the size of the screen
        if cfg!(windows) && !full {
            set_window_size(fitting(window, size()));
        }
    }
}

/// One of the card's numbers.
pub fn card_number(which: u32) -> i32 {
    let mut n = 0;
    // SAFETY: render thread; writes one number
    unsafe { gl::glGetIntegerv(which, &mut n) };
    n
}

/// The graphics card and the version of its driver.
pub fn card() -> (String, String) {
    const GL_RENDERER: u32 = 0x1F01;
    let read = |what| {
        // SAFETY: render thread; the driver's own string, which stays
        let s = unsafe { gl::glGetString(what) };
        if s.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(s.cast()) }.to_string_lossy().into_owned() }
    };
    card_details(read(GL_RENDERER), &read(gl::GL_VERSION))
}

fn card_details(renderer: String, version: &str) -> (String, String) {
    // ANGLE wraps the GPU name in vendor and OS build information that
    // overflows the Graphics panel. The full renderer stays in the startup log.
    if let Some((_, details)) = renderer.split_once("ANGLE Metal Renderer: ") {
        let gpu = details.split(',').next().unwrap_or_default().trim_end_matches(')');
        let angle = version.split_once("ANGLE ").and_then(|(_, v)| v.split_whitespace().next());
        let driver = angle.map_or_else(|| "ANGLE".into(), |v| format!("ANGLE {}", v.trim_end_matches([')', ','])));
        return (format!("{gpu} (Metal)"), driver);
    }
    (renderer, driver(version))
}

/// The driver's own number, the last in what it says of its OpenGL.
fn driver(version: &str) -> String {
    version.split_whitespace().rfind(|w| w.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(version).into()
}

/// Linux: the default X screen, loaded the way miniquad loads libX11. None if there is no display.
#[cfg(target_os = "linux")]
mod linux {
    use macroquad::miniquad::native::module::Module;
    use std::ffi::{c_char, c_int, c_void};

    pub fn found() -> Option<(u32, u32)> {
        let lib = Module::load("libX11.so").or_else(|_| Module::load("libX11.so.6")).ok()?;
        // SAFETY: these are the Xlib functions of those names; a missing display returns null
        unsafe {
            let open: unsafe extern "C" fn(*const c_char) -> *mut c_void = lib.get_symbol("XOpenDisplay").ok()?;
            let close: unsafe extern "C" fn(*mut c_void) -> c_int = lib.get_symbol("XCloseDisplay").ok()?;
            let default_screen: unsafe extern "C" fn(*mut c_void) -> c_int = lib.get_symbol("XDefaultScreen").ok()?;
            let width: unsafe extern "C" fn(*mut c_void, c_int) -> c_int = lib.get_symbol("XDisplayWidth").ok()?;
            let height: unsafe extern "C" fn(*mut c_void, c_int) -> c_int = lib.get_symbol("XDisplayHeight").ok()?;
            let display = open(std::ptr::null());
            if display.is_null() {
                return None;
            }
            let screen = default_screen(display);
            let (w, h) = (width(display, screen), height(display, screen));
            close(display);
            (w > 0 && h > 0).then_some((w as u32, h as u32))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fitting;

    #[test]
    fn drivers_tell_their_version_last() {
        for (all, own) in [
            ("3.3.0 - Build 27.20.100.8681", "27.20.100.8681"),
            ("3.3.0 NVIDIA 551.23", "551.23"),
            ("4.1 Metal - 88", "88"),
            ("4.6.0 Compatibility Profile Context 24.1.1.240110", "24.1.1.240110"),
        ] {
            assert_eq!(super::driver(all), own);
        }
    }

    #[test]
    fn angle_metal_fits_the_graphics_panel() {
        let card = "ANGLE (Apple, ANGLE Metal Renderer: Apple M2 Max, Version 27.4 (Build 26D5036g))";
        assert_eq!(
            super::card_details(card.into(), "OpenGL ES 3.0 (ANGLE 2.1 git hash: abc)"),
            ("Apple M2 Max (Metal)".into(), "ANGLE 2.1".into())
        );
        assert_eq!(super::card_details("Apple M2 Max".into(), "4.1 Metal - 88"), ("Apple M2 Max".into(), "88".into()));
    }

    #[test]
    fn a_window_fits_the_screen() {
        // the first one, on a large screen and on small ones
        assert_eq!(fitting((1280, 900), (1920, 1080)), (1280, 900));
        let small = fitting((1280, 900), (1024, 768));
        assert!(small.0 < 1024 && small.1 < 768 - 60, "{small:?}");
        assert!(fitting((1280, 900), (1440, 900)).1 < 900 - 60);
        // the same the next time
        assert_eq!(fitting(small, (1024, 768)), small);
        // one that was picked stays, but not on a smaller screen
        assert_eq!(fitting((1920, 1080), (1920, 1080)), (1920, 1080));
        assert!(fitting((1920, 1080), (1366, 768)).0 < 1366);
    }

    #[test]
    fn a_screen_that_cannot_be_asked_is_a_small_one() {
        assert_eq!(super::chosen(None), (1366, 768));
        assert_eq!(super::chosen(Some((0, 0))), (1366, 768));
        assert_eq!(super::chosen(Some((1920, 1080))), (1920, 1080));
        assert_eq!(super::chosen(Some((1366, 768))), (1366, 768));
        // the first window on that fallback is no taller than a 1366x768 screen
        let first = fitting((1280, 900), super::chosen(None));
        assert!(first.0 <= 1366 && first.1 <= 768, "{first:?}");
        // the options keep large sizes when the display is unknown
        let listed = super::listed(None);
        assert_eq!(listed, (3840, 2160));
        assert!(super::COMMON.iter().any(|&s| s == (1920, 1080) && s.0 <= listed.0 && s.1 <= listed.1));
        assert_eq!(super::listed(Some((1366, 768))), (1366, 768));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn asking_linux_for_the_screen_does_not_crash() {
        let _ = super::size();
        let _ = super::for_list();
    }
}
