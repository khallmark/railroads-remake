//! Single-window UIKit host. UIKit calls these functions on its main thread.
//! One display link survives replacement of the MTKView or GL layer.
use super::{angle::Surface, Clipboard, NativeDisplayData, Request};
use crate::{
    conf::{AppleGfxApi, Conf},
    event::{EventHandler, TouchPhase},
};
use std::{
    cell::RefCell,
    ffi::{c_char, c_void, CString},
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
    surface: Option<Surface>,
    requests: mpsc::Receiver<Request>,
}

thread_local! {
    static START: RefCell<Option<(AppleGfxApi, Factory)>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

extern "C" {
    fn ipad_main(metal: bool, angle: bool, retina: bool);
    fn ipad_replace_view(metal: bool, angle: bool, retina: bool);
    fn ipad_gl_proc(name: *const c_char) -> Option<unsafe extern "C" fn()>;
}

pub unsafe fn run<F>(conf: Conf, f: F)
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    START.with(|slot| *slot.borrow_mut() = Some((conf.platform.apple_gfx_api, Box::new(f))));
    ipad_main(conf.platform.apple_gfx_api == AppleGfxApi::Metal, conf.platform.apple_angle, conf.high_dpi);
}

#[no_mangle]
unsafe extern "C" fn ipad_frame(layer: *mut c_void, width: i32, height: i32, scale: f32) {
    if width <= 0 || height <= 0 {
        return;
    }
    WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let window = slot.get_or_insert_with(|| {
            let (sender, requests) = mpsc::channel();
            let (gfx_api, factory) = START.with(|slot| slot.take().unwrap());
            crate::set_or_replace_display(NativeDisplayData {
                gfx_api,
                view: layer.cast(),
                high_dpi: true,
                dpi_scale: scale,
                ..NativeDisplayData::new(width, height, sender, Box::new(Empty))
            });
            // Metal passes its MTKView, ANGLE passes a CAMetalLayer, and
            // system GL arrives with a current EAGLContext and no layer pointer.
            let surface = if gfx_api == AppleGfxApi::Metal {
                None
            } else if layer.is_null() {
                super::gl::load_gl_funcs(|name| ipad_gl_proc(CString::new(name).unwrap().as_ptr()));
                None
            } else {
                Some(Surface::new(&super::angle_dir().expect("ANGLE frameworks"), layer, 1, 1))
            };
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
        if let Some(surface) = &window.surface {
            surface.present();
        }
    });
}

// Called by the display link after drawFrame/drawRect has returned.
#[no_mangle]
unsafe extern "C" fn ipad_finish_frame() {
    if let Some((conf, factory)) = crate::replacement() {
        if let Some(mut old) = WINDOW.take() {
            old.handler.before_view_replacement();
        }
        let api = conf.platform.apple_gfx_api;
        START.with(|slot| *slot.borrow_mut() = Some((api, factory)));
        ipad_replace_view(api == AppleGfxApi::Metal, conf.platform.apple_angle, conf.high_dpi);
    }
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
