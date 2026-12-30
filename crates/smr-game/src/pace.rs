//! The frame rate. On Windows the driver's vertical sync makes a frame wait until the card has
//! finished it: on a slow integrated card 11 ms of work and 10 ms of drawing, which could overlap, become two
//! refreshes (31 ms). So it is off there and a clock spaces the frames one refresh apart; the
//! desktop shows whole pictures anyway. Elsewhere the driver's is used.

use std::cell::Cell;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// What `Conf::platform.swap_interval` should be.
pub const SWAP_INTERVAL: Option<i32> = if cfg!(windows) { Some(0) } else { None };

/// What [`away`] said in this frame, for the threads that do not draw.
static LEFT: AtomicBool = AtomicBool::new(false);

/// What the wheel tells of one notch: Windows 120, a Mac the points a page would go, some 40.
pub const NOTCH: f32 = if cfg!(target_os = "macos") { 40.0 } else { 120.0 };
/// So many frames without a turn part one turn of the wheel from the next.
const STILL: u32 = 3;

thread_local! {
    /// Notches the wheel turned in this frame, the frames since it did before, and what is left of
    /// a step that is not whole yet.
    static WHEEL: Cell<(f32, u32, f32)> = const { Cell::new((0.0, u32::MAX, 0.0)) };
}

/// The end of a frame, in place of macroquad's.
pub async fn next_frame() {
    crate::script::drawn();
    if crate::quit::take() {
        let answer: std::pin::Pin<Box<dyn Future<Output = ()>>> = Box::pin(crate::quit::answer());
        answer.await;
    }
    if crate::monkey::on() {
        crate::monkey::frame();
    } else if crate::headless::on() {
        crate::headless::step();
    } else {
        #[cfg(windows)]
        windows::wait();
    }
    crate::field::drop_letters();
    crate::pointer::show();
    // Discard gestures the current view (e.g. a menu) didn't consume.
    #[cfg(target_os = "macos")]
    macroquad::miniquad::native::macos::take_trackpad();
    macroquad::window::next_frame().await;
    #[cfg(target_os = "ios")]
    crate::ipad::next();
    crate::quit::look();
    LEFT.store(away(), Relaxed);
    crate::move_hand();
    crate::script::next();
    turn_wheel(crate::wheel_turned());
    crate::hold::next();
    crate::popmenu::next();
    crate::field::next();
    crate::focus::next();
}

/// Notches in a turn by `by`, `quiet` frames after the last one. A touchpad tells of a small part of
/// one in every frame; one by itself is a whole notch of a mouse, however small a Mac makes it.
fn notches(by: f32, quiet: u32) -> f32 {
    let n = by / NOTCH;
    if n != 0.0 && n.abs() < 1.0 && quiet > STILL { n.signum() } else { n }
}

fn turn_wheel(by: f32) {
    let (_, quiet, left) = WHEEL.get();
    let turn = notches(by, quiet);
    WHEEL.set(if turn == 0.0 { (0.0, quiet.saturating_add(1), left) } else { (turn, 0, if quiet > STILL { 0.0 } else { left }) });
}

/// Notches the wheel turned in this frame; back is less than none.
pub fn wheel() -> f32 {
    WHEEL.get().0
}

/// The same in whole steps, `by` to a notch. What is left of one counts with the next turn.
pub fn wheel_steps(by: usize) -> i32 {
    let (turn, quiet, left) = WHEEL.get();
    let all = left + turn * by as f32;
    WHEEL.set((turn, quiet, all.fract()));
    all.trunc() as i32
}

/// The clock of all that is seen and heard, `--monkey` and `--headless` have ones of their own.
pub fn get_time() -> f64 {
    if crate::monkey::on() {
        crate::monkey::time()
    } else if crate::headless::on() {
        crate::headless::time()
    } else {
        macroquad::time::get_time()
    }
}

/// How long the last frame took.
pub fn get_frame_time() -> f32 {
    if crate::monkey::on() {
        crate::monkey::frame_time()
    } else if crate::headless::on() {
        crate::headless::FRAME_TIME as f32
    } else {
        macroquad::time::get_frame_time()
    }
}

/// Films and the menu's song stand still while another program is in front.
pub fn left() -> bool {
    LEFT.load(Relaxed)
}

/// A run that makes a picture of the main menu, or one of a script: nobody has it in front.
pub static UNWATCHED: LazyLock<bool> =
    LazyLock::new(|| std::env::args().any(|a| a == "--main-menu-shot" || a == "--script" || a == "--headless"));

/// Another program's window is in front.
pub fn away() -> bool {
    !*UNWATCHED && !crate::monkey::on() && !crate::screen::in_front()
}

#[cfg(windows)]
mod windows {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDC(window: isize) -> isize;
        fn ReleaseDC(window: isize, dc: isize) -> i32;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetDeviceCaps(dc: isize, index: i32) -> i32;
    }

    thread_local! {
        /// When the next frame is due.
        static DUE: Cell<Option<Instant>> = const { Cell::new(None) };
        static REFRESH: Duration = refresh();
    }

    /// Time of one picture of the screen.
    fn refresh() -> Duration {
        const VREFRESH: i32 = 116;
        let hz = unsafe {
            // else a sleep lasts up to 15.6 ms
            timeBeginPeriod(1);
            let dc = GetDC(0);
            let hz = GetDeviceCaps(dc, VREFRESH);
            ReleaseDC(0, dc);
            hz
        };
        // 0 and 1 stand for "the default"
        Duration::from_secs_f64(1.0 / f64::from(if hz > 1 { hz } else { 60 }))
    }

    /// Until this frame is due; a late one goes at once.
    pub fn wait() {
        // the card can work meanwhile
        unsafe {
            macroquad::window::get_internal_gl().flush();
            macroquad::miniquad::gl::glFlush();
        }
        let period = REFRESH.with(|r| *r);
        let now = Instant::now();
        let due = DUE.get().unwrap_or(now);
        if let Some(left) = due.checked_duration_since(now) {
            // a sleep ends up to a millisecond late: the rest is waited out
            std::thread::sleep(left.saturating_sub(Duration::from_millis(1)));
            while Instant::now() < due {
                std::hint::spin_loop();
            }
        }
        DUE.set(Some(due.max(now) + period));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_turns_whole_notches_and_a_touchpad_parts_of_one() {
        assert_eq!([NOTCH, -NOTCH, 2.0 * NOTCH, 0.0].map(|by| notches(by, 0)), [1.0, -1.0, 2.0, 0.0]);
        // the first small turn after a rest counts whole, those that follow by their way
        assert_eq!([notches(NOTCH * 0.25, 100), notches(-NOTCH * 0.25, 0)], [1.0, -0.25]);
        for _ in 0..9 {
            turn_wheel(0.0);
        }
        let mut steps = |by: f32| {
            turn_wheel(NOTCH * by);
            wheel_steps(3)
        };
        assert_eq!([0.25, 0.25, 0.25, 0.25, 0.0, -1.0].map(&mut steps), [3, 0, 1, 1, 0, -2], "three rows to a notch");
        assert_eq!(wheel(), -1.0);
    }
}
