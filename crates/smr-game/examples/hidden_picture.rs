//! Draws coloured shapes into a hidden window, reads the picture back and checks the colours.
//! Nothing opens on screen, no Dock entry or sound device is created.

use macroquad::prelude::*;
use std::time::Instant;

const WIDTH: i32 = 320;
const HEIGHT: i32 = 240;

fn samples_arg() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == "--samples").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(4)
}

fn conf() -> macroquad::conf::Conf {
    quad_snd::voice::disable();
    macroquad::conf::Conf {
        miniquad_conf: Conf {
            window_title: "hidden_picture".into(),
            window_width: WIDTH,
            window_height: HEIGHT,
            high_dpi: false,
            hidden: true,
            sample_count: samples_arg().max(1),
            window_resizable: false,
            icon: None,
            platform: macroquad::miniquad::conf::Platform { swap_interval: Some(0), ..Default::default() },
            ..Default::default()
        },
        ..Default::default()
    }
}

fn pixel(img: &Image, x: usize, y_from_top: usize) -> [u8; 4] {
    // get_screen_data() stores rows bottom-up, as screen_picture() and export_png() expect.
    let row = img.height as usize - 1 - y_from_top;
    let i = (row * img.width as usize + x) * 4;
    [img.bytes[i], img.bytes[i + 1], img.bytes[i + 2], img.bytes[i + 3]]
}

fn check_rgb(label: &str, got: [u8; 4], want: [u8; 3]) {
    for c in 0..3 {
        assert!((i16::from(got[c]) - i16::from(want[c])).abs() <= 2, "{label}: got {:?}, expected {want:?}", &got[..3]);
    }
}

#[macroquad::main(conf)]
async fn main() {
    let rt = render_target(32, 32);
    let started = Instant::now();
    for _ in 0..10 {
        // Draw into an offscreen render target first, then switch back to the default camera.
        set_camera(&Camera2D { render_target: Some(rt.clone()), ..Default::default() });
        clear_background(Color::from_rgba(255, 0, 255, 255));
        set_default_camera();

        clear_background(Color::from_rgba(20, 40, 80, 255));
        // 3D depth test: draw the nearer orange cube first, then a farther cyan cube behind it.
        set_camera(&Camera3D { position: vec3(0.0, 0.0, 6.0), target: Vec3::ZERO, up: Vec3::Y, ..Default::default() });
        draw_cube(vec3(0.0, 0.0, 1.0), vec3(1.5, 1.5, 1.5), None, Color::from_rgba(230, 120, 20, 255));
        draw_cube(vec3(0.0, 0.0, -1.0), vec3(3.0, 3.0, 1.5), None, Color::from_rgba(20, 180, 210, 255));
        set_default_camera();

        draw_rectangle(20.0, 20.0, 100.0, 80.0, Color::from_rgba(220, 30, 30, 255));
        draw_rectangle(180.0, 130.0, 110.0, 80.0, Color::from_rgba(30, 210, 50, 255));

        let img = get_screen_data();
        let img2 = get_screen_data();
        assert_eq!(img.bytes, img2.bytes, "repeated readback changed the picture");
        assert_eq!((img.width as i32, img.height as i32), (WIDTH, HEIGHT), "wrong picture size");
        assert!((screen_dpi_scale() - 1.0).abs() < 1e-4, "unexpected dpi scale {}", screen_dpi_scale());
        check_rgb("background", pixel(&img, 10, 10), [20, 40, 80]);
        check_rgb("red box (top-left)", pixel(&img, 70, 60), [220, 30, 30]);
        check_rgb("green box (bottom-right)", pixel(&img, 235, 170), [30, 210, 50]);
        check_rgb("near 3D cube (depth test)", pixel(&img, 160, 120), [230, 120, 20]);

        next_frame().await;
    }
    let elapsed = started.elapsed();
    let renderer = unsafe {
        let s = macroquad::miniquad::gl::glGetString(0x1F01);
        if s.is_null() { String::new() } else { std::ffi::CStr::from_ptr(s.cast()).to_string_lossy().into_owned() }
    };
    println!("hidden_picture OK ({WIDTH}x{HEIGHT}, samples={}, 10 frames in {elapsed:?}, renderer={renderer})", samples_arg());
}
