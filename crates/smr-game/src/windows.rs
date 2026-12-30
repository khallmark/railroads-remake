//! The windows that stand over the running game, and which of them lies over which (ours: the
//! original's have a fixed order). A press brings a window to the front; the mouse reaches only the
//! one on top where it is, and Esc and Enter the one in front.
//!
//! Windows that wait for an answer (options, questions, saved games) are not among them: they lie
//! over all of these.

use crate::hold;
use std::cell::RefCell;

/// A window by the name it is moved by ([`hold::drag`]).
pub type Name = &'static str;

pub const LOG: Name = "Game Alert Log";
pub const CITIES: Name = "Jump to city.";
pub const NAMING: Name = "Name Train";
pub const PAINT: Name = "Customize Train";
pub const PAUSED: Name = "Game Paused";
pub const AUCTION: Name = "Auction";

/// These open by themselves: behind the others, so that nobody's typing goes elsewhere. They have no
/// Esc of their own.
const QUIET: [Name; 2] = [PAUSED, AUCTION];

#[derive(Default)]
struct Stack {
    /// From the one at the back to the one in front.
    all: Vec<Name>,
    /// The one the mouse is on.
    over: Option<Name>,
}

thread_local!(static STACK: RefCell<Stack> = RefCell::new(Stack::default()));

impl Stack {
    /// The windows `open` in this frame, each with whether the mouse is in it. A press raises the one
    /// on top there. The one that is `carried` keeps the mouse, however fast that goes.
    fn arrange(&mut self, open: &[(Name, bool)], press: bool, carried: Option<Name>) {
        self.all.retain(|n| open.iter().any(|o| o.0 == *n));
        for &(name, _) in open {
            if !self.all.contains(&name) {
                let at = if QUIET.contains(&name) { 0 } else { self.all.len() };
                self.all.insert(at, name);
            }
        }
        let under = |n: &&Name| open.iter().any(|o| o.0 == **n && o.1);
        self.over = carried.filter(|n| self.all.contains(n)).or(self.all.iter().rev().find(under).copied());
        if press && let Some(name) = self.over {
            self.all.retain(|n| *n != name);
            self.all.push(name);
        }
    }

    fn front(&self) -> Option<Name> {
        self.all.iter().rev().find(|n| !QUIET.contains(n)).copied()
    }
}

/// The frame begins with these windows open, each with whether the mouse is in it.
pub fn arrange(open: &[(Name, bool)], press: bool) {
    STACK.with_borrow_mut(|s| s.arrange(open, press, hold::carried()));
}

/// The window the mouse is on.
pub fn over() -> Option<Name> {
    STACK.with_borrow(|s| s.over)
}

/// The one Esc and Enter go to.
pub fn front() -> Option<Name> {
    STACK.with_borrow(Stack::front)
}

/// Is it before all others? Then what is typed is its own.
pub fn first(name: Name) -> bool {
    STACK.with_borrow(|s| s.all.last() == Some(&name))
}

/// All of them, in the order they are drawn in.
pub fn all() -> Vec<Name> {
    STACK.with_borrow(|s| s.all.clone())
}

/// The mouse as the window `name` sees it: elsewhere while another one is between them.
pub fn hand(name: Name, mouse: macroquad::prelude::Vec2) -> macroquad::prelude::Vec2 {
    if over() == Some(name) { mouse } else { macroquad::prelude::Vec2::NEG_ONE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_reaches_and_raises_only_the_window_on_top() {
        let mut s = Stack::default();
        s.arrange(&[(LOG, false)], false, None);
        // the newer one lies over it where both are
        s.arrange(&[(LOG, true), (CITIES, true)], true, None);
        assert_eq!((s.over, s.all.clone()), (Some(CITIES), vec![LOG, CITIES]));
        // pressed beside that one, the log comes to the front and takes the place where both are
        s.arrange(&[(LOG, true), (CITIES, false)], true, None);
        assert_eq!((s.over, s.front()), (Some(LOG), Some(LOG)));
        s.arrange(&[(LOG, true), (CITIES, true)], false, None);
        assert_eq!(s.over, Some(LOG));
        // no press, no change; closed, it leaves the keys to the next
        s.arrange(&[(CITIES, false)], false, None);
        assert_eq!((s.over, s.front()), (None, Some(CITIES)));
    }

    #[test]
    fn what_opens_by_itself_takes_neither_the_front_nor_the_keys() {
        let mut s = Stack::default();
        s.arrange(&[(NAMING, false)], false, None);
        s.arrange(&[(NAMING, false), (AUCTION, false), (PAUSED, false)], false, None);
        assert_eq!((s.all.last(), s.front()), (Some(&NAMING), Some(NAMING)));
        // clicked it is in front, but Esc still goes to the one that has a use for it
        s.arrange(&[(NAMING, false), (AUCTION, true), (PAUSED, false)], true, None);
        assert_eq!((s.all.last(), s.front()), (Some(&AUCTION), Some(NAMING)));
    }

    #[test]
    fn a_window_on_its_way_keeps_the_mouse() {
        let mut s = Stack::default();
        s.arrange(&[(LOG, false), (PAINT, true)], false, Some(LOG));
        assert_eq!(s.over, Some(LOG));
        s.arrange(&[(PAINT, true)], false, Some(LOG));
        assert_eq!(s.over, Some(PAINT));
    }
}
