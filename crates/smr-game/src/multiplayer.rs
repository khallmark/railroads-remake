//! Multiplayer dispatch board. Presentation has no mutable access to the simulation.
use macroquad::prelude::*;
use smr_game::session::{Chart, Mode, Notice, Room, wire::*};
use std::path::Path;

const INK: Color = color_u8!(19, 35, 42, 255);
const CARD: Color = color_u8!(32, 54, 62, 255);
const BUTTON: Color = color_u8!(48, 75, 81, 255);
const PAPER: Color = color_u8!(250, 242, 213, 255);
const MUTED: Color = color_u8!(169, 199, 192, 255);
const AMBER: Color = color_u8!(252, 192, 83, 255);
fn line_color(i: u8) -> Color {
    [AMBER, SKYBLUE, PINK, LIME, ORANGE, VIOLET, BEIGE, GREEN, RED, LIGHTGRAY, MAGENTA][i as usize % 11]
}
fn label(text: &str, x: f32, y: f32, size: f32, color: Color) {
    draw_text(text, x, y, size, color);
}
fn middle(text: &str, x: f32, y: f32, size: f32, color: Color) {
    let m = measure_text(text, None, size as u16, 1.);
    label(text, x - m.width / 2., y + m.height / 2., size, color)
}
struct Canvas {
    w: f32,
    h: f32,
    p: Vec2,
    click: bool,
}
impl Canvas {
    fn begin() -> Self {
        let scale = (screen_width() / 1160.).min(screen_height() / 760.).max(0.1);
        let (w, h) = (screen_width() / scale, screen_height() / scale);
        // Macroquad inverts the screen camera's vertical zoom when rendering to the window.
        set_camera(&Camera2D { target: vec2(w / 2., h / 2.), zoom: vec2(2. / w, 2. / h), ..Default::default() });
        clear_background(INK);
        Self { w, h, p: Vec2::from(crate::mouse_position()) / scale, click: crate::is_mouse_button_pressed(MouseButton::Left) }
    }
    fn button(&self, x: f32, y: f32, w: f32, title: &str, accent: bool) -> bool {
        let at = Rect::new(x, y, w, 46.).contains(self.p);
        draw_rectangle(
            x,
            y,
            w,
            46.,
            if accent {
                AMBER
            } else if at {
                MUTED
            } else {
                BUTTON
            },
        );
        middle(title, x + w / 2., y + 22., 20., if accent || at { INK } else { PAPER });
        at && self.click
    }
}
async fn next() {
    set_default_camera();
    crate::pace::next_frame().await;
}

