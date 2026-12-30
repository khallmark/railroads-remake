//! The mouse pointer, the original's own (`Assets/Cursors`): a steel arrow with a shine
//! going over it, a bar over a line of text, a watch while a game is loaded and
//! two arrows over what divides a window.

use std::cell::{Cell, RefCell};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Arrow,
    Text,
    Watch,
    Split,
    /// On the edges of a window that can be made larger, and on its corners: down to the right and up.
    SizeH,
    SizeV,
    SizeDown,
    SizeUp,
}

const FILES: [&str; 8] =
    ["Pointer.ani", "Edit.ani", "Waiting.ani", "Split H.ani", "Size H.ani", "Size V.ani", "Size Diagonal 1.ani", "Size Diagonal 2.ani"];

thread_local! {
    static WANTED: Cell<Kind> = const { Cell::new(Kind::Arrow) };
    static POINTERS: RefCell<Option<system::Pointers>> = const { RefCell::new(None) };
}

/// Reads them; those that are not there leave the system's own arrow.
pub fn load(install: &Path) {
    if crate::headless::on() {
        return;
    }
    let folder = smr_game::files::Folder::new(install, "Assets/Cursors");
    POINTERS.set(Some(system::Pointers::new(FILES.map(|name| folder.join(name)))));
}

/// Another one than the arrow, until the end of this frame.
pub fn want(kind: Kind) {
    WANTED.set(kind);
}

/// At the end of a frame.
pub fn show() {
    let kind = WANTED.replace(Kind::Arrow);
    if crate::headless::on() {
        return;
    }
    POINTERS.with_borrow_mut(|p| p.iter_mut().for_each(|p| p.show(kind)));
    crate::screen::hold_pointer();
}

/// The system has them for a window of ours and moves them by itself.
#[cfg(windows)]
mod system {
    use super::{FILES, Kind};
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn LoadCursorFromFileW(file: *const u16) -> isize;
        fn SetClassLongPtrW(window: isize, which: i32, value: isize) -> isize;
        fn GetActiveWindow() -> isize;
        fn GetCursor() -> isize;
        fn SetCursor(cursor: isize) -> isize;
    }

    pub struct Pointers {
        cursors: [isize; FILES.len()],
        shown: Option<Kind>,
    }

    impl Pointers {
        pub fn new(files: [PathBuf; FILES.len()]) -> Self {
            let cursors = files.map(|f| {
                let name: Vec<u16> = f.as_os_str().encode_wide().chain([0]).collect();
                // SAFETY: the name ends with a zero
                unsafe { LoadCursorFromFileW(name.as_ptr()) }
            });
            Self { cursors, shown: None }
        }

        pub fn show(&mut self, kind: Kind) {
            const GCLP_HCURSOR: i32 = -12;
            let cursor = self.cursors[kind as usize];
            if self.shown == Some(kind) || cursor == 0 {
                return;
            }
            // SAFETY: the window is this thread's own, and the cursors stay as long as the program
            unsafe {
                let window = GetActiveWindow();
                if window == 0 {
                    return;
                }
                let before = SetClassLongPtrW(window, GCLP_HCURSOR, cursor);
                // over the window already: it would change with the next move only
                if GetCursor() == before {
                    SetCursor(cursor);
                }
            }
            self.shown = Some(kind);
        }
    }
}

/// Every picture is a cursor of its own; the window library would put its arrow back, so ours is
/// set again every frame.
#[cfg(target_os = "macos")]
mod system {
    use super::{FILES, Kind};
    use macroquad::miniquad::native::apple::{apple_util::str_to_nsstring, frameworks::*};
    use smr_game::ani::Pointer;
    use std::path::PathBuf;

    pub struct Pointers {
        cursors: [Option<(Pointer, Vec<ObjcId>)>; FILES.len()],
    }

    impl Pointers {
        pub fn new(files: [PathBuf; FILES.len()]) -> Self {
            Self {
                cursors: files.map(|f| {
                    let pointer = Pointer::read(&std::fs::read(f).ok()?)?;
                    let cursors = pointer.pictures.iter().map(|p| cursor(p, &pointer)).collect::<Option<_>>()?;
                    Some((pointer, cursors))
                }),
            }
        }

        pub fn show(&mut self, kind: Kind) {
            let Some((pointer, cursors)) = &self.cursors[kind as usize] else { return };
            let cursor = cursors[pointer.at(macroquad::time::get_time())];
            if let Some((at, size)) = crate::screen::pointer()
                && (0..2).all(|k| (0.0..size[k]).contains(&at[k]))
            {
                // SAFETY: the thread of the window; the cursors are never given back
                let () = unsafe { msg_send![cursor, set] };
            }
        }
    }

    fn cursor(picture: &[u8], pointer: &Pointer) -> Option<ObjcId> {
        let (wide, high) = (pointer.wide as i64, pointer.high as i64);
        let (row, eight, four, all) = (wide * 4, 8i64, 4i64, 32i64);
        let none = std::ptr::null_mut::<*mut u8>();
        let hot = NSPoint { x: f64::from(pointer.hot.0), y: f64::from(pointer.hot.1) };
        let size = NSSize { width: wide as f64, height: high as f64 };
        // SAFETY: the picture has `row * high` bytes, and so has the room made for it
        unsafe {
            let colours = str_to_nsstring("NSDeviceRGBColorSpace");
            let dots: ObjcId = msg_send![class!(NSBitmapImageRep), alloc];
            let dots: ObjcId = msg_send![
                dots,
                initWithBitmapDataPlanes: none
                pixelsWide: wide
                pixelsHigh: high
                bitsPerSample: eight
                samplesPerPixel: four
                hasAlpha: YES
                isPlanar: NO
                colorSpaceName: colours
                bytesPerRow: row
                bitsPerPixel: all
            ];
            if dots.is_null() {
                return None;
            }
            let to: *mut u8 = msg_send![dots, bitmapData];
            if to.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(picture.as_ptr(), to, picture.len());
            let image: ObjcId = msg_send![class!(NSImage), alloc];
            let image: ObjcId = msg_send![image, initWithSize: size];
            if image.is_null() {
                return None;
            }
            let () = msg_send![image, addRepresentation: dots];
            let cursor: ObjcId = msg_send![class!(NSCursor), alloc];
            let cursor: ObjcId = msg_send![cursor, initWithImage: image hotSpot: hot];
            (!cursor.is_null()).then_some(cursor)
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    pub struct Pointers;

    impl Pointers {
        pub fn new(_: [std::path::PathBuf; super::FILES.len()]) -> Self {
            Self
        }

        pub fn show(&mut self, _: super::Kind) {}
    }
}
