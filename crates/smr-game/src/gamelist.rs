//! The list above the minimap: the player's trains or the goods
//! with their prices, under two tabs. A tab opens it, the round button closes it. A good pointed
//! at or chosen shows on the minimap where it is made and where it is wanted.

use crate::options::Options;
use crate::ui::{self, Face, Fill, UiTex};
use crate::{is_mouse_button_down, reports, slide, tips};
use macroquad::prelude::*;
use smr_game::game::Game;
use smr_game::lang;
use smr_game::players::money;

const W: f32 = 238.0;
/// A row's height; twelve fit.
const ROW: f32 = 20.0;
const MOST: usize = 12;
/// The tabs and the round button's bar, above the rows.
const HEAD: f32 = 71.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Trains,
    Goods,
}

#[derive(Default)]
pub struct GameList {
    pub open: Option<Kind>,
    /// The chosen good.
    good: Option<usize>,
    /// Pixels rolled away at the top.
    rolled: usize,
}

/// What a click on a row asks for: `true` when the train was already the chosen one.
pub struct Picked(pub usize, pub bool);

/// The player's trains, or the goods from the cheapest up.
fn rows(game: &Game, kind: Kind) -> Vec<usize> {
    match kind {
        Kind::Trains => (0..game.trains.len()).filter(|&i| game.trains[i].owner == game.actor).collect(),
        Kind::Goods => {
            let mut v: Vec<usize> = game.world.available_goods().collect();
            v.sort_by_key(|&g| game.price_for_you(g));
            v
        }
    }
}

impl GameList {
    /// Rows shown at once: never more than there are goods.
    fn shown(&self, game: &Game) -> usize {
        self.open.map_or(0, |k| rows(game, k).len().min(game.world.goods.len()).min(MOST))
    }

    /// Where the rows are seen; when there are more they roll beside a scroll bar.
    fn field(&self, game: &Game) -> Rect {
        let r = self.rect(game);
        Rect::new(r.x + 8.0, r.y + HEAD, W - 16.0, self.shown(game) as f32 * ROW)
    }

    /// The whole panel; its foot lies under the main panel. Closed it is only the tabs.
    pub fn rect(&self, game: &Game) -> Rect {
        let y = screen_height() - 255.0;
        match self.open {
            None => Rect::new(19.0, y, W, 68.0),
            Some(_) => {
                let rows = self.shown(game) as f32 * ROW;
                Rect::new(19.0, y - rows - 31.0, W, rows + 88.0)
            }
        }
    }

    fn tab(r: Rect, i: usize) -> Rect {
        Rect::new(r.x + 52.0 + i as f32 * 69.0, r.y + 7.0, 64.0, 27.0)
    }

    /// The row under the mouse, as a train or a good.
    fn at(&self, game: &Game, m: Vec2) -> Option<usize> {
        let (f, all) = (self.field(game), rows(game, self.open?));
        let more = all.len() as f32 * ROW - f.h;
        let k = (m.y - f.y + (self.rolled as f32).min(more)) / ROW;
        (f.contains(m) && (more <= 0.0 || m.x < f.x + f.w - 16.0)).then(|| all.get(k as usize).copied())?
    }

    /// The good whose places the minimap marks: the one pointed at, else the chosen one.
    pub fn marked(&self, game: &Game, m: Vec2) -> Option<usize> {
        (self.open? == Kind::Goods).then(|| self.at(game, m).or(self.good))?
    }

    pub fn show(&mut self, k: Option<Kind>) {
        if k != self.open {
            (self.open, self.good, self.rolled) = (k, None, 0);
        }
    }

    /// A click on the panel: `Some` when a tab, the head or a row took it, and the train chosen by it.
    pub fn click(&mut self, game: &Game, m: Vec2, train: Option<usize>) -> Option<Option<Picked>> {
        let r = self.rect(game);
        for (i, k) in [Kind::Trains, Kind::Goods].into_iter().enumerate() {
            if Self::tab(r, i).contains(m) {
                self.show(Some(k));
                return Some(None);
            }
        }
        if self.open.is_some() && Rect::new(r.x + 52.0, r.y + 44.0, W - 104.0, 22.0).contains(m) {
            self.show(None);
            return Some(None);
        }
        let i = self.at(game, m)?;
        if self.open == Some(Kind::Goods) {
            self.good = Some(i);
            return Some(None);
        }
        Some(Some(Picked(i, train == Some(i))))
    }

