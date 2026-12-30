//! MacOs implementation is basically a mix between
//! sokol_app's objective C code and Makepad's (<https://github.com/makepad/makepad/blob/live/platform/src/platform/apple>)
//! platform implementation
//!
use {
    crate::{
        conf::{AppleGfxApi, Icon},
        event::{EventHandler, MouseButton},
        native::{
            apple::{apple_util::*, frameworks::*},
            gl, NativeDisplayData, Request,
        },
        native_display, CursorIcon,
    },
    std::{
        collections::HashMap,
        os::raw::c_void,
        sync::{
            Condvar, Mutex,
            mpsc::Receiver,
        },
        time::{Duration, Instant},
    },
};

pub struct MacosDisplay {
    window: ObjcId,
    view: ObjcId,
    gl_context: ObjcId,
    angle: Option<super::angle::Surface>,
    display_link: ObjcId,

    fullscreen: bool,
    hidden: bool,
    windowed: Option<(NSRect, u64, u64)>,
    occluded: bool,
    // [NSCursor hide]/unhide calls should be balanced
    // hide/hide/unhide will keep cursor hidden
    // so need to keep internal cursor state to avoid problems from
    // unbalanced show_mouse() calls
    cursor_shown: bool,
    current_cursor: CursorIcon,
    cursor_grabbed: bool,
    cursors: HashMap<CursorIcon, ObjcId>,
    gfx_api: crate::conf::AppleGfxApi,

    event_handler: Option<Box<dyn EventHandler>>,
    f: Option<Box<dyn 'static + FnOnce() -> Box<dyn EventHandler>>>,
    modifiers: Modifiers,
    native_requests: Receiver<Request>,
    update_requested: bool,
    last_paint_start_time: Instant,
}

impl MacosDisplay {
    fn set_cursor_grab(&mut self, window: *mut Object, grab: bool) {
        if grab == self.cursor_grabbed {
            return;
        }

        self.cursor_grabbed = grab;

        unsafe {
            if grab {
                self.move_mouse_inside_window(window);
                CGAssociateMouseAndMouseCursorPosition(false);
                let () = msg_send![class!(NSCursor), hide];
            } else {
                let () = msg_send![class!(NSCursor), unhide];
                CGAssociateMouseAndMouseCursorPosition(true);
            }
        }
    }
    fn show_mouse(&mut self, show: bool) {
        if show && !self.cursor_shown {
            unsafe {
                let () = msg_send![class!(NSCursor), unhide];
            }
        }
        if !show && self.cursor_shown {
            unsafe {
                let () = msg_send![class!(NSCursor), hide];
            }
        }
        self.cursor_shown = show;
    }
    fn set_mouse_cursor(&mut self, cursor: crate::CursorIcon) {
        if self.current_cursor != cursor {
            self.current_cursor = cursor;
            unsafe {
                let _: () = msg_send![
                    self.window,
                    invalidateCursorRectsForView: self.view
                ];
            }
        }
    }
    fn set_window_size(&mut self, new_width: u32, new_height: u32) {
        let mut frame: NSRect = unsafe { msg_send![self.window, frame] };
        frame.origin.y += frame.size.height;
        frame.origin.y -= new_height as f64;
        frame.size = NSSize {
            width: new_width as f64,
            height: new_height as f64,
        };
        let () = unsafe { msg_send![self.window, setFrame:frame display:true animate:true] };
    }
    fn set_fullscreen(&mut self, fullscreen: bool) {
        if self.fullscreen != fullscreen {
            self.fullscreen = fullscreen;
            unsafe {
                let app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
                if fullscreen {
                    // A native fullscreen Space reserves the entire camera strip.
                    // A borderless, resizable window remains key and uses the panel.
                    let screen: ObjcId = msg_send![self.window, screen];
                    if screen == nil {
                        self.fullscreen = false;
                        return;
                    }
                    let frame: NSRect = msg_send![screen, frame];
                    self.windowed = Some((
                        msg_send![self.window, frame],
                        msg_send![self.window, styleMask],
                        msg_send![app, presentationOptions],
                    ));
                    // NSApplicationPresentationAutoHideDock | AutoHideMenuBar
                    let () = msg_send![app, setPresentationOptions: 5u64];
                    let style = NSWindowStyleMask::NSResizableWindowMask as u64;
                    let () = msg_send![self.window, setStyleMask: style];
                    let () = msg_send![self.window, setFrame:frame display:YES];
                } else if let Some((frame, style, presentation)) = self.windowed.take() {
                    let () = msg_send![app, setPresentationOptions: presentation];
                    let () = msg_send![self.window, setStyleMask: style];
                    let () = msg_send![self.window, setFrame:frame display:YES];
                } else {
                    let () = msg_send![self.window, toggleFullScreen: nil];
                }
            }
        }
    }
    fn clipboard_get(&mut self) -> Option<String> {
        unsafe {
            let pasteboard: ObjcId = msg_send![class!(NSPasteboard), generalPasteboard];
            let content: ObjcId = msg_send![pasteboard, stringForType: NSStringPboardType];
            let string = nsstring_to_string(content);
            if string.is_empty() {
                return None;
            }
            Some(string)
        }
    }
    fn clipboard_set(&mut self, data: &str) {
        let str: ObjcId = str_to_nsstring(data);
        unsafe {
            let pasteboard: ObjcId = msg_send![class!(NSPasteboard), generalPasteboard];
            let () = msg_send![pasteboard, clearContents];
            let arr: ObjcId = msg_send![class!(NSArray), arrayWithObject: str];
            let () = msg_send![pasteboard, writeObjects: arr];
        }
    }

    pub fn context(&mut self) -> Option<&mut dyn EventHandler> {
        let event_handler = self.event_handler.as_deref_mut()?;

        Some(event_handler)
    }

    // When the command key is pressed (super key), macOS swallows all key up events.
    fn generate_swallowed_key_events(&mut self, event: ObjcId) {
        let event_type: u64 = unsafe { msg_send![event, type] };
        if event_type == NSEventType::NSKeyUp as u64 {
            let mods = get_event_key_modifier(event);
            if mods.logo {
                if let Some(key) = get_event_keycode(event) {
                    if let Some(event_handler) = self.context() {
                        event_handler.key_up_event(key, mods);
                    }
                }
            }
        }
    }
}

impl MacosDisplay {
    fn transform_mouse_point(&self, point: &NSPoint) -> (f32, f32) {
        let d = native_display().lock().unwrap();
        let new_x = point.x as f32 * d.dpi_scale;
        let new_y = d.screen_height as f32 - (point.y as f32 * d.dpi_scale) - 1.;

        (new_x, new_y)
    }

    fn move_mouse_inside_window(&self, _window: *mut Object) {
        unsafe {
            // Use the drawable/content view, not the outer NSWindow frame.
            // NSWindow frame includes titlebar/borders and uses AppKit's bottom-left
            // screen coordinate system. CGWarpMouseCursorPosition expects CoreGraphics
            // screen coordinates, whose Y axis is flipped.
            let bounds: NSRect = msg_send![self.view, bounds];

            let center_in_view = NSPoint {
                x: bounds.origin.x + bounds.size.width * 0.5,
                y: bounds.origin.y + bounds.size.height * 0.5,
            };

            let center_in_window: NSPoint = msg_send![
                self.view,
                convertPoint: center_in_view
                toView: nil
            ];

            let center_rect = NSRect {
                origin: center_in_window,
                size: NSSize {
                    width: 0.0,
                    height: 0.0,
                },
            };

            let center_on_screen: NSRect = msg_send![
                self.window,
                convertRectToScreen: center_rect
            ];

            // AppKit screen coordinates are bottom-left origin.
            // CoreGraphics cursor warp coordinates are top-left origin.
            let main_screen: ObjcId = msg_send![class!(NSScreen), mainScreen];
            let main_screen_frame: NSRect = msg_send![main_screen, frame];

            let point = NSPoint {
                x: center_on_screen.origin.x,
                y: main_screen_frame.size.height - center_on_screen.origin.y,
            };

            CGWarpMouseCursorPosition(point);
        }
    }