#[cfg(not(target_os = "ios"))]
fn paste() -> String {
    macroquad::miniquad::window::clipboard_get().unwrap_or_default()
}
#[cfg(not(target_os = "ios"))]
fn copy(value: &str) {
    macroquad::miniquad::window::clipboard_set(value);
}
#[cfg(target_os = "ios")]
fn copy(value: &str) {
    unsafe extern "C" {
        fn ipad_copy_invite(value: *const std::ffi::c_char);
    }
    if let Ok(text) = std::ffi::CString::new(value) {
        // UIKit copies this string synchronously on the app thread.
        unsafe { ipad_copy_invite(text.as_ptr()) }
    }
}
#[cfg(target_os = "ios")]
fn paste() -> String {
    unsafe extern "C" {
        fn ipad_read_invite(data: *mut u8, size: usize);
    }
    let mut bytes = [0u8; 514];
    // The native helper writes at most the provided capacity and terminates with NUL.
    unsafe {
        ipad_read_invite(bytes.as_mut_ptr(), bytes.len());
    }
    std::ffi::CStr::from_bytes_until_nul(&bytes).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

pub async fn lobby(install: &Path) {
    let mut maps = smr_game::world::scenarios(install);
    maps.retain(|(name, _)| name != "Tutorial");
    maps.extend(smr_game::maps::all().into_iter().map(|m| (m.id, m.title)));
    if maps.is_empty() {
        return;
    }
    let mut index = maps.iter().position(|(k, _)| k == "US_East").unwrap_or_default();
    let (mut humans, mut ai, mut internet) = (2, 0, false);
    let mut error = String::new();
    let mut frame = 0u32;
    loop {
        let c = Canvas::begin();
        let (x, y) = (c.w / 2. - 408., c.h / 2. - 298.);
        draw_rectangle(x, y, 816., 596., CARD);
        draw_rectangle(x, y, 816., 5., AMBER);
        label("RAILROADS    /    ENHANCED", x + 44., y + 55., 21., AMBER);
        label("Multiplayer", x + 42., y + 117., 55., PAPER);
        label("Choose the same map and network as your friends.", x + 44., y + 155., 23., MUTED);
        let left = x + 44.;
        if c.button(left, y + 186., 52., "<", false) {
            index = (index + maps.len() - 1) % maps.len();
        }
        if c.button(x + 720., y + 186., 52., ">", false) {
            index = (index + 1) % maps.len();
        }
        middle(&maps[index].1, c.w / 2., y + 209., 26., PAPER);
        if c.button(left, y + 259., 230., &format!("{humans} human railroads"), false) {
            humans = 2 + (humans - 1) % 3;
            ai = ai.min(11 - humans);
        }
        if c.button(left + 248., y + 259., 230., &format!("{ai} AI rivals"), false) {
            ai = (ai + 1) % (12 - humans);
        }
        if c.button(left + 496., y + 259., 232., if internet { "Internet" } else { "Local network" }, false) {
            internet = !internet;
        }
        label(
            if internet {
                "Internet uses iroh public relays. Share invitations privately."
            } else {
                "LAN uses a direct local connection. No account required."
            },
            left,
            y + 345.,
            21.,
            MUTED,
        );
        let mut launch = None;
        if c.button(left, y + 374., 230., "Host game", true) {
            launch = Some(Mode::Host { humans, ai, internet, resume: false });
        }
        if c.button(left + 248., y + 374., 230., "Resume as host", false) {
            launch = Some(Mode::Host { humans, ai, internet, resume: true });
        }
        if c.button(left + 496., y + 374., 232., "Paste invite & join", false) {
            let s = paste();
            if s.split('|').next() != Some(INVITE_VERSION) {
                error = "Copy a private invitation first.".into();
            } else if s.contains("|https://") != internet {
                error = "Select the same network mode as the host.".into();
            } else {
                launch = Some(Mode::Join(s));
            }
        }
        label(&error.chars().take(71).collect::<String>(), left, y + 470., 20., AMBER);
        if c.button(left, y + 505., 172., if cfg!(target_os = "ios") { "Solo game" } else { "Back" }, false)
            || is_key_pressed(KeyCode::Escape)
        {
            break;
        }
        #[cfg(target_os = "ios")]
        {
            unsafe extern "C" {
                fn ipad_status(value: *const std::ffi::c_char);
            }
            // Static NUL-terminated accessibility text.
            unsafe {
                ipad_status(c"Multiplayer, Host game, Paste invite and join".as_ptr());
            }
        }
        if crate::headless::on() {
            frame += 1;
            let cli = crate::headless::cli();
            if let Some(path) = cli.shot_path(frame) {
                crate::screen_picture().export_png(&path.to_string_lossy());
            }
            if frame >= cli.stop_frame(&[], false).unwrap_or(1) {
                crate::headless::finish();
                break;
            }
            next().await;
            continue;
        }
        next().await;
        if let Some(mode) = launch {
            error = match Room::launch(install.to_owned(), maps[index].0.clone(), mode) {
                Ok(room) => play(room, &maps[index].1).await,
                Err(e) => e.to_string(),
            };
        }
    }
    set_default_camera();
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Line,
    Link,
    Train,
    Station,
    Extend,
    Cut,
    Remove,
    Upgrade,
    Manage,
    Route,
    Industry,
    Trade,
}
const TOOLS: [(&str, Tool); 12] = [
    ("New line", Tool::Line),
    ("Connect", Tool::Link),
    ("Buy train", Tool::Train),
    ("Station", Tool::Station),
    ("Extend", Tool::Extend),
    ("Junction", Tool::Cut),
    ("Demolish", Tool::Remove),
    ("Upgrade", Tool::Upgrade),
    ("Trains", Tool::Manage),
    ("Reroute", Tool::Route),
    ("Industries", Tool::Industry),
    ("Shares", Tool::Trade),
];
struct Board {
    tool: Tool,
    focus: Vec2,
    zoom: f32,
    first: Option<(u64, Vec2)>,
    confirm: Option<Order>,
    train: Option<TrainId>,
    company: usize,
    factory: usize,
    heading: f32,
    ledger: Vec<(String, i64)>,
    show_ledger: bool,
    decision: Option<Buyout>,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            tool: Tool::Line,
            focus: Vec2::ZERO,
            zoom: 1.,
            first: None,
            confirm: None,
            train: None,
            company: 0,
            factory: 0,
            heading: 0.,
            ledger: Vec::new(),
            show_ledger: false,
            decision: None,
        }
    }
}
fn xy(p: Point) -> Vec2 {
    vec2(p[0], -p[1])
}
fn nearest<T: Copy>(p: Vec2, items: impl Iterator<Item = (T, Vec2)>) -> Option<(T, Vec2)> {
    items.filter(|(_, q)| q.distance(p) < 32.).min_by(|(_, a), (_, b)| a.distance(p).total_cmp(&b.distance(p)))
}

