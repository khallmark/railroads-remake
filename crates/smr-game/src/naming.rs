//! "Name Train": a small window in the corner of the running game with the train's
//! name to change. OK gives the train the new one.

use crate::ui::{self, UiTex};
use crate::{enter_pressed, field, focus, hold, is_key_pressed, is_mouse_button_pressed, popmenu};
use macroquad::prelude::{KeyCode, MouseButton, Rect, Vec2};

/// Letters a name can have.
const MOST: usize = 42;
const TITLE: &str = crate::windows::NAMING;
const BUTTONS: [&str; 2] = ["OK", "Cancel"];

pub struct Naming {
    /// Number of the train.
    pub train: usize,
    text: String,
    sel: field::Sel,
    /// Width of the line, as long as the first name needs.
    wide: f32,
}

pub enum Answer {
    Cancel,
    Name(String),
}

impl Naming {
    pub fn new(train: usize, name: String) -> Self {
        field::forget();
        let wide = field::width(&name);
        Self { train, sel: field::Sel::new(0, name.chars().count()), text: name, wide }
    }

    /// The window, its line, OK and Cancel.
    fn places(&self) -> (Rect, Rect, [Rect; 2]) {
        let wide = BUTTONS.map(ui::push_width);
        let r = hold::moved(TITLE, Rect::new(13.0, 11.0, (wide[0] + wide[1]).max(self.wide + 6.0) + 54.0, 111.0));
        let c = ui::inside(r);
        let button = |x: f32, w: f32| Rect::new(x + 3.0, c.y + c.h - 21.0, w - 6.0, 18.0);
        let right = c.x + c.w;
        let buttons = [button(right - wide[1] - wide[0], wide[0]), button(right - wide[1], wide[1])];
        (r, Rect::new(c.x + 3.0, c.y + 3.0, c.w - 6.0, field::HEIGHT), buttons)
    }

    pub fn covers(&self, m: Vec2) -> bool {
        popmenu::is_open() || self.places().0.contains(m)
    }

    /// What this frame's typing, click or key says; None: it stays. Without `hand` the mouse is
    /// on another window over this one; it has the `keys` when it is in front.
    pub fn answer(&mut self, mouse: Vec2, hand: bool, keys: bool) -> Option<Answer> {
        let (r, line, [ok, cancel]) = self.places();
        let on = keys && focus::on(line);
        if on {
            field::typed(&mut self.text, &mut self.sel, MOST);
        }
        hold::drag(TITLE, r, if hand { mouse } else { Vec2::NEG_ONE });
        if hand {
            field::picked(line, &mut self.text, &mut self.sel, on, MOST);
        }
        let click = hand && is_mouse_button_pressed(MouseButton::Left);
        if keys && is_key_pressed(KeyCode::Escape) || click && cancel.contains(mouse) {
            return Some(Answer::Cancel);
        }
        (keys && enter_pressed() || click && ok.contains(mouse)).then(|| self.agreed())
    }

    /// OK: a name of spaces changes nothing.
    fn agreed(&self) -> Answer {
        match self.text.trim() {
            "" => Answer::Cancel,
            name => Answer::Name(name.chars().take(MOST).collect()),
        }
    }

    pub fn draw(&mut self, tex: &mut UiTex, mouse: Vec2) {
        let (r, line, buttons) = self.places();
        let on = focus::on(line);
        ui::window(r, TITLE);
        field::draw(tex, line, &self.text, &mut self.sel, on);
        focus::first(line);
        for (b, label) in buttons.iter().zip(BUTTONS) {
            ui::button(*b, label, mouse);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_loses_its_outer_spaces_and_an_empty_one_changes_nothing() {
        let agreed = |text: &str| Naming { train: 0, text: text.into(), sel: field::Sel::new(0, 0), wide: 0.0 }.agreed();
        assert!(matches!(agreed("  The <Flyer> "), Answer::Name(n) if n == "The <Flyer>"));
        assert!(matches!(agreed("   "), Answer::Cancel));
    }
}
