//! Single-window UIKit host. UIKit calls these functions on its main thread.
//! Keep Miniquad's GL backend so the existing ES shaders and depth passes use ANGLE.
use super::{angle::Surface, Clipboard, NativeDisplayData, Request};
use crate::{
    conf::Conf,
    event::{EventHandler, TouchPhase},
};
use std::{
    cell::RefCell,
    ffi::{c_char, c_void, CStr},
    sync::mpsc,
};

struct Empty;
impl Clipboard for Empty {
    fn get(&mut self) -> Option<String> {
        None
    }
    fn set(&mut self, _: &str) {}
}

type Factory = Box<dyn FnOnce() -> Box<dyn EventHandler>>;
struct Window {
    handler: Box<dyn EventHandler>,
    surface: Surface,
    requests: mpsc::Receiver<Request>,
}

thread_local! {
    static START: RefCell<Option<Factory>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

extern "C" {
    fn ipad_main();
}

pub unsafe fn run<F>(_: Conf, f: F)
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    START.with(|slot| *slot.borrow_mut() = Some(Box::new(f)));
    ipad_main();
}

#[no_mangle]
unsafe extern "C" fn ipad_frame(layer: *mut c_void, frameworks: *const c_char, width: i32, height: i32, scale: f32) {
    use std::os::unix::ffi::OsStrExt;
    if width <= 0 || height <= 0 {
        return;
    }
    WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let window = slot.get_or_insert_with(|| {
            let (sender, requests) = mpsc::channel();
            crate::set_display(NativeDisplayData {
                high_dpi: true,
                dpi_scale: scale,
                ..NativeDisplayData::new(width, height, sender, Box::new(Empty))
            });
            let path = std::ffi::OsStr::from_bytes(CStr::from_ptr(frameworks).to_bytes());
            let surface = Surface::new(path.as_ref(), layer, 1, 1);
            let factory = START.with(|slot| slot.take().unwrap());
            Window { handler: factory(), surface, requests }
        });
        let resized = {
            let mut d = crate::native_display().lock().unwrap();
            let changed = (d.screen_width, d.screen_height, d.dpi_scale) != (width, height, scale);
            d.screen_width = width;
            d.screen_height = height;
            d.dpi_scale = scale;
            changed
        };
        if resized {
            window.handler.resize_event(width as f32, height as f32);
        }
        while window.requests.try_recv().is_ok() {}
        window.handler.update();
        window.handler.draw();
        window.surface.present();
    });
}

#[no_mangle]
extern "C" fn ipad_touch(id: u64, phase: i32, x: f32, y: f32) {
    let phase = match phase {
        0 => TouchPhase::Started,
        1 => TouchPhase::Moved,
        3 => TouchPhase::Ended,
        _ => TouchPhase::Cancelled,
    };
    WINDOW.with(|slot| {
        if let Some(w) = slot.borrow_mut().as_mut() {
            w.handler.touch_event(phase, id, x, y);
        }
    })
}

pub fn log(message: &str) {
    eprintln!("{}", message);
}
pub fn load_file<F: Fn(crate::fs::Response) + 'static>(path: &str, on_loaded: F) {
    on_loaded(std::fs::read(path).map_err(Into::into))
}