    unsafe fn update_dimensions(&mut self) -> Option<(i32, i32)> {
        if self.hidden {
            return None;
        }
        let mut d = native_display().lock().unwrap();
        unsafe {
            if self.gl_context != nil {
                msg_send_![self.gl_context, update];
            }
        }
        if d.high_dpi {
            let dpi_scale: f64 = msg_send![self.window, backingScaleFactor];
            d.dpi_scale = dpi_scale as f32;
            if self.angle.is_some() {
                let layer: ObjcId = msg_send![self.view, layer];
                let () = msg_send![layer, setContentsScale: dpi_scale];
            }
        } else {
            let bounds: NSRect = msg_send![self.view, bounds];
            let backing_size: NSSize = msg_send![self.view, convertSizeToBacking: NSSize {width: bounds.size.width, height: bounds.size.height}];

            d.dpi_scale = (backing_size.width / bounds.size.width) as f32;
        }

        let bounds: NSRect = msg_send![self.view, bounds];
        let screen_width = (bounds.size.width as f32 * d.dpi_scale) as i32;
        let screen_height = (bounds.size.height as f32 * d.dpi_scale) as i32;

        let dim_changed = screen_width != d.screen_width || screen_height != d.screen_height;

        d.screen_width = screen_width;
        d.screen_height = screen_height;

        if dim_changed {
            Some((screen_width, screen_height))
        } else {
            None
        }
    }

    fn process_request(&mut self, request: Request) {
        use Request::*;
        if self.hidden {
            match request {
                ScheduleUpdate => self.update_requested = true,
                SetWindowSize {
                    new_width,
                    new_height,
                } => {
                    let mut d = native_display().lock().unwrap();
                    d.screen_width = new_width as i32;
                    d.screen_height = new_height as i32;
                }
                _ => {}
            }
            return;
        }
        match request {
            ScheduleUpdate => {
                self.update_requested = true;
            }
            SetCursorGrab(grab) => self.set_cursor_grab(self.window, grab),
            ShowMouse(show) => self.show_mouse(show),
            SetMouseCursor(icon) => self.set_mouse_cursor(icon),
            SetWindowSize {
                new_width,
                new_height,
            } => self.set_window_size(new_width as _, new_height as _),
            SetFullscreen(fullscreen) => self.set_fullscreen(fullscreen),
            SetWindowPosition { .. } => {
                eprintln!("Not implemented for macos");
            }
            ShowKeyboard(..) => {
                // Not applicable on macOS desktop
            }
            SetImePosition { .. } => {
                // IME position control not implemented for macOS yet
            }
            SetImeEnabled(..) => {
                // IME enable/disable not implemented for macOS yet
            }
        }
    }
}

#[derive(Default)]
struct Modifiers {
    left_shift: bool,
    right_shift: bool,
    left_control: bool,
    right_control: bool,
    left_alt: bool,
    right_alt: bool,
    left_command: bool,
    right_command: bool,
}

impl Modifiers {
    const NS_RIGHT_SHIFT_KEY_MASK: u64 = 0x020004;
    const NS_LEFT_SHIFT_KEY_MASK: u64 = 0x020002;
    const NS_RIGHT_COMMAND_KEY_MASK: u64 = 0x100010;
    const NS_LEFT_COMMAND_KEY_MASK: u64 = 0x100008;
    const NS_RIGHT_ALTERNATE_KEY_MASK: u64 = 0x080040;
    const NS_LEFT_ALTERNATE_KEY_MASK: u64 = 0x080020;
    const NS_RIGHT_CONTROL_KEY_MASK: u64 = 0x042000;
    const NS_LEFT_CONTROL_KEY_MASK: u64 = 0x040001;

    pub fn new(flags: u64) -> Self {
        Self {
            left_shift: flags & Self::NS_LEFT_SHIFT_KEY_MASK == Self::NS_LEFT_SHIFT_KEY_MASK,
            right_shift: flags & Self::NS_RIGHT_SHIFT_KEY_MASK == Self::NS_RIGHT_SHIFT_KEY_MASK,
            left_alt: flags & Self::NS_LEFT_ALTERNATE_KEY_MASK == Self::NS_LEFT_ALTERNATE_KEY_MASK,
            right_alt: flags & Self::NS_RIGHT_ALTERNATE_KEY_MASK
                == Self::NS_RIGHT_ALTERNATE_KEY_MASK,
            left_control: flags & Self::NS_LEFT_CONTROL_KEY_MASK == Self::NS_LEFT_CONTROL_KEY_MASK,
            right_control: flags & Self::NS_RIGHT_CONTROL_KEY_MASK
                == Self::NS_RIGHT_CONTROL_KEY_MASK,
            left_command: flags & Self::NS_LEFT_COMMAND_KEY_MASK == Self::NS_LEFT_COMMAND_KEY_MASK,
            right_command: flags & Self::NS_RIGHT_COMMAND_KEY_MASK
                == Self::NS_RIGHT_COMMAND_KEY_MASK,
        }
    }
}

fn get_app_payload() -> &'static mut MacosDisplay {
    unsafe {
        let d = native_display().lock().unwrap();
        let ptr: *mut c_void = *(*d.view).get_ivar("display_ptr");
        &mut *(ptr as *mut MacosDisplay)
    }
}

// Called when the application is requested to quit. Sends out the quit_requested event.
// Returns true if the quit was ordered, false if the quit was canceled.
fn handle_quit(payload: &mut MacosDisplay) -> bool {
    // only give user-code a chance to intervene when quit wasn't already called
    if !native_display().lock().unwrap().quit_ordered {
        native_display().lock().unwrap().quit_requested = true;
        if let Some(event_handler) = payload.context() {
            event_handler.quit_requested_event();
        }

        // // user code hasn't intervened, quit the app
        if native_display().lock().unwrap().quit_requested {
            native_display().lock().unwrap().quit_ordered = true;
        }
    }
    native_display().lock().unwrap().quit_ordered
}

pub fn define_app_delegate() -> *const Class {
    extern "C" fn application_did_update(this: &mut Object, _: Sel, _: ObjcId) {
        unsafe {
            let activated: bool = *this.get_ivar("activated");
            if !activated {
                this.set_ivar("activated", true);
                let ns_app: ObjcId = msg_send![class!(NSRunningApplication), currentApplication];
                let options =
                    NSApplicationActivationOptions::NSApplicationActivateIgnoringOtherApps;
                msg_send_![ns_app, activateWithOptions: options];
            }
        }
    }

    extern "C" fn application_should_terminate(_this: &mut Object, _: Sel, _: ObjcId) -> u64 {
        let payload = get_app_payload();
        if handle_quit(payload) {
            NSApplicationTerminateReply::NSApplicationTerminateNow as u64
        } else {
            NSApplicationTerminateReply::NSApplicationTerminateCancel as u64
        }
    }

    let superclass = class!(NSObject);
    let mut decl = ClassDecl::new("NSAppDelegate", superclass).unwrap();
    unsafe {
        decl.add_method(
            sel!(applicationShouldTerminate:),
            application_should_terminate as extern "C" fn(&mut Object, Sel, ObjcId) -> u64,
        );
        decl.add_method(
            sel!(applicationShouldTerminateAfterLastWindowClosed:),
            yes1 as extern "C" fn(&Object, Sel, ObjcId) -> BOOL,
        );
        decl.add_method(
            sel!(applicationDidUpdate:),
            application_did_update as extern "C" fn(&mut Object, Sel, ObjcId),
        );
    }

    decl.add_ivar::<bool>("activated");
    decl.register()
}

