//! EGL window surface for the GLES frontend of ANGLE's Metal renderer.
//! All handles and the GL dispatch table belong to the main thread.
use super::gl;
use std::ffi::{c_char, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::ptr::{null, null_mut};

type Handle = *mut c_void;
type Proc = Option<unsafe extern "C" fn()>;
extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> Handle;
    fn dlsym(handle: Handle, symbol: *const c_char) -> Handle;
    fn dlerror() -> *const c_char;
}

fn library(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let framework = dir.join(format!("{name}.framework")).join(name);
    if cfg!(target_os = "ios") || framework.is_file() {
        framework
    } else {
        dir.join(format!("{name}.dylib"))
    }
}

/// Only the signed bundle or an explicit developer override can supply code.
pub fn directory() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    #[cfg(target_os = "macos")]
    let dir = if let Some(path) = std::env::var_os("SMR_ANGLE_DIR") {
        std::path::PathBuf::from(path)
    } else {
        let contents = dir.parent()?;
        if !contents.ends_with("Contents") || !dir.ends_with("MacOS") {
            return None;
        }
        contents.join("Frameworks")
    };
    #[cfg(target_os = "ios")]
    let dir = dir.join("Frameworks");
    (dir.is_absolute() && ["libEGL", "libGLESv2"].iter().all(|name| library(&dir, name).is_file())).then_some(dir)
}

pub struct Surface {
    display: Handle,
    surface: Handle,
    context: Handle,
    current: unsafe extern "C" fn(Handle, Handle, Handle, Handle) -> u32,
    destroy_surface: unsafe extern "C" fn(Handle, Handle) -> u32,
    destroy_context: unsafe extern "C" fn(Handle, Handle) -> u32,
    terminate: unsafe extern "C" fn(Handle) -> u32,
    swap: unsafe extern "C" fn(Handle, Handle) -> u32,
}

impl Surface {
    pub unsafe fn new(dir: &std::path::Path, layer: Handle, samples: i32, interval: i32) -> Self {
        // Keep the libraries loaded for the lifetime of the GL dispatch table.
        assert!(dir.is_absolute(), "SMR_ANGLE_DIR must be an absolute path");
        let open = |name: &str| {
            let path = CString::new(library(dir, name).as_os_str().as_bytes()).unwrap();
            let handle = dlopen(path.as_ptr(), 2 | 4); // RTLD_NOW | RTLD_LOCAL
            if handle.is_null() {
                panic!("Cannot load {:?}: {:?}", path, std::ffi::CStr::from_ptr(dlerror()));
            }
            handle
        };
        let gles = open("libGLESv2");
        let egl = open("libEGL");
        macro_rules! function {
            ($name:literal, $signature:ty) => {{
                let p = dlsym(egl, concat!($name, "\0").as_ptr().cast());
                assert!(!p.is_null(), "Missing ANGLE symbol {}", $name);
                std::mem::transmute::<Handle, $signature>(p)
            }};
        }
        let proc = function!("eglGetProcAddress", unsafe extern "C" fn(*const c_char) -> Proc);
        let platform =
            proc(b"eglGetPlatformDisplayEXT\0".as_ptr().cast()).expect("ANGLE platform extension");
        let platform = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(u32, Handle, *const i32) -> Handle,
        >(platform);
        let initialize =
            function!("eglInitialize", unsafe extern "C" fn(Handle, *mut i32, *mut i32) -> u32);
        let choose = function!(
            "eglChooseConfig",
            unsafe extern "C" fn(Handle, *const i32, *mut Handle, i32, *mut i32) -> u32
        );
        let context = function!(
            "eglCreateContext",
            unsafe extern "C" fn(Handle, Handle, Handle, *const i32) -> Handle
        );
        let window = function!(
            "eglCreateWindowSurface",
            unsafe extern "C" fn(Handle, Handle, Handle, *const i32) -> Handle
        );
        let current = function!(
            "eglMakeCurrent",
            unsafe extern "C" fn(Handle, Handle, Handle, Handle) -> u32
        );
        let vsync = function!("eglSwapInterval", unsafe extern "C" fn(Handle, i32) -> u32);
        let swap = function!("eglSwapBuffers", unsafe extern "C" fn(Handle, Handle) -> u32);
        let error = function!("eglGetError", unsafe extern "C" fn() -> u32);
        const END: i32 = 0x3038;
        // EGL_PLATFORM_ANGLE_ANGLE, EGL_PLATFORM_ANGLE_TYPE_ANGLE, TYPE_METAL_ANGLE
        let display = platform(0x3202, null_mut(), [0x3203, 0x3489, END].as_ptr());
        assert!(
            !display.is_null() && initialize(display, null_mut(), null_mut()) != 0,
            "Metal display: {:#x}",
            error()
        );
        let mut attrs = [
            0x3033,
            4, // window
            0x3040,
            0x40, // ES3
            0x3024,
            8,
            0x3023,
            8,
            0x3022,
            8,
            0x3021,
            8, // RGBA
            0x3025,
            24,
            0x3026,
            8, // Match the optics depth/stencil blit.
            0x3031,
            if samples > 1 { samples } else { 0 },
            END,
        ];
        let mut config = null_mut();
        let mut count = 0;
        // A saved sample count can exceed the capabilities of a different GPU.
        let sample_index = attrs.len() - 2;
        loop {
            assert_ne!(
                choose(display, attrs.as_ptr(), &mut config, 1, &mut count),
                0,
                "EGL config: {:#x}",
                error()
            );
            if count == 1 {
                break;
            }
            let n = attrs[sample_index];
            assert!(n > 0, "Metal requires an RGBA8 window with 24-bit depth and 8-bit stencil");
            attrs[sample_index] = if n > 4 {
                4
            } else if n > 2 {
                2
            } else {
                0
            };
            eprintln!("Metal: {} samples unavailable, trying {}", n, attrs[sample_index]);
        }
        let ctx = context(display, config, null_mut(), [0x3098, 3, END].as_ptr());
        assert!(!ctx.is_null(), "ES3 context: {:#x}", error());
        let surface = window(display, config, layer, null());
        assert!(
            !surface.is_null() && current(display, surface, surface, ctx) != 0,
            "Metal surface: {:#x}",
            error()
        );
        vsync(display, interval);
        gl::load_gl_funcs(|name| {
            let name = CString::new(name).unwrap();
            let p = dlsym(gles, name.as_ptr());
            if p.is_null() {
                proc(name.as_ptr())
            } else {
                std::mem::transmute::<Handle, Proc>(p)
            }
        });
        let renderer = gl::glGetString(0x1f01);
        assert!(!renderer.is_null(), "Missing ANGLE renderer");
        eprintln!("Metal renderer: {:?}", std::ffi::CStr::from_ptr(renderer.cast()));
        Self {
            display, surface, context: ctx, swap, current,
            destroy_surface: function!("eglDestroySurface", unsafe extern "C" fn(Handle, Handle) -> u32),
            destroy_context: function!("eglDestroyContext", unsafe extern "C" fn(Handle, Handle) -> u32),
            terminate: function!("eglTerminate", unsafe extern "C" fn(Handle) -> u32),
        }
    }

    pub unsafe fn present(&self) {
        assert_ne!((self.swap)(self.display, self.surface), 0, "Metal presentation failed");
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            (self.current)(self.display, null_mut(), null_mut(), null_mut());
            (self.destroy_surface)(self.display, self.surface);
            (self.destroy_context)(self.display, self.context);
            (self.terminate)(self.display);
        }
    }
}