/// A disconnect may lose the request or only its reply. In either case the same
/// sequence is safe to submit again. Never renumber a purchase on reconnect.
fn resume_order(pending: Option<Request>, epoch: u64, next: u64) -> Result<Option<Request>, &'static str> {
    let Some(request) = pending else { return Ok(None) };
    if request.epoch != epoch || request.seq != next && request.seq.checked_add(1) != Some(next) {
        return Err("The host has a different order history");
    }
    Ok(Some(request))
}

async fn play(room: Room, name: &str) -> String {
    let mut chart = None;
    let mut view = Replica::default();
    let mut board = Board::default();
    let mut seat = None;
    let mut seq = 1;
    let mut status = "Loading the railway...".to_string();
    let mut prev = std::collections::HashMap::new();
    let mut moved = get_time();
    let mut leaving = false;
    let mut pending: Option<Request> = None;
    let mut rejoining = false;
    let mut syncing = false;
    loop {
        loop {
            let msg = match room.notices.try_recv() {
                Ok(msg) => msg,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return "Match ended".into(),
            };
            match msg {
                Notice::Error(e) | Notice::Message(Output::Refused(e)) => {
                    set_default_camera();
                    return e;
                }
                Notice::RuleFailure => status = "Scenario update rejected. Previous rules retained.".into(),
                Notice::Loaded(mut map) => {
                    let tex = Texture2D::from_rgba8(512, 512, &map.terrain);
                    smr_game::players::set_currency(&map.currency);
                    map.terrain = Vec::new();
                    chart = Some((map, tex));
                    status = "Connecting...".into();
                }
                Notice::Invite(i, s) => {
                    copy(&s);
                    status = format!("Private invite for railroad {} copied. Expires in 10 minutes.", i + 1);
                }
                Notice::Message(Output::Welcome { seat: id, next }) => {
                    if id as usize >= MAX_SEATS || next == 0 || next == u64::MAX {
                        return "Invalid seat".into();
                    }
                    if seat.is_some_and(|previous| previous != id) {
                        return "The host changed your seat".into();
                    }
                    rejoining = seat.is_some();
                    seat = Some(id);
                    seq = next;
                    syncing = true;
                    status = format!("Railroad {} connected", id + 1);
                    #[cfg(target_os = "ios")]
                    {
                        unsafe extern "C" {
                            fn ipad_status(value: *const std::ffi::c_char);
                        }
                        // Static NUL-terminated accessibility text.
                        unsafe {
                            ipad_status(c"Connected, waiting for players".as_ptr());
                        }
                    }
                }
                Notice::Message(Output::Frame(f)) => {
                    if syncing && f.base.is_some() {
                        continue;
                    }
                    if f.state.trains != view.state.trains {
                        prev.clear();
                        prev.extend(view.state.trains.iter().map(|t| (t.id.0, t.at)));
                        moved = get_time();
                    }
                    if view.apply(*f).is_err() {
                        if syncing || !room.send(Input::Resync) {
                            return "Unable to recover the match".into();
                        }
                        syncing = true;
                    } else {
                        syncing = false;
                        if std::mem::take(&mut rejoining) {
                            match resume_order(pending, view.state.epoch, seq) {
                                Err(error) => return error.into(),
                                Ok(None) => status = "Reconnected".into(),
                                Ok(Some(request)) => {
                                    if !room.send(Input::Submit(request)) {
                                        return "Unable to confirm the last order".into();
                                    }
                                    seq = request.seq + 1;
                                    status = "Confirming the last order...".into();
                                }
                            }
                        }
                    }
                }
                Notice::Message(Output::Private { ledger, decision }) => {
                    if ledger.len() > 5 || decision.is_some_and(|d| Some(d.buyer) != seat || d.victim >= 11 || d.remaining_ms > 30_000) {
                        return "Invalid financial update".into();
                    }
                    board.ledger = ledger;
                    board.decision = decision;
                }
                Notice::Message(Output::Reply(reply)) => {
                    if pending.is_some_and(|req| req.seq == reply.seq) {
                        pending = None;
                        status = reply.error.unwrap_or_else(|| "Order accepted".into());
                    }
                }
            }
        }
        let c = Canvas::begin();
        let s = &view.state;
        if let (Some(id), Some((map, texture))) = (seat, chart.as_ref())
            && !s.companies.is_empty()
        {
            if id >= s.humans {
                return "Invalid player assignment".into();
            }
            let period = match s.speed {
                1 => 0.5,
                3 => 0.125,
                _ => 0.25,
            };
            let phase = ((get_time() - moved) / period).clamp(0., 1.) as f32;
            let mut action = board.draw(&c, &view, map, texture, id, &prev, phase);
            draw_rectangle(0., 0., c.w, 66., INK);
            draw_rectangle(0., c.h - 54., c.w, 54., INK);
            label(&format!("RR {}    {} / {}", id + 1, s.month, s.year), 20., 42., 26., line_color(id));
            label(&format!("Cash   {}", smr_game::players::money(s.companies[id as usize].cash)), 232., 42., 23., PAPER);
            if id == 0 {
                if c.button(495., 10., 97., ["Paused", "0.5x", "1x", "2x"][s.speed.min(3) as usize], false) {
                    action = Some(Order::Speed((s.speed + 1) % 4));
                }
                if c.button(602., 10., 88., "Save", false) {
                    action = Some(Order::Save);
                }
                for i in 1..s.humans {
                    if c.button(700. + (i - 1) as f32 * 104., 10., 96., &format!("Invite {}", i + 1), false) {
                        room.invite(i as usize);
                        status = "Only disconnected seats can receive a new invite.".into();
                    }
                }
            } else {
                label(&format!("Speed  {}", ["Paused", "0.5x", "1x", "2x"][s.speed.min(3) as usize]), 510., 41., 22., MUTED);
            }
            if !s.live {
                draw_rectangle(0., 66., c.w, c.h - 120., Color::new(0.035, 0.09, 0.11, 0.83));
                middle(name, c.w / 2., c.h / 2. - 110., 43., PAPER);
                middle("Waiting for every railroad to be ready", c.w / 2., c.h / 2. - 55., 26., MUTED);
                for i in 0..s.humans {
                    let x = c.w / 2. + (i as f32 - (s.humans - 1) as f32 / 2.) * 190.;
                    let ready = s.ready & (1 << i) != 0;
                    middle(&format!("RR {}   {}", i + 1, if ready { "Ready" } else { "Waiting" }), x, c.h / 2. + 8., 22., line_color(i));
                }
                action = if s.ready & (1 << id) == 0 && c.button(c.w / 2. - 105., c.h / 2. + 58., 210., "Ready", true) {
                    Some(Order::Ready)
                } else {
                    None
                };
            }
            if !s.winners.is_empty() {
                action = None;
                middle(
                    &format!("Winning railroads  {:?}", s.winners.iter().map(|i| i + 1).collect::<Vec<_>>()),
                    c.w / 2.,
                    c.h / 2.,
                    38.,
                    PAPER,
                );
            }
            if let Some(order) = action
                && !syncing
                && pending.is_none()
                && !leaving
            {
                let request = Request { epoch: s.epoch, seq, order };
                if room.send(Input::Submit(request)) {
                    pending = Some(request);
                    seq += 1;
                    status = "Waiting for the host...".into();
                } else {
                    status = "Connection busy".into();
                }
            }
            if let Some(saved) = &s.checkpoint {
                label(saved, c.w - 146., c.h - 20., 20., MUTED);
            }
        }
        if c.button(c.w - 130., 10., 112., if leaving { "Confirm" } else { "Leave" }, leaving) {
            if leaving {
                break;
            }
            leaving = true;
            status = "Leave this match? Leaving as host ends it for everyone.".into();
        }
        if leaving && c.button(c.w - 130., 70., 112., "Cancel", false) {
            leaving = false;
        }
        label(&status.chars().take(96).collect::<String>(), 20., c.h - 20., 21., PAPER);
        next().await;
    }
    set_default_camera();
    String::new()
}