pub fn define_cocoa_window_delegate() -> *const Class {
    extern "C" fn window_should_close(this: &Object, _: Sel, _: ObjcId) -> BOOL {
        let payload = get_window_payload(this);

        unsafe {
            let capture_manager = msg_send_![class![MTLCaptureManager], sharedCaptureManager];
            msg_send_![capture_manager, stopCapture];
        }

        if handle_quit(payload) {
            YES
        } else {
            NO
        }
    }

    extern "C" fn window_did_resize(this: &Object, _: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        if let Some((w, h)) = unsafe { payload.update_dimensions() } {
            if let Some(event_handler) = payload.context() {
                event_handler.resize_event(w as _, h as _);
            }
        }
    }

    extern "C" fn window_did_move(this: &Object, _: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        if payload.gl_context.is_null() {
            // Startup: the gl_context has not yet been created.
            return;
        }
        if let Some(event_handler) = payload.context() {
            event_handler.window_minimized_event();
        }
        unsafe {
            msg_send_![payload.gl_context, update];
        }
    }

    extern "C" fn window_did_change_screen(this: &Object, _: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        unsafe { match_display_rate(payload.window, payload.display_link) };
        if let Some((w, h)) = unsafe { payload.update_dimensions() } {
            if let Some(event_handler) = payload.context() {
                event_handler.resize_event(w as _, h as _);
            }
        }
    }
    extern "C" fn window_did_enter_fullscreen(this: &Object, _: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        payload.fullscreen = true;
    }
    extern "C" fn window_did_exit_fullscreen(this: &Object, _: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        payload.fullscreen = false;
    }
    extern "C" fn window_did_change_occlusion_state(this: &Object, _: Sel, _: ObjcId) {
        unsafe {
            let payload = get_window_payload(this);
            let responds: bool = msg_send![payload.window, respondsToSelector:sel!(occlusionState)];
            if responds {
                let state: u64 = msg_send![payload.window, occlusionState];
                payload.occluded = state & NSWindowOcclusionStateVisible == 0;
            }
        }
    }
    extern "C" fn window_did_become_key(this: &Object, _: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        if let Some(event_handler) = payload.context() {
            event_handler.window_restored_event();
        }
    }
    extern "C" fn window_did_resign_key(this: &Object, _: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        if let Some(event_handler) = payload.context() {
            event_handler.window_minimized_event();
        }
    }

    let superclass = class!(NSObject);
    let mut decl = ClassDecl::new("RenderWindowDelegate", superclass).unwrap();

    // Add callback methods
    unsafe {
        decl.add_method(
            sel!(windowShouldClose:),
            window_should_close as extern "C" fn(&Object, Sel, ObjcId) -> BOOL,
        );

        decl.add_method(
            sel!(windowDidResize:),
            window_did_resize as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(windowDidMove:),
            window_did_move as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(windowDidChangeScreen:),
            window_did_change_screen as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(windowDidEnterFullScreen:),
            window_did_enter_fullscreen as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(windowDidExitFullScreen:),
            window_did_exit_fullscreen as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(windowDidChangeOcclusionState:),
            window_did_change_occlusion_state as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(windowDidBecomeKey:),
            window_did_become_key as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(windowDidResignKey:),
            window_did_resign_key as extern "C" fn(&Object, Sel, ObjcId),
        );
    }
    // Store internal state as user data
    decl.add_ivar::<*mut c_void>("display_ptr");

    decl.register()
}

unsafe fn get_proc_address(name: *const u8) -> Option<unsafe extern "C" fn()> {
    mod libc {
        use std::ffi::{c_char, c_int, c_void};

        pub const RTLD_LAZY: c_int = 1;
        extern "C" {
            pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
            pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }
    }
    static mut OPENGL: *mut std::ffi::c_void = std::ptr::null_mut();

    if OPENGL.is_null() {
        OPENGL = libc::dlopen(
            b"/System/Library/Frameworks/OpenGL.framework/Versions/Current/OpenGL\0".as_ptr() as _,
            libc::RTLD_LAZY,
        );
    }

    assert!(!OPENGL.is_null());

    let symbol = libc::dlsym(OPENGL, name as _);
    if symbol.is_null() {
        return None;
    }
    Some(unsafe { std::mem::transmute_copy(&symbol) })
}

// Preserve ordinary wheel input for lists and non-game users. The map
// consumes these point deltas separately, suppressing wheel zoom on the
// same frame. Momentum has no counterpart on the touch screen.
#[derive(Default, Copy, Clone)]
pub struct Trackpad {
    pub scroll: bool,
    pub x: f32,
    pub y: f32,
    pub magnification: f32,
}
impl Trackpad {
    fn precise_scroll(&mut self, dx: f32, dy: f32, phase: u64, momentum: u64, inverted: bool) {
        // Some high-resolution mouse wheels are precise but have no gesture phases.
        if phase == 0 && momentum == 0 {
            return;
        }
        self.scroll = true;
        if momentum == 0 {
            // Match finger travel with either Natural Scrolling preference.
            let sign = if inverted { 1.0 } else { -1.0 };
            self.x += dx * sign;
            self.y -= dy * sign;
        }
    }
}

#[test]
fn precise_mouse_wheel_and_trackpad_momentum_do_not_orbit() {
    let mut pad = Trackpad::default();
    pad.precise_scroll(0., 15., 0, 0, true);
    assert!(!pad.scroll);
    pad.precise_scroll(2., -3., 4, 0, true);
    pad.precise_scroll(-2., 3., 4, 0, false);
    pad.precise_scroll(5., 9., 0, 4, true);
    assert!(pad.scroll);
    assert_eq!((pad.x, pad.y), (4., 6.));
}

thread_local! {
    static TRACKPAD: std::cell::Cell<Trackpad> = std::cell::Cell::new(Trackpad::default());
}
pub fn take_trackpad() -> Trackpad {
    TRACKPAD.take()
}

