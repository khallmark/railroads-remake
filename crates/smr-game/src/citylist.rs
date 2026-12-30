//! "Jump to city.": a small window in the middle of the running game with all its
//! cities by name in a drop-down list. OK puts the camera over the chosen one.

use crate::droplist::DropList;
use crate::ui::{self, Face, UiTex};
use crate::{focus, hold, is_key_pressed, is_mouse_button_pressed};
use macroquad::prelude::*;

const TITLE: &str = crate::windows::CITIES;
const BUTTONS: [&str; 2] = ["OK", "Cancel"];

pub struct CityList {
    /// The names in order, each with its city.
    names: Vec<(String, usize)>,
    chosen: usize,
    list: DropList,
}

pub enum Answer {
    Cancel,
    Jump(usize),
}

impl CityList {
    pub fn new<'a>(cities: impl Iterator<Item = &'a str>) -> Self {
        let mut names: Vec<(String, usize)> = cities.enumerate().map(|(i, n)| (n.to_string(), i)).collect();
        names.sort();
        Self { names, chosen: 0, list: DropList::SHUT }
    }

    /// The window, wide enough for the longest name, its list, OK and Cancel.
    fn places(&self) -> (Rect, Rect, [Rect; 2]) {
        let wide = BUTTONS.map(ui::push_width);
        let name = self.names.iter().map(|n| ui::said(&n.0, 14.0, Face::Bold)).fold(0.0, f32::max);
        let r = hold::moved(TITLE, ui::centred((wide[0] + wide[1]).max(name.ceil() + 26.0) + 60.0, 115.0));
        let c = ui::inside(r);
        let button = |x: f32, w: f32| Rect::new(x + 3.0, c.y + c.h - 21.0, w - 6.0, 19.0);
        let right = c.x + c.w;
        let buttons = [button(right - wide[1] - wide[0], wide[0]), button(right - wide[1], wide[1])];
        (r, Rect::new(c.x + 3.0, c.y + 3.0, c.w - 6.0, ui::COMBO), buttons)
    }

    pub fn covers(&self, m: Vec2) -> bool {
        let (r, list, _) = self.places();
        r.contains(m) || self.list.covers(list, self.names.len(), m)
    }

    /// Is the list down? Then all keys are its own.
    pub fn is_down(&self) -> bool {
        self.list.is_down()
    }

    /// What this frame's click or key says; None: it stays. It has the `keys` when it is in front.
    pub fn answer(&mut self, mouse: Vec2, keys: bool) -> Option<Answer> {
        let (r, list, [ok, cancel]) = self.places();
        hold::drag(TITLE, r, mouse);
        let was_down = self.list.holds(list, self.names.len(), mouse);
        self.list.focus = keys && focus::on(list);
        if let Some(k) = self.list.update(list, self.names.len(), self.chosen, mouse) {
            self.chosen = k;
        }
        if was_down {
            return None;
        }
        let click = is_mouse_button_pressed(MouseButton::Left);
        if keys && is_key_pressed(KeyCode::Escape) || click && cancel.contains(mouse) {
            return Some(Answer::Cancel);
        }
        (keys && crate::enter_pressed() || click && ok.contains(mouse)).then(|| self.agreed())
    }

    /// OK: the first city by name, if nothing else was chosen.
    fn agreed(&self) -> Answer {
        self.names.get(self.chosen).map_or(Answer::Cancel, |n| Answer::Jump(n.1))
    }

    pub fn draw(&mut self, tex: &mut UiTex, mouse: Vec2) {
        let (r, list, buttons) = self.places();
        ui::window(r, TITLE);
        for (b, label) in buttons.iter().zip(BUTTONS) {
            ui::button(*b, label, mouse);
        }
        let labels: Vec<&str> = self.names.iter().map(|n| n.0.as_str()).collect();
        ui::combo(tex, list, labels.get(self.chosen).unwrap_or(&""), self.list.state(list, mouse));
        focus::first(list);
        self.list.draw(tex, list, &labels, mouse);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cities_stand_by_name_and_ok_goes_to_the_first_or_the_chosen() {
        let mut list = CityList::new(["York", "Albany", "New York", "Erie"].into_iter());
        assert_eq!(list.names.iter().map(|n| n.1).collect::<Vec<_>>(), [1, 3, 2, 0]);
        assert!(matches!(list.agreed(), Answer::Jump(1)));
        list.chosen = 2;
        assert!(matches!(list.agreed(), Answer::Jump(2)));
    }
}