impl Board {
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        c: &Canvas,
        v: &Replica,
        map: &Chart,
        tex: &Texture2D,
        id: u8,
        prev: &std::collections::HashMap<u64, Point>,
        phase: f32,
    ) -> Option<Order> {
        let s = &v.state;
        let w = c.w - 320.;
        let center = vec2(w / 2., c.h / 2. + 6.);
        let size = (c.h - 120.).min(w) * self.zoom;
        let scale = size / (map.half * 2.);
        let offset = center - self.focus * scale;
        let screen = |p: Point| offset + xy(p) * scale;
        draw_texture_ex(
            tex,
            offset.x - size / 2.,
            offset.y - size / 2.,
            WHITE,
            DrawTextureParams { dest_size: Some(Vec2::splat(size)), ..Default::default() },
        );
        for rail in &v.map.rails {
            let mut a = screen(rail.point(0.));
            for k in 1..=12 {
                let b = screen(rail.point(k as f32 / 12.));
                draw_line(a.x, a.y, b.x, b.y, 6., INK);
                draw_line(a.x, a.y, b.x, b.y, 3., line_color(rail.owner));
                a = b;
            }
        }
        let cities = || map.cities.iter().enumerate().map(|(i, (_, at))| (i as u64, screen(*at)));
        for (i, q) in cities() {
            if (0.0..w).contains(&q.x) && (66.0..c.h - 54.).contains(&q.y) {
                draw_circle(q.x, q.y, 6., INK);
                draw_circle(q.x, q.y, 4., PAPER);
                let name = &map.cities[i as usize].0;
                if self.zoom > 1.2 || i % 2 == 0 || q.distance(c.p) < 45. {
                    label(name, q.x + 9., q.y + 5., 17., INK);
                    label(name, q.x + 8., q.y + 4., 17., WHITE);
                }
            }
        }
        for station in &v.map.stations {
            let q = screen(station.at);
            draw_rectangle(q.x - 7., q.y - 7., 14., 14., INK);
            draw_rectangle(q.x - 5., q.y - 5., 10., 10., line_color(station.owner));
        }
        for train in &s.trains {
            let end = screen(train.at);
            let q = prev.get(&train.id.0).map_or(end, |&point| screen(point).lerp(end, phase));
            draw_circle(q.x, q.y, 9., INK);
            draw_circle(q.x, q.y, 6., line_color(train.owner));
            let [r, g, b] = train.color;
            draw_circle(q.x, q.y, 3., Color::from_rgba(r, g, b, 255));
        }
        if self.tool == Tool::Industry {
            for i in v.map.industries.iter().filter(|i| i.city.is_some()) {
                let q = screen(i.at);
                draw_poly(q.x, q.y, 4, 9., 0., i.owner.map_or(WHITE, line_color));
            }
        }
        if let Some((_, at)) = self.first {
            let q = offset + at * scale;
            draw_circle_lines(q.x, q.y, 14., 3., AMBER);
            if c.p.x < w {
                draw_line(q.x, q.y, c.p.x, c.p.y, 2., AMBER);
            }
        }
        let active = s.live && !s.companies[id as usize].out && s.winners.is_empty();
        let x = w + 16.;
        draw_rectangle(w, 66., 320., c.h - 66., CARD);
        label("DISPATCH", x, 103., 23., AMBER);
        if c.button(x + 148., 70., 140., "Ledger", self.show_ledger) && s.live {
            self.show_ledger = !self.show_ledger;
        }
        if self.show_ledger && self.decision.is_none() {
            label("Your latest transactions", x, 158., 21., PAPER);
            for (i, (name, amount)) in self.ledger.iter().enumerate() {
                let y = 204. + i as f32 * 73.;
                label(&name.chars().take(27).collect::<String>(), x, y, 19., MUTED);
                label(&format!("{amount:+}"), x, y + 27., 22., PAPER);
            }
            if c.button(x, 585., 288., "Back to dispatch", false) {
                self.show_ledger = false;
            }
            return None;
        }
        for (i, (name, tool)) in TOOLS.iter().enumerate() {
            if c.button(x + (i % 2) as f32 * 148., 121. + (i / 2) as f32 * 52., 140., name, self.tool == *tool) && active {
                self.tool = *tool;
                self.first = None;
                self.confirm = None;
            }
        }
        let instructions = match self.tool {
            Tool::Line => "Pick two cities for a new line.",
            Tool::Train | Tool::Link => "Pick two of your stations.",
            Tool::Station => "Tap to place a new station.",
            Tool::Upgrade => "Pick a station to upgrade.",
            Tool::Extend | Tool::Cut => "Pick a rail, then a destination.",
            Tool::Remove => "Pick a rail to remove.",
            Tool::Manage => "Select a train below.",
            Tool::Route => "Select a train, then two stops.",
            Tool::Industry => "Tap a city to build, a diamond to bid.",
            Tool::Trade => "Buy or sell one share.",
        };
        label(if active { instructions } else { "Spectating" }, x, 461., 17., PAPER);
        let mut action = None;
        let mut controls = false;
        for (k, item) in ["+", "-", "<", ">", "Up", "Down", "Home"].iter().enumerate() {
            if c.button(14. + k as f32 * 76., c.h - 114., 70., item, false) {
                let step = 140. / scale;
                match k {
                    0 => self.zoom = (self.zoom * 1.6).min(16.),
                    1 => self.zoom = (self.zoom / 1.6).max(1.),
                    2 => self.focus.x -= step,
                    3 => self.focus.x += step,
                    4 => self.focus.y -= step,
                    5 => self.focus.y += step,
                    _ => {
                        self.zoom = 1.;
                        self.focus = Vec2::ZERO
                    }
                }
                self.focus = self.focus.clamp(Vec2::splat(-map.half), Vec2::splat(map.half));
                controls = true;
            }
        }
        if let Some((since, price, ticks, title)) = &s.auction {
            draw_rectangle(14., 80., 398., 61., INK);
            label(&title.chars().take(25).collect::<String>(), 24., 104., 18., PAPER);
            label(&format!("{}    {} ticks", price, ticks), 24., 127., 18., MUTED);
            if c.button(272., 87., 130., "Bid +10k", true) {
                action = Some(Order::Bid { since: *since, price: *price });
                controls = true;
            }
        }
        if !s.scenario.objectives.is_empty() {
            let objective = &s.scenario.objectives[(get_time() as usize / 5) % s.scenario.objectives.len()];
            label(
                &format!(
                    "{}  {} / {}",
                    objective.label.chars().take(19).collect::<String>(),
                    objective.scores[id as usize],
                    objective.target
                ),
                x,
                635.,
                17.,
                AMBER,
            );
        }
        if !active {
            return None;
        }
        if let Some(d) = self.decision {
            self.confirm = None;
            label(&format!("Buyout RR {}    {}s to merge", d.victim + 1, d.remaining_ms.div_ceil(1000)), x, 505., 19., PAPER);
            for (i, title) in ["Merge", "Liquidate"].iter().enumerate() {
                if c.button(x + i as f32 * 148., 535., 140., title, i == 0) {
                    return Some(Order::Resolve { victim: d.victim, liquidate: i == 1 });
                }
            }
            return None;
        }
        if let Some(cmd) = self.confirm {
            let station = |sid| v.map.stations.iter().find(|s| s.id == sid).map_or("?", |s| s.name.as_str());
            let summary = match cmd {
                Order::Line(a, b) => format!("{} to {}", map.cities[a as usize].0, map.cities[b as usize].0),
                Order::Link(a, b) | Order::BuyTrain(a, b) | Order::Route(_, a, b) => format!("{} to {}", station(a), station(b)),
                Order::Station(..) => "Build a station here?".into(),
                Order::UpgradeStation(a) => format!("Upgrade {}?", station(a)),
                Order::Extend(..) => "Extend this track?".into(),
                Order::Cut(..) => "Build a junction at midpoint?".into(),
                Order::Remove(_) => "Remove this track?".into(),
                Order::Sell(_) => "Sell this train?".into(),
                Order::Priority(_, n) => format!("Change priority to {n}?"),
                Order::Upgrade(_) => "Upgrade this locomotive?".into(),
                Order::Paint(..) => "Apply a new paint color?".into(),
                Order::Trade { buy, price, .. } => format!("{} for {price}?", if buy { "Buy" } else { "Sell" }),
                Order::Retire => "Permanently close your RR?".into(),
                Order::Auction(_) => "Start this auction?".into(),
                Order::Industry(i, _) => format!("Build in {}?", map.cities[i as usize].0),
                _ => "Submit order?".into(),
            };
            label(&summary.chars().take(32).collect::<String>(), x, 505., 17., PAPER);
            if c.button(x, 535., 140., "Confirm", true) {
                action = Some(cmd);
                self.confirm = None;
            }
            if c.button(x + 148., 535., 140., "Cancel", false) {
                self.confirm = None;
            }
            return action;
        }
        match self.tool {
            Tool::Trade => {
                self.company %= s.companies.len();
                let co = &s.companies[self.company];
                if c.button(x, 482., 288., &format!("RR {}    {} shares held   >", self.company + 1, co.held[id as usize]), false) {
                    self.company = (self.company + 1) % s.companies.len();
                }
                for (k, (buy, price)) in [(true, co.price[id as usize]), (false, co.sell)].into_iter().enumerate() {
                    let name = if buy { "Buy" } else { "Sell" };
                    if c.button(x, 534. + 52. * k as f32, 288., &format!("{name}   {price}"), false) {
                        self.confirm = Some(Order::Trade { company: self.company as u8, buy, price });
                    }
                }
                if c.button(x, 638., 288., "Retire railroad", false) {
                    self.confirm = Some(Order::Retire);
                }
            }
            Tool::Manage | Tool::Route => {
                let mine: Vec<_> = s.trains.iter().filter(|t| t.owner == id).collect();
                if mine.is_empty() {
                    label("No trains yet.", x, 521., 20., MUTED);
                } else {
                    let k = mine.iter().position(|t| Some(t.id) == self.train).unwrap_or(0);
                    let t = mine[k];
                    self.train = Some(t.id);
                    if c.button(x, 482., 288., &format!("Train {} of {}   >", k + 1, mine.len()), false) {
                        self.train = Some(mine[(k + 1) % mine.len()].id);
                        self.first = None;
                    }
                    if self.tool == Tool::Manage {
                        for (j, (name, order)) in [
                            ("Sell", Order::Sell(t.id)),
                            ("Upgrade", Order::Upgrade(t.id)),
                            ("Priority", Order::Priority(t.id, (t.priority + 1) % 3)),
                            ("Repaint", Order::Paint(t.id, [t.color[1], t.color[2], 255 - t.color[0]])),
                        ]
                        .iter()
                        .enumerate()
                        {
                            if c.button(x + 148. * (j % 2) as f32, 536. + (j / 2) as f32 * 52., 140., name, false) {
                                self.confirm = Some(*order);
                            }
                        }
                    }
                }
            }
            Tool::Industry if !map.factories.is_empty() => {
                let available = |i: usize| s.scenario.allows(map.factories[i].0);
                if !available(self.factory)
                    && let Some(i) = (0..map.factories.len()).find(|&i| available(i))
                {
                    self.factory = i;
                }
                if !available(self.factory) {
                    label("Construction locked", x, 502., 20., MUTED);
                } else {
                    let (_, name, cost) = &map.factories[self.factory];
                    if c.button(x, 482., 288., &format!("{}   {cost}  >", name.chars().take(15).collect::<String>()), false) {
                        self.factory = (1..=map.factories.len())
                            .map(|n| (self.factory + n) % map.factories.len())
                            .find(|&i| available(i))
                            .unwrap_or(self.factory);
                    }
                }
            }
            Tool::Station => {
                if c.button(x, 482., 288., &format!("Rotate   {:.0} degrees", self.heading.to_degrees()), false) {
                    self.heading = (self.heading + std::f32::consts::FRAC_PI_4) % std::f32::consts::PI;
                }
            }
            _ => {
                let me = &s.companies[id as usize];
                label(&format!("Income   {}", me.income), x, 502., 20., PAPER);
                label(&format!("Worth    {}", me.worth), x, 533., 20., PAPER);
                label(&format!("Objectives   {} / {}", me.objectives[0], me.objectives[1]), x, 595., 20., MUTED);
                label(
                    &format!(
                        "{} stations    {} trains",
                        v.map.stations.iter().filter(|t| t.owner == id).count(),
                        s.trains.iter().filter(|t| t.owner == id).count()
                    ),
                    x,
                    564.,
                    20.,
                    MUTED,
                );
            }
        }
        if !c.click || controls || c.p.x >= w || !(66.0..c.h - 54.).contains(&c.p.y) {
            return action;
        }
        let hit = (c.p - offset) / scale;
        let target = [hit.x, -hit.y];
        let stations = v.map.stations.iter().filter(|t| t.owner == id).map(|t| (t.id.0, screen(t.at)));
        match self.tool {
            Tool::Line | Tool::Link | Tool::Train | Tool::Route | Tool::Upgrade => {
                let picked = if self.tool == Tool::Line { nearest(c.p, cities()) } else { nearest(c.p, stations) };
                if let Some((b, q)) = picked {
                    if self.tool == Tool::Upgrade {
                        self.confirm = Some(Order::UpgradeStation(StationId(b)));
                    } else if let Some((a, _)) = self.first.take() {
                        if a != b {
                            self.confirm = match self.tool {
                                Tool::Line => Some(Order::Line(a as u32, b as u32)),
                                Tool::Link => Some(Order::Link(StationId(a), StationId(b))),
                                Tool::Route => self.train.map(|t| Order::Route(t, StationId(a), StationId(b))),
                                _ => Some(Order::BuyTrain(StationId(a), StationId(b))),
                            };
                        }
                    } else {
                        self.first = Some((b, (q - offset) / scale));
                    }
                }
            }
            Tool::Station => self.confirm = Some(Order::Station(target, self.heading)),
            Tool::Industry => {
                if let Some((index, _)) =
                    nearest(c.p, v.map.industries.iter().filter(|i| i.city.is_some()).map(|t| (t.index, screen(t.at))))
                {
                    self.confirm = Some(Order::Auction(index));
                } else if let Some((i, _)) = nearest(c.p, cities())
                    && let Some((kind, _, _)) = map.factories.get(self.factory)
                    && s.scenario.allows(*kind)
                {
                    self.confirm = Some(Order::Industry(i as u32, *kind));
                }
            }
            Tool::Extend | Tool::Cut | Tool::Remove => {
                if let Some((key, at)) = self.first.take() {
                    if let Some(r) = v.map.rails.iter().find(|r| r.id.0 == key) {
                        self.confirm = Some(if self.tool == Tool::Cut {
                            Order::Cut(r.id, 0.5, target)
                        } else {
                            Order::Extend(r.id, at.distance(xy(r.point(1.))) < at.distance(xy(r.point(0.))), target)
                        });
                    }
                } else if let Some((key, _)) = nearest(
                    c.p,
                    v.map
                        .rails
                        .iter()
                        .filter(|r| r.owner == id)
                        .flat_map(|r| (0..=12).map(move |k| (r.id.0, screen(r.point(k as f32 / 12.))))),
                ) {
                    if self.tool == Tool::Remove {
                        self.confirm = Some(Order::Remove(RailId(key)));
                    } else {
                        self.first = Some((key, hit));
                    }
                }
            }
            _ => {}
        }
        action
    }
}

#[test]
fn multiplayer_reconnect_replays_only_the_same_order() {
    let request = Some(Request { epoch: 4, seq: 17, order: Order::BuyTrain(StationId(2), StationId(3)) });
    assert_eq!(resume_order(request, 4, 17), Ok(request));
    assert_eq!(resume_order(request, 4, 18), Ok(request));
    assert_eq!(resume_order(None, 4, 18), Ok(None));
    assert!(resume_order(request, 4, 19).is_err());
    assert!(resume_order(request, 5, 17).is_err());
}