// Methods shared by Metal and OpenGL views.
unsafe fn view_base_decl(decl: &mut ClassDecl) {
    extern "C" fn mouse_moved(this: &Object, _sel: Sel, event: ObjcId) {
        let payload = get_window_payload(this);

        unsafe {
            if payload.cursor_grabbed {
                let dx: f64 = msg_send!(event, deltaX);
                let dy: f64 = msg_send!(event, deltaY);
                if let Some(event_handler) = payload.context() {
                    event_handler.raw_mouse_motion(dx as f32, dy as f32);
                }
            } else {
                let point: NSPoint = msg_send!(event, locationInWindow);
                let point = payload.transform_mouse_point(&point);
                if let Some(event_handler) = payload.context() {
                    event_handler.mouse_motion_event(point.0, point.1);
                }
            }
        }
    }

    fn fire_mouse_event(this: &Object, event: ObjcId, down: bool, btn: MouseButton) {
        let payload = get_window_payload(this);

        unsafe {
            let point: NSPoint = msg_send!(event, locationInWindow);
            let point = payload.transform_mouse_point(&point);
            if let Some(event_handler) = payload.context() {
                if down {
                    event_handler.mouse_button_down_event(btn, point.0, point.1);
                } else {
                    event_handler.mouse_button_up_event(btn, point.0, point.1);
                }
            }
        }
    }
    extern "C" fn mouse_down(this: &Object, _sel: Sel, event: ObjcId) {
        fire_mouse_event(this, event, true, MouseButton::Left);
    }
    extern "C" fn mouse_up(this: &Object, _sel: Sel, event: ObjcId) {
        fire_mouse_event(this, event, false, MouseButton::Left);
    }
    extern "C" fn right_mouse_down(this: &Object, _sel: Sel, event: ObjcId) {
        fire_mouse_event(this, event, true, MouseButton::Right);
    }
    extern "C" fn right_mouse_up(this: &Object, _sel: Sel, event: ObjcId) {
        fire_mouse_event(this, event, false, MouseButton::Right);
    }
    extern "C" fn other_mouse_down(this: &Object, _sel: Sel, event: ObjcId) {
        fire_mouse_event(this, event, true, MouseButton::Middle);
    }
    extern "C" fn other_mouse_up(this: &Object, _sel: Sel, event: ObjcId) {
        fire_mouse_event(this, event, false, MouseButton::Middle);
    }
    extern "C" fn scroll_wheel(this: &Object, _sel: Sel, event: ObjcId) {
        let payload = get_window_payload(this);
        unsafe {
            let mut dx: f64 = msg_send![event, scrollingDeltaX];
            let mut dy: f64 = msg_send![event, scrollingDeltaY];

            if !msg_send![event, hasPreciseScrollingDeltas] {
                dx *= 10.0;
                dy *= 10.0;
            } else {
                let phase: u64 = msg_send![event, phase];
                let momentum: u64 = msg_send![event, momentumPhase];
                let inverted: BOOL = msg_send![event, isDirectionInvertedFromDevice];
                let mut pad = TRACKPAD.get();
                pad.precise_scroll(dx as f32, dy as f32, phase, momentum, inverted == YES);
                TRACKPAD.set(pad);
            }
            if let Some(event_handler) = payload.context() {
                event_handler.mouse_wheel_event(dx as f32, dy as f32);
            }
        }
    }
    extern "C" fn magnify(_: &Object, _: Sel, event: ObjcId) {
        let change: f64 = unsafe { msg_send![event, magnification] };
        let mut pad = TRACKPAD.get();
        if change.is_finite() && change > -1.0 {
            pad.magnification += change.ln_1p() as f32;
            TRACKPAD.set(pad);
        }
    }
    extern "C" fn reset_cursor_rects(this: &Object, _sel: Sel) {
        let payload = get_window_payload(this);

        unsafe {
            let cursor_id = {
                let current_cursor = payload.current_cursor;
                let cursor_id = *payload
                    .cursors
                    .entry(current_cursor)
                    .or_insert_with(|| load_mouse_cursor(current_cursor));
                assert!(!cursor_id.is_null());
                cursor_id
            };

            let bounds: NSRect = msg_send![this, bounds];
            let _: () = msg_send![
                this,
                addCursorRect: bounds
                cursor: cursor_id
            ];
        }
    }

    extern "C" fn key_down(this: &Object, _sel: Sel, event: ObjcId) {
        let payload = get_window_payload(this);
        let mods = get_event_key_modifier(event);
        let repeat: bool = unsafe { msg_send!(event, isARepeat) };
        if let Some(key) = get_event_keycode(event) {
            if let Some(event_handler) = payload.context() {
                event_handler.key_down_event(key, mods, repeat);
            }
        }

        if let Some(character) = get_event_char(event) {
            if let Some(event_handler) = payload.context() {
                event_handler.char_event(character, mods, repeat);
            }
        }
    }

    extern "C" fn key_up(this: &Object, _sel: Sel, event: ObjcId) {
        let payload = get_window_payload(this);
        let mods = get_event_key_modifier(event);
        if let Some(key) = get_event_keycode(event) {
            if let Some(event_handler) = payload.context() {
                event_handler.key_up_event(key, mods);
            }
        }
    }

    extern "C" fn dragging_entered(_this: &Object, _sel: Sel, sender: ObjcId) -> NSDragOperation {
        unsafe {
            let pasteboard: ObjcId = msg_send![sender, draggingPasteboard];
            let file_types: ObjcId =
                msg_send![class!(NSArray), arrayWithObject: NSPasteboardTypeFileURL];
            let matched_type: ObjcId = msg_send![pasteboard, availableTypeFromArray: file_types];
            if matched_type != nil {
                NSDragOperation::Copy
            } else {
                NSDragOperation::None
            }
        }
    }

    extern "C" fn perform_drag_operation(this: &Object, _sel: Sel, sender: ObjcId) -> BOOL {
        let payload = get_window_payload(this);

        unsafe {
            let pasteboard: ObjcId = msg_send![sender, draggingPasteboard];
            let classes: ObjcId = msg_send![class!(NSArray), arrayWithObject: class!(NSURL)];
            let urls: ObjcId = msg_send![pasteboard, readObjectsForClasses: classes options: nil];
            if urls == nil {
                return NO;
            }

            let count: usize = msg_send![urls, count];
            let mut d = native_display().lock().unwrap();
            d.dropped_files = Default::default();

            for i in 0..count {
                let url: ObjcId = msg_send![urls, objectAtIndex: i];
                if url == nil {
                    continue;
                }

                let is_file_url: BOOL = msg_send![url, isFileURL];
                if is_file_url == NO {
                    continue;
                }

                let path_nsstring: ObjcId = msg_send![url, path];
                if path_nsstring == nil {
                    continue;
                }

                let path = std::path::PathBuf::from(nsstring_to_string(path_nsstring));
                if let Ok(bytes) = std::fs::read(&path) {
                    d.dropped_files.paths.push(path);
                    d.dropped_files.bytes.push(bytes);
                }
            }

            let has_dropped_files = !d.dropped_files.paths.is_empty();

            // Drop the native display lock before invoking user callbacks.
            drop(d);

            if !has_dropped_files {
                return NO;
            }

            if let Some(event_handler) = payload.context() {
                event_handler.files_dropped_event();
            }

            YES
        }
    }

    extern "C" fn flags_changed(this: &Object, _sel: Sel, event: ObjcId) {
        fn produce_event(
            payload: &mut MacosDisplay,
            keycode: crate::KeyCode,
            mods: crate::KeyMods,
            old_pressed: bool,
            new_pressed: bool,
        ) {
            if new_pressed ^ old_pressed {
                if new_pressed {
                    if let Some(event_handler) = payload.context() {
                        event_handler.key_down_event(keycode, mods, false);
                    }
                } else {
                    if let Some(event_handler) = payload.context() {
                        event_handler.key_up_event(keycode, mods);
                    }
                }
            }
        }

        let payload = get_window_payload(this);
        let mods = get_event_key_modifier(event);
        let flags: u64 = unsafe { msg_send![event, modifierFlags] };
        let new_modifiers = Modifiers::new(flags);

        produce_event(
            payload,
            crate::KeyCode::LeftShift,
            mods,
            payload.modifiers.left_shift,
            new_modifiers.left_shift,
        );
        produce_event(
            payload,
            crate::KeyCode::RightShift,
            mods,
            payload.modifiers.right_shift,
            new_modifiers.right_shift,
        );
        produce_event(
            payload,
            crate::KeyCode::LeftControl,
            mods,
            payload.modifiers.left_control,
            new_modifiers.left_control,
        );
        produce_event(
            payload,
            crate::KeyCode::RightControl,
            mods,
            payload.modifiers.right_control,
            new_modifiers.right_control,
        );
        produce_event(
            payload,
            crate::KeyCode::LeftSuper,
            mods,
            payload.modifiers.left_command,
            new_modifiers.left_command,
        );
        produce_event(
            payload,
            crate::KeyCode::RightSuper,
            mods,
            payload.modifiers.right_command,
            new_modifiers.right_command,
        );
        produce_event(
            payload,
            crate::KeyCode::LeftAlt,
            mods,
            payload.modifiers.left_alt,
            new_modifiers.left_alt,
        );
        produce_event(
            payload,
            crate::KeyCode::RightAlt,
            mods,
            payload.modifiers.right_alt,
            new_modifiers.right_alt,
        );

        payload.modifiers = new_modifiers;
    }

    decl.add_method(
        sel!(canBecomeKey),
        yes as extern "C" fn(&Object, Sel) -> BOOL,
    );
    decl.add_method(
        sel!(acceptsFirstResponder),
        yes as extern "C" fn(&Object, Sel) -> BOOL,
    );
    decl.add_method(sel!(isOpaque), yes as extern "C" fn(&Object, Sel) -> BOOL);
    decl.add_method(
        sel!(resetCursorRects),
        reset_cursor_rects as extern "C" fn(&Object, Sel),
    );
    decl.add_method(
        sel!(mouseMoved:),
        mouse_moved as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(mouseDragged:),
        mouse_moved as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(rightMouseDragged:),
        mouse_moved as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(otherMouseDragged:),
        mouse_moved as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(mouseDown:),
        mouse_down as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(mouseUp:),
        mouse_up as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(rightMouseDown:),
        right_mouse_down as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(rightMouseUp:),
        right_mouse_up as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(otherMouseDown:),
        other_mouse_down as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(otherMouseUp:),
        other_mouse_up as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(magnifyWithEvent:),
        magnify as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(scrollWheel:),
        scroll_wheel as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(keyDown:),
        key_down as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(
        sel!(flagsChanged:),
        flags_changed as extern "C" fn(&Object, Sel, ObjcId),
    );
    decl.add_method(sel!(keyUp:), key_up as extern "C" fn(&Object, Sel, ObjcId));
    decl.add_method(
        sel!(draggingEntered:),
        dragging_entered as extern "C" fn(&Object, Sel, ObjcId) -> NSDragOperation,
    );
    decl.add_method(
        sel!(performDragOperation:),
        perform_drag_operation as extern "C" fn(&Object, Sel, ObjcId) -> BOOL,
    );
}

pub fn define_opengl_view_class() -> *const Class {
    if let Some(class) = Class::get("MiniquadOpenGLView") { return class; }
    extern "C" fn reshape(this: &Object, _sel: Sel) {
        let payload = get_window_payload(this);
        unsafe {
            if let Some((w, h)) = payload.update_dimensions() {
                if let Some(event_handler) = payload.context() {
                    event_handler.resize_event(w as _, h as _);
                }
            }
        }
    }

    extern "C" fn draw_rect(this: &Object, _sel: Sel, _: ObjcId) {
        // For opengl draw_rect called only during resize
        let payload = get_window_payload(this);
        unsafe {
            // Need this update_dimensions so it sets right dpi_scale at the beggining
            if let Some((w, h)) = payload.update_dimensions() {
                if let Some(event_handler) = payload.context() {
                    event_handler.resize_event(w as _, h as _);
                }
            }
            let current_runloop = msg_send_![class!(NSRunLoop), currentRunLoop];
            let current_mode: ObjcId = msg_send![current_runloop, currentMode];
            // Not checking name, assuming that this is NSEventTrackingRunLoopMode
            if current_mode != nil {
                perform_redraw(payload, AppleGfxApi::OpenGl, true);
            }
        }
    }

    // apparently, its impossible to use performSelectorOnMainThread
    // with primitive type argument, so the only way to pass
    // YES to setNeedsDisplay - send a no argument message
    // https://stackoverflow.com/questions/6120614/passing-primitives-through-performselectoronmainthread
    // It seems that the same thing applies to [NSTimer timerWithTimeInterval:...]
    extern "C" fn set_needs_display_hack(this: &Object, _: Sel) {
        unsafe {
            msg_send_![this, setNeedsDisplay: YES];
        }
    }

    let superclass = class!(NSView);
    let mut decl: ClassDecl = ClassDecl::new("MiniquadOpenGLView", superclass).unwrap();
    unsafe {
        decl.add_method(sel!(reshape), reshape as extern "C" fn(&Object, Sel));
        decl.add_method(
            sel!(drawRect:),
            draw_rect as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(setNeedsDisplayHack),
            set_needs_display_hack as extern "C" fn(&Object, Sel),
        );

        view_base_decl(&mut decl);
    }
    decl.add_ivar::<*mut c_void>("display_ptr");

    decl.register()
}

// QuartzCore's CAFrameRateRange is passed by value.
#[repr(C)]
#[derive(Clone, Copy)]
struct FrameRateRange {
    minimum: f32,
    maximum: f32,
    preferred: f32,
}

unsafe fn match_display_rate(window: ObjcId, link: ObjcId) {
    if link.is_null() {
        return;
    }
    let screen: ObjcId = msg_send![window, screen];
    if screen.is_null() {
        return;
    }
    let rate: i64 = msg_send![screen, maximumFramesPerSecond];
    if rate > 0 {
        let peak = rate as f32;
        let range = FrameRateRange { minimum: peak, maximum: peak, preferred: peak };
        let () = msg_send![link, setPreferredFrameRateRange:range];
        eprintln!("Metal display target: {rate} Hz");
    }
}

pub fn define_metal_view_class() -> *const Class {
    if let Some(class) = Class::get("MiniquadMetalView") { return class; }
    let superclass = class!(MTKView);
    let mut decl = ClassDecl::new("MiniquadMetalView", superclass).unwrap();
    decl.add_ivar::<*mut c_void>("display_ptr");

    extern "C" fn draw_rect(this: &Object, _sel: Sel, _: ObjcId) {
        let payload = get_window_payload(this);
        unsafe {
            let drawable: ObjcId = msg_send![this, currentDrawable];
            if !drawable.is_null() {
                perform_redraw(payload, AppleGfxApi::Metal, true);
            }
        }
    }

    extern "C" fn display_tick(this: &Object, _: Sel, _: ObjcId) {
        unsafe {
            let () = msg_send![this, draw];
        }
    }

    unsafe {
        decl.add_method(
            sel!(displayTick:),
            display_tick as extern "C" fn(&Object, Sel, ObjcId),
        );
        decl.add_method(
            sel!(drawRect:),
            draw_rect as extern "C" fn(&Object, Sel, ObjcId),
        );
        view_base_decl(&mut decl);
    }

    decl.register()
}

fn get_window_payload(this: &Object) -> &mut MacosDisplay {
    unsafe {
        let ptr: *mut c_void = *this.get_ivar("display_ptr");
        &mut *(ptr as *mut MacosDisplay)
    }
}

unsafe fn create_metal_view(_: &mut MacosDisplay, sample_count: i32, _: bool) -> ObjcId {
    let mtl_device_obj = MTLCreateSystemDefaultDevice();
    let view_class = define_metal_view_class();
    let view: ObjcId = msg_send![view_class, alloc];
    let view: ObjcId = msg_send![view, initWithFrame: NSRect::new(0.,0.,1.,1.) device:mtl_device_obj];
    msg_send_![mtl_device_obj, release];
    let () = msg_send![view, setFramebufferOnly:false];
    let () = msg_send![view, setColorPixelFormat: MTLPixelFormat::BGRA8Unorm];
    let () = msg_send![
        view,
        setDepthStencilPixelFormat: MTLPixelFormat::Depth32Float
    ];
    let () = msg_send![view, setSampleCount: sample_count];
    let () = msg_send![view, setPaused: true];

    view
}

#[allow(clippy::vec_init_then_push)]
unsafe fn create_opengl_view(
    display: &mut MacosDisplay,
    sample_count: i32,
    high_dpi: bool,
) -> ObjcId {
    use NSOpenGLPixelFormatAttribute::*;

    let mut attrs: Vec<u32> = vec![];

    attrs.push(NSOpenGLPFAAccelerated as _);
    attrs.push(NSOpenGLPFADoubleBuffer as _);
    attrs.push(NSOpenGLPFAOpenGLProfile as _);
    attrs.push(NSOpenGLPFAOpenGLProfiles::NSOpenGLProfileVersion3_2Core as _);
    attrs.push(NSOpenGLPFAColorSize as _);
    attrs.push(24);
    attrs.push(NSOpenGLPFAAlphaSize as _);
    attrs.push(8);
    attrs.push(NSOpenGLPFADepthSize as _);
    attrs.push(24);
    attrs.push(NSOpenGLPFAStencilSize as _);
    attrs.push(8);
    if sample_count > 1 {
        attrs.push(NSOpenGLPFAMultisample as _);
        attrs.push(NSOpenGLPFASampleBuffers as _);
        attrs.push(1 as _);
        attrs.push(NSOpenGLPFASamples as _);
        attrs.push(sample_count as _);
    } else {
        attrs.push(NSOpenGLPFASampleBuffers as _);
        attrs.push(0);
    }
    attrs.push(0);

    let glpixelformat_obj = msg_send_![class!(NSOpenGLPixelFormat), alloc];
    let glpixelformat_obj = msg_send_![glpixelformat_obj, initWithAttributes: attrs.as_ptr()];
    // A preference saved on another GPU can exceed this display's limit.
    if glpixelformat_obj.is_null() && sample_count > 1 {
        return create_opengl_view(display, 1, high_dpi);
    }
    assert!(!glpixelformat_obj.is_null());

    let view_class = define_opengl_view_class();
    let view: ObjcId = msg_send![view_class, alloc];
    let view: ObjcId = msg_send![view, init];

    let gl_context = msg_send_![class!(NSOpenGLContext), alloc];

    display.gl_context = msg_send![gl_context, initWithFormat: glpixelformat_obj shareContext: nil];
    msg_send_![glpixelformat_obj, release];

    // Set the swap interval to 0 to disable vsync, because we're using CVDisplayLink for frame pacing
    // and we don't want to have an extra vsync delay on top of that.
    let mut swap_interval = 0;
    let () = msg_send![display.gl_context,
                setValues:&mut swap_interval
                forParameter:NSOpenGLContextParameterSwapInterval];

    if high_dpi {
        let () = msg_send![view, setWantsBestResolutionOpenGLSurface: YES];
    } else {
        let () = msg_send![view, setWantsBestResolutionOpenGLSurface: NO];
    }

    view
}

struct MacosClipboard;
impl crate::native::Clipboard for MacosClipboard {
    fn get(&mut self) -> Option<String> {
        None
    }
    fn set(&mut self, _data: &str) {}
}

struct FrameSignal {
    frame_ready: Mutex<bool>,
    cond: Condvar,
}

extern "C" fn display_link_frame_ready_callback(
    _display_link: CVDisplayLinkRef,
    _now: *const CVTimeStamp,
    _output_time: *const CVTimeStamp,
    _flags_in: CVOptionFlags,
    _flags_out: *mut CVOptionFlags,
    display_link_context: *mut c_void,
) -> i32 {
    unsafe {
        let frame_signal = &*(display_link_context as *const FrameSignal);
        if let Ok(mut frame_ready) = frame_signal.frame_ready.lock() {
            *frame_ready = true;
            frame_signal.cond.notify_one();
        }
    }
    0
}

struct FramePacer {
    display_link: CVDisplayLinkRef,
    frame_signal: Box<FrameSignal>,
}

impl FramePacer {
    fn new() -> Option<Self> {
        unsafe {
            let mut display_link: CVDisplayLinkRef = std::ptr::null_mut();
            if CVDisplayLinkCreateWithActiveCGDisplays(&mut display_link as *mut _) != 0
                || display_link.is_null()
            {
                return None;
            }

            let frame_signal = Box::new(FrameSignal {
                frame_ready: Mutex::new(false),
                cond: Condvar::new(),
            });

            if CVDisplayLinkSetOutputCallback(
                display_link,
                display_link_frame_ready_callback,
                (&*frame_signal as *const FrameSignal) as *mut c_void,
            ) != 0
            {
                CVDisplayLinkRelease(display_link);
                return None;
            }

            if CVDisplayLinkStart(display_link) != 0 {
                CVDisplayLinkRelease(display_link);
                return None;
            }

            Some(Self {
                display_link,
                frame_signal,
            })
        }
    }

    fn wait_next_frame(&self, timeout: Duration) {
        let mut frame_ready = self.frame_signal.frame_ready.lock().unwrap();
        if *frame_ready {
            *frame_ready = false;
            return;
        }

        let (mut frame_ready, _) = self.frame_signal.cond.wait_timeout(frame_ready, timeout).unwrap();

        if *frame_ready {
            *frame_ready = false;
        }
    }
}

impl Drop for FramePacer {
    fn drop(&mut self) {
        unsafe {
            if !self.display_link.is_null() {
                let _ = CVDisplayLinkStop(self.display_link);
                CVDisplayLinkRelease(self.display_link);
            }
        }
    }
}

unsafe extern "C" fn release_data(info: *mut c_void, _: *const c_void, _: usize) {
    drop(Box::from_raw(info as *mut &[u8]));
}

unsafe fn set_icon(ns_app: ObjcId, icon: &Icon) {
    let width = 64_usize;
    let height = 64_usize;
    let colors = &icon.big[..];
    let rgb = CGColorSpaceCreateDeviceRGB();
    let bits_per_component: usize = 8; // number of bits in UInt8
    let bits_per_pixel = 4 * bits_per_component; // ARGB uses 4 components
    let bytes_per_row = width * 4; // bitsPerRow / 8

    let data = colors.as_ptr();
    let size = colors.len();
    let boxed = Box::new(colors);
    let info = Box::into_raw(boxed);
    let provider = CGDataProviderCreateWithData(info as *mut c_void, data, size, release_data);
    let image = CGImageCreate(
        width,
        height,
        bits_per_component,
        bits_per_pixel,
        bytes_per_row,
        rgb,
        kCGBitmapByteOrderDefault | kCGImageAlphaLast,
        provider,
        std::ptr::null(),
        false,
        kCGRenderingIntentDefault,
    );

    let size = NSSize {
        width: width as f64,
        height: height as f64,
    };
    let ns_image: ObjcId = msg_send![class!(NSImage), alloc];
    let () = msg_send![ns_image, initWithCGImage: image size: size];

    let () = msg_send![ns_app, setApplicationIconImage: ns_image];
    CGDataProviderRelease(provider);
    CGColorSpaceRelease(rgb);
    CGImageRelease(image);
}

/// Initialize the system menu bar for this application
/// - ns_app: This NSApplication
unsafe fn initialize_menu_bar(ns_app: ObjcId) {
    // Adapted from Winit `menu::initialize`

    // System menu bar
    let menu_bar = msg_send_![class!(NSMenu), new];
    // Entry for the app menu dropdown in the menu bar
    let app_menu_item = msg_send_![class!(NSMenuItem), new];
    let app_menu = msg_send_![class!(NSMenu), new];

    // Hook up the menu components to the application
    msg_send_![app_menu_item, setSubmenu: app_menu];
    msg_send_![menu_bar, addItem: app_menu_item];
    msg_send_![ns_app, setMainMenu: menu_bar];

    // Add quit menu entry with shortcut command-q
    // It uses NSRunningApplication.localizedName, which will try to use the localized name,
    //  and will go through a chain of fallbacks based on what name strings are set in
    //  the Application bundle files, ending with the executable name.
    let running_application = msg_send_![class!(NSRunningApplication), currentApplication];
    let application_name = msg_send_![running_application, localizedName];
    let quit_item_title =
        str_to_nsstring(&format!("Quit {}", nsstring_to_string(application_name)));
    let quit_item = msg_send_![class!(NSMenuItem), alloc];
    let quit_item = msg_send_![
        quit_item,
        initWithTitle: quit_item_title
        action: sel!(terminate:)
        keyEquivalent: str_to_nsstring("q")
    ];
    msg_send_![app_menu, addItem: quit_item];
}

unsafe fn perform_redraw(
    display: &mut MacosDisplay,
    apple_gfx_api: AppleGfxApi,
    in_draw_rect: bool,
) {
    // A Metal draw starts and ends inside MTKView's callback. Never tick both here and in drawRect.
    if apple_gfx_api == AppleGfxApi::Metal && !in_draw_rect {
        msg_send_!(display.view, draw);
        return;
    }
    if display.event_handler.is_none() {
        let f = display.f.take().unwrap();
        display.event_handler = Some(f());
    }

    let mut updated = false;

    if let Some(event_handler) = display.context() {
        event_handler.update();
        event_handler.draw();
        updated = true;
    }
    if updated {
        display.update_requested = false;
    }

    {
        let d = native_display().lock().unwrap();
        if d.quit_requested || d.quit_ordered {
            drop(d);
            if display.hidden {
                handle_quit(display);
            } else {
                let () = msg_send![display.window, performClose: nil];
            }
        }
    }
    unsafe {
        // reduce CPU usage hen window is in background
        if display.occluded && !display.hidden && display.display_link.is_null() {
            let now = Instant::now();
            let framerate = 60.0;
            let period = (1.0 / framerate * 1000.) as u64;

            match Duration::from_millis(period).checked_sub(now - display.last_paint_start_time) {
                Some(delay) => {
                    std::thread::sleep(delay);
                }
                None => {
                    display.last_paint_start_time = now;
                }
            }
        }
        match apple_gfx_api {
            AppleGfxApi::OpenGl => {
                if let Some(angle) = &display.angle {
                    angle.present();
                } else if display.hidden {
                    gl::glFlush();
                } else {
                    msg_send_!(display.gl_context, flushBuffer);
                }
            }
            AppleGfxApi::Metal => {}
        };
    }
}

pub unsafe fn run<F>(mut conf: crate::conf::Conf, f: F)
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    let (tx, rx) = std::sync::mpsc::channel();
    let clipboard = Box::new(MacosClipboard);
    crate::set_display(NativeDisplayData {
        high_dpi: if conf.hidden { false } else { conf.high_dpi },
        hidden: conf.hidden,
        sample_count: conf.sample_count.max(1),
        gfx_api: conf.platform.apple_gfx_api,
        blocking_event_loop: conf.platform.blocking_event_loop,
        ..NativeDisplayData::new(conf.window_width, conf.window_height, tx, clipboard)
    });

    let mut display = MacosDisplay {
        view: std::ptr::null_mut(),
        window: std::ptr::null_mut(),
        gl_context: std::ptr::null_mut(),
        angle: None,
        display_link: nil,

        fullscreen: false,
        hidden: conf.hidden,
        windowed: None,
        occluded: false,
        cursor_shown: true,
        current_cursor: CursorIcon::Default,
        cursor_grabbed: false,
        cursors: HashMap::new(),
        gfx_api: conf.platform.apple_gfx_api,
        f: Some(Box::new(f)),
        event_handler: None,
        native_requests: rx,
        modifiers: Modifiers::default(),
        update_requested: true,
        last_paint_start_time: Instant::now(),
    };

    let app_delegate_class = define_app_delegate();
    let app_delegate_instance: ObjcId = msg_send![app_delegate_class, new];
    // Hidden runs never activate the application or steal focus.
    (*app_delegate_instance).set_ivar("activated", conf.hidden);

    let ns_app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
    let () = msg_send![ns_app, setDelegate: app_delegate_instance];
    let policy = if conf.hidden {
        NSApplicationActivationPolicy::NSApplicationActivationPolicyProhibited
    } else {
        NSApplicationActivationPolicy::NSApplicationActivationPolicyRegular
    };
    let () = msg_send![ns_app, setActivationPolicy: policy as i64];

    if !conf.hidden {
        if let Some(icon) = &conf.icon {
            set_icon(ns_app, icon);
        }

        initialize_menu_bar(ns_app);
    }

    let mut window_masks = NSWindowStyleMask::NSTitledWindowMask as u64
        | NSWindowStyleMask::NSClosableWindowMask as u64
        | NSWindowStyleMask::NSMiniaturizableWindowMask as u64;

    if conf.window_resizable {
        window_masks |= NSWindowStyleMask::NSResizableWindowMask as u64;
    }

    let window_frame = NSRect {
        origin: NSPoint { x: 0., y: 0. },
        size: NSSize {
            width: conf.window_width as f64,
            height: conf.window_height as f64,
        },
    };

    let window: ObjcId = msg_send![class!(NSWindow), alloc];
    let window: ObjcId = msg_send![
        window,
        initWithContentRect: window_frame
        styleMask: window_masks
        backing: NSBackingStoreType::NSBackingStoreBuffered as u64
        defer: NO
    ];
    assert!(!window.is_null());

    let window_delegate_class = define_cocoa_window_delegate();
    let window_delegate: ObjcId = msg_send![window_delegate_class, new];
    let () = msg_send![window, setDelegate: window_delegate];

    (*window_delegate).set_ivar("display_ptr", &mut display as *mut _ as *mut c_void);

    let title = str_to_nsstring(&conf.window_title);
    //let () = msg_send![window, setReleasedWhenClosed: NO];
    let () = msg_send![window, setTitle: title];

    let mut first = true;
    while let Some((next, factory)) = run_view(&mut display, window, ns_app, &conf, first) {
        first = false;
        conf = next;
        display.f = Some(factory);
        display.gfx_api = conf.platform.apple_gfx_api;
        display.update_requested = true;
        let mut d = native_display().lock().unwrap();
        d.gfx_api = display.gfx_api;
        d.sample_count = conf.sample_count.max(1);
    }
}