    /// Drawn before the main panel, which covers its foot.
    pub fn draw(&mut self, game: &Game, tex: &mut UiTex, opts: &Options, train: Option<usize>, m: Vec2) {
        let r = self.rect(game);
        if let Some(t) = tex.tga("mainingame/Int_Main_TrainGoodspanel.tga") {
            let part = if self.open.is_some() { t.height() } else { r.h };
            let edge = if self.open.is_some() { [7.0, 75.0, 8.0, 0.0] } else { [0.0; 4] };
            ui::nine(&t, Rect::new(0.0, 0.0, t.width(), part), r, edge, Fill::Stretch, WHITE);
        }
        if let Some(t) = tex.tga("mainingame/MiniMap_Train_Package.tga") {
            for i in 0..2 {
                let b = Self::tab(r, i);
                let state = if !b.contains(m) {
                    0.0
                } else if is_mouse_button_down(MouseButton::Left) {
                    2.0
                } else {
                    1.0
                };
                draw_texture_ex(
                    &t,
                    b.x,
                    b.y,
                    WHITE,
                    DrawTextureParams {
                        source: Some(Rect::new(i as f32 * 64.0, state * 27.0, 64.0, 27.0)),
                        dest_size: Some(vec2(64.0, 27.0)),
                        ..Default::default()
                    },
                );
            }
        }
        tips::over(Self::tab(r, 0), m, tips::TRAIN_LIST);
        tips::over(Self::tab(r, 1), m, tips::GOODS_LIST);
        let Some(kind) = self.open else { return };
        let skin = tex.tga("mainingame/Int_Main_TrainGoods_Default.tga");
        let all = rows(game, kind);
        let (rolled, f) = ui::rolling(tex, self.field(game), all.len() as f32 * ROW, false, self.rolled, m);
        self.rolled = rolled;
        let over = self.at(game, m);
        reports::clip(Some(f));
        for (k, &i) in all.iter().enumerate() {
            let b = Rect::new(f.x, f.y + k as f32 * ROW - rolled as f32, f.w, ROW);
            if b.y + ROW <= f.y || b.y >= f.y + f.h {
                continue;
            }
            crate::monkey::spot(b);
            if over == Some(i) {
                tips::over(b, m, if kind == Kind::Goods { tips::LISTED_GOOD } else { tips::listed_train(slide::listed(game, i, opts)) });
            }
            let chosen = if kind == Kind::Goods { self.good == Some(i) } else { train == Some(i) };
            // Normal, Highlighted, Selected
            let state = if chosen {
                2.0
            } else if over == Some(i) {
                1.0
            } else {
                0.0
            };
            if let Some(t) = &skin {
                let h = t.height() / 3.0;
                ui::nine(t, Rect::new(0.0, state * h, t.width(), h), b, [5.0, 2.0, 5.0, 2.0], Fill::Stretch, WHITE);
            }
            // from edge to edge of the row
            let y = b.y + 13.0;
            match kind {
                Kind::Trains => {
                    // a name of its own is yellow
                    let c = if game.trains[i].title.is_some() { ui::NAMED } else { WHITE };
                    ui::caps(&fit(&game.train_name(i), b.w), b.x, y, 12.0, c);
                }
                Kind::Goods => {
                    let g = &game.world.goods[i];
                    if let Some(t) = tex.get(&g.pictures.tiny) {
                        draw_texture_ex(&t, b.x, b.y, WHITE, DrawTextureParams { dest_size: Some(vec2(16.0, ROW)), ..Default::default() });
                    }
                    ui::caps(&g.name, b.x + 16.0, y, 12.0, Color::from_rgba(g.color[0], g.color[1], g.color[2], 255));
                    let price = money(game.price_for_you(i) as i64);
                    ui::caps(&price, b.x + b.w - ui::caps_width(&price, 12.0), y, 12.0, WHITE);
                }
            }
        }
        reports::clip(None);
    }
}

/// `s` cut to `w` pixels.
fn fit(s: &str, w: f32) -> String {
    let s = lang::tr(s);
    let mut n = s.chars().count();
    let cut = |n: usize| s.chars().take(n).collect::<String>();
    while n > 0 && ui::typed_width(&cut(n), 12.0, Face::City) > w {
        n -= 1;
    }
    lang::done(&cut(n));
    cut(n)
}
