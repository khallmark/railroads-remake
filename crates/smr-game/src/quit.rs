//! Closing the window: its X, Alt+F4, on a Mac Command+Q. A game on is asked about
//! first, over whatever is open; without one the program ends at once.

use macroquad::miniquad::window::order_quit;
use macroquad::prelude::{is_quit_requested, prevent_quit};
use std::cell::Cell;

thread_local! {
    static GAME: Cell<bool> = const { Cell::new(false) };
    /// Frames until the window is to close: 1 is now, 0 not at all.
    static WANTED: Cell<u32> = const { Cell::new(0) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
}

/// Is a game on that would be lost? The window no longer closes by itself.
pub fn game(on: bool) {
    prevent_quit();
    GAME.set(on);
}

/// A new frame: was the window closed since the last one?
pub fn look() {
    if WANTED.get() > 1 {
        WANTED.set(WANTED.get() - 1);
    }
    if is_quit_requested() && !ASKING.get() {
        // out of the task bar it needs some frames to have a size again
        WANTED.set(if GAME.get() && crate::screen::restore() { 6 } else { 1 });
    }
}

/// To be answered in this frame, by the one who takes it.
pub fn take() -> bool {
    let now = WANTED.get() == 1;
    if now {
        WANTED.set(0);
    }
    now
}

/// "Are you sure you want to exit the game?", one at a time.
pub async fn ask() -> bool {
    crate::field::forget();
    ASKING.set(true);
    let yes = crate::ask_yes("Are you sure?", &format!("Are you sure you want to exit the game?\n{}", crate::LOSE)).await;
    ASKING.set(false);
    yes
}

/// The end of a frame in which nobody took it.
pub async fn answer() {
    if !GAME.get() || crate::monkey::on() || crate::headless::on() || ask().await {
        order_quit();
    }
}