// Keep the NSWindow and event channel alive across renderer changes.
unsafe fn run_view(display: &mut MacosDisplay, window: ObjcId, ns_app: ObjcId,
                   conf: &crate::conf::Conf, first: bool) -> Option<crate::Replacement> {
    let angle_dir = conf.platform.apple_angle.then(|| super::angle_dir().expect("ANGLE libraries"));
    let view = match conf.platform.apple_gfx_api {
        AppleGfxApi::OpenGl if angle_dir.is_some() => {
            let view: ObjcId = msg_send![define_opengl_view_class(), alloc];
            let view: ObjcId = msg_send![view, init];
            let () = msg_send![view, setWantsLayer: YES];
            view
        }
        AppleGfxApi::OpenGl => create_opengl_view(display, conf.sample_count, conf.high_dpi && !conf.hidden),
        AppleGfxApi::Metal => create_metal_view(display, conf.sample_count, conf.high_dpi),
    };
    {
        let mut d = native_display().lock().unwrap();
        d.view = view;
    }
    (*view).set_ivar("display_ptr", display as *mut _ as *mut c_void);

    if !conf.hidden {
        // Tell the view to accept file drops. Without this, dragging files onto the window will do nothing.
        let dragged_types: ObjcId =
            msg_send![class!(NSArray), arrayWithObject: NSPasteboardTypeFileURL];
        let () = msg_send![view, registerForDraggedTypes: dragged_types];
    }

    display.window = window;
    display.view = view;

    // cannot place it to create_opengl_view, because it should be called after setContentView
    if conf.platform.apple_gfx_api == AppleGfxApi::OpenGl && angle_dir.is_none() {
        msg_send_![display.gl_context, setView:view];
        msg_send_![display.gl_context, makeCurrentContext];

        gl::load_gl_funcs(|proc| {
            let name = std::ffi::CString::new(proc).unwrap();

            get_proc_address(name.as_ptr() as _)
        });
    }

    let () = msg_send![window, setContentView: view];

    if let (AppleGfxApi::OpenGl, Some(dir)) = (conf.platform.apple_gfx_api, angle_dir) {
        let layer: ObjcId = msg_send![view, layer];
        let scale: f64 = if conf.hidden { 1.0 } else { msg_send![window, backingScaleFactor] };
        let () = msg_send![layer, setContentsScale: scale];
        display.angle = Some(super::angle::Surface::new(
            dir.as_ref(), layer.cast(), conf.sample_count, conf.platform.swap_interval.unwrap_or(1),
        ));
    }
    assert!(!view.is_null());

    if !conf.hidden {
        let () = msg_send![window, makeFirstResponder: view];
        let _ = display.update_dimensions();
        if first { let () = msg_send![window, center]; }
        let () = msg_send![window, setAcceptsMouseMovedEvents: YES];

        if first && conf.fullscreen {
            let () = msg_send![window, toggleFullScreen: nil];
        }

        msg_send_![window, orderFront: nil];
        let () = msg_send![window, makeKeyAndOrderFront: nil];
    }

    if first { let () = msg_send![ns_app, finishLaunching]; }
    let mut timer: ObjcId = nil;

    let current_runloop = msg_send_![class!(NSRunLoop), currentRunLoop];
    // On macOS 14+ the view's link follows its screen and runs during live resize.
    // Keep just one source of draws, including while tracking the mouse.
    if !conf.hidden && conf.platform.apple_gfx_api == AppleGfxApi::Metal && !conf.platform.blocking_event_loop {
        let supports_link: bool = msg_send![view, respondsToSelector:sel!(displayLinkWithTarget:selector:)];
        if supports_link {
            display.display_link = msg_send![view, displayLinkWithTarget:view selector:sel!(displayTick:)];
        }
    }
    let linked = !display.display_link.is_null();
    if linked {
        match_display_rate(window, display.display_link);
        let () = msg_send![display.display_link, addToRunLoop:current_runloop forMode:NSRunLoopCommonModes];
    } else if !conf.hidden {
        // Legacy tracking mode workaround: https://github.com/kovidgoyal/kitty/issues/6341
        let selector = match conf.platform.apple_gfx_api {
            AppleGfxApi::OpenGl => sel!(setNeedsDisplayHack),
            AppleGfxApi::Metal => sel!(draw),
        };
        timer = msg_send_![class!(NSTimer), timerWithTimeInterval:0.016
            target:view selector:selector userInfo:nil repeats:YES];
        msg_send_![current_runloop, addTimer:timer forMode:NSEventTrackingRunLoopMode];
    }

    // Basically reimplementing msg_send![ns_app, run] here
    let distant_future: ObjcId = msg_send![class!(NSDate), distantFuture];
    let distant_past: ObjcId = msg_send![class!(NSDate), distantPast];
    let frame_pacer = if linked || conf.hidden || conf.platform.blocking_event_loop {
        None
    } else {
        FramePacer::new()
    };
    let mut done = false;
    let mut next = None;
    while !(done || crate::native_display().lock().unwrap().quit_ordered) {

        if let Some(request) = crate::replacement() {
            next = Some(request);
            break;
        }
        // Wait at the top for just in time rendering
        if let Some(frame_pacer) = frame_pacer.as_ref() {
            frame_pacer.wait_next_frame(Duration::from_millis(50));
        }

        while let Ok(request) = display.native_requests.try_recv() {
            display.process_request(request);
        }

        {
            let d = native_display().lock().unwrap();
            if d.quit_requested || d.quit_ordered {
                done = true;
            }
        }

        if linked {
            // AppKit services the display link while waiting for input. Bound the
            // wait so requests (including quit) are handled even with no events.
            let pool: ObjcId = msg_send![class!(NSAutoreleasePool), new];
            let until: ObjcId = msg_send![class!(NSDate), dateWithTimeIntervalSinceNow:0.016f64];
            let event: ObjcId = msg_send![ns_app, nextEventMatchingMask:NSEventMask::NSAnyEventMask
                untilDate:until inMode:NSDefaultRunLoopMode dequeue:YES];
            if event != nil {
                display.generate_swallowed_key_events(event);
                let () = msg_send![ns_app, sendEvent:event];
            }
            let () = msg_send![pool, drain];
            continue;
        }

        let block_on_wait = conf.platform.blocking_event_loop && !display.update_requested;
        if block_on_wait {
            let event: ObjcId = msg_send![ns_app, nextEventMatchingMask: NSEventMask::NSAnyEventMask untilDate: distant_future inMode:NSDefaultRunLoopMode dequeue:YES];

            if event != nil {
                display.generate_swallowed_key_events(event);
            }

            let () = msg_send![ns_app, sendEvent:event];
        } else {
            loop {
                let event: ObjcId = msg_send![ns_app, nextEventMatchingMask: NSEventMask::NSAnyEventMask untilDate: distant_past inMode:NSDefaultRunLoopMode dequeue:YES];
                if event == nil {
                    break;
                }
                display.generate_swallowed_key_events(event);

                let () = msg_send![ns_app, sendEvent:event];
            }
        }

        if !conf.platform.blocking_event_loop || display.update_requested {
            perform_redraw(display, conf.platform.apple_gfx_api, false);
        }

    }
    if linked {
        let () = msg_send![display.display_link, invalidate];
    }
    if timer != nil {
        let () = msg_send![timer, invalidate];
    }
    let next = next?;
    display.display_link = nil;
    if let Some(mut handler) = display.event_handler.take() {
        handler.before_view_replacement();
    }
    display.angle.take();
    if display.gl_context != nil {
        msg_send_![class!(NSOpenGLContext), clearCurrentContext];
        msg_send_![display.gl_context, clearDrawable];
        msg_send_![display.gl_context, release];
        display.gl_context = nil;
    }
    let () = msg_send![window, setContentView:nil];
    msg_send_![view, release];
    display.view = nil;
    native_display().lock().unwrap().view = nil;
    Some(next)
}
