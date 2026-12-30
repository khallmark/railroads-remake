//! Optional Lua windows. A form describes the next frame, never a stream of
//! effects. Only the native handler for an actual click can submit a command.
use super::{Manifest, read};
use crate::game::Game;
use crate::producers::Owner;
use crate::rules::Rules;
use anyhow::{Context, Result, ensure};
use mlua::{LuaSerdeExt, Value as L};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub struct Window {
    pub id: String,
    code: String,
    config: Value,
}

pub fn discover(install: &Path, enabled: &[String]) -> Result<Vec<Window>> {
    let mut windows = Vec::<Window>::new();
    if !enabled.is_empty() {
        for m in crate::files::mods(install).into_iter().filter(|m| m.scripted && enabled.contains(&m.id)) {
            let dir = m.root.join("Lua");
            if dir.join("ui.json").is_file() {
                let w = Window::load(&dir).with_context(|| format!("Interface {}", m.id))?;
                ensure!(windows.len() < 16 && !windows.iter().any(|o| o.id == w.id), "Duplicate or excess interface {}", w.id);
                windows.push(w);
            }
        }
    }
    Ok(windows)
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub title: String,
    #[serde(default)]
    pub compact: bool,
    #[serde(default)]
    pub level: bool,
    #[serde(default)]
    pub presets: Vec<Preset>,
    #[serde(default)]
    pub toolbar: Vec<Item>,
    pub tabs: Vec<Tab>,
    #[serde(default)]
    reset: bool,
    #[serde(default)]
    patch: BTreeMap<String, Value>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub about: String,
    pub values: BTreeMap<String, Value>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub label: String,
    #[serde(default)]
    pub engines: Option<EnginePicker>,
    #[serde(default)]
    pub columns: Option<[String; 2]>,
    /// How many of its settings are not the standard ones: shown on the tab.
    #[serde(default)]
    pub changes: u32,
    /// A warning that stands above the rows.
    #[serde(default)]
    pub notice: String,
    /// The part of the width that the labels take, in percent.
    #[serde(default = "split")]
    pub split: u8,
    #[serde(default)]
    pub rows: Vec<Row>,
}

fn split() -> u8 {
    26
}

#[derive(Deserialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct EnginePicker {
    pub sides: [String; 2],
    pub select: String,
    pub clear: String,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Row {
    /// Begins a group of rows with this name.
    pub heading: String,
    pub label: String,
    pub tip: String,
    pub changed: bool,
    /// The event of the button that a changed row has to undo it.
    pub reset: String,
    pub items: Vec<Item>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    pub label: String,
    pub tip: String,
    pub id: String,
    pub disabled: bool,
    pub checked: Option<bool>,
    pub options: Vec<String>,
    pub selected: usize,
    pub style: Style,
    /// The option a slider marks as the standard one, from 1; 0 for none.
    pub normal: usize,
    pub command: Option<Command>,
}

/// How the options of an item are shown.
#[derive(Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    List,
    /// From the least to the most.
    Slider,
    /// A few buttons side by side.
    Segments,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    SavePreset,
    DeletePreset,
    Cash { player: usize, amount: i64 },
    Renew { player: usize },
    AddRival,
    Remove { player: usize },
    TakeOver { player: usize },
    Resize { place: usize, larger: bool },
    Fill { place: usize },
    News,
    Mayor,
    Patent,
    Skip { months: u32 },
    Routing,
    Unlimited,
}

impl Preset {
    pub fn rules(&self) -> Result<Rules> {
        patch_rules(&Rules::default(), &self.values)
    }
}

fn patch_rules(draft: &Rules, patch: &BTreeMap<String, Value>) -> Result<Rules> {
    let mut result = serde_json::to_value(draft)?;
    for (k, v) in patch {
        ensure!(result.get(k).is_some() && k != "off", "Unknown or protected setting {k}");
        result[k] = v.clone();
    }
    let next: Rules = serde_json::from_value(result)?;
    ensure!(next == next.clone().tidy(), "Setting outside simulation limits");
    Ok(next)
}

// Check expanded size before generic deserialization. A tiny Lua table
// referencing itself or a shared subtree can otherwise exhaust host memory.
fn bound(value: &L, depth: usize, left: &mut usize) -> Result<()> {
    ensure!(depth <= 16 && *left >= 16, "Interface output too large");
    *left -= 16;
    match value {
        L::String(s) => {
            ensure!(s.as_bytes().len() <= (*left).min(1024), "Interface string too long");
            *left -= s.as_bytes().len();
        }
        L::Table(t) => {
            let mut indices = 0;
            let mut keys = 0;
            for pair in t.clone().pairs::<L, L>() {
                let (k, v) = pair?;
                match &k {
                    L::Integer(i) if *i > 0 && *i <= 4096 => indices += 1,
                    L::String(_) => keys += 1,
                    _ => anyhow::bail!("Invalid interface key"),
                }
                bound(&k, depth + 1, left)?;
                bound(&v, depth + 1, left)?;
            }
            ensure!(indices == t.raw_len() && (indices == 0 || keys == 0), "Expected a dense list");
        }
        L::Boolean(_) | L::Integer(_) => (),
        L::Number(f) if f.is_finite() => (),
        _ => anyhow::bail!("Unsupported interface value"),
    }
    Ok(())
}

#[derive(Default)]
pub struct Input {
    pub id: String,
    pub index: usize,
    pub choices: BTreeMap<String, usize>,
    pub seed: u32,
}

impl Window {
    fn load(dir: &Path) -> Result<Self> {
        ensure!(dir.symlink_metadata()?.is_dir(), "Invalid Lua folder");
        let m = Manifest::load(dir, "ui.json")?;
        Ok(Self { id: m.id, code: read(&dir.join("ui.lua"))?, config: Value::Object(m.config.into_iter().collect()) })
    }

    pub fn render(&self, draft: &mut Rules, game: Option<&Game>, input: &Input) -> Result<Form> {
        let (lua, env) = super::environment()?;
        env.set(
            "money",
            lua.create_function(|_, v: i64| {
                if v == i64::MIN {
                    return Err(mlua::Error::runtime("Invalid amount"));
                }
                Ok(crate::players::money(v))
            })?,
        )?;
        env.set("config", lua.to_value(&self.config)?)?;
        env.set("draft", lua.to_value(draft)?)?;
        env.set("defaults", lua.to_value(&Rules::default())?)?;
        env.set("choices", lua.to_value(&input.choices)?)?;
        env.set("event", lua.to_value(&json!({"id":input.id,"index":input.index,"seed":input.seed}))?)?;
        if let Some(g) = game {
            env.set("game", lua.to_value(&snapshot(g))?)?;
        }
        let result: L = lua.load(self.code.as_str()).set_mode(super::ChunkMode::Text).set_name(&self.id).set_environment(env).eval()?;
        bound(&result, 0, &mut (512 * 1024))?;
        let mut form: Form = lua.from_value(result)?;
        ensure!(
            !form.title.is_empty() && (1..=8).contains(&form.tabs.len()) && form.toolbar.len() <= 4 && form.presets.len() <= 64,
            "Invalid window dimensions"
        );
        if form.compact {
            ensure!(form.toolbar.is_empty() && !form.level && form.presets.is_empty(), "Compact windows have no toolbar");
        }
        let mut names = BTreeSet::new();
        for p in &form.presets {
            ensure!(!p.name.is_empty() && names.insert(p.name.to_lowercase()), "Invalid or duplicate preset name");
            p.rules()?;
        }
        let mut ids = BTreeSet::new();
        for tab in &form.tabs {
            if form.compact {
                ensure!(tab.engines.is_none() && tab.rows.len() <= 5, "Too many controls in a compact window");
            }
            ensure!(tab.rows.len() <= if tab.engines.is_some() { 2 } else { 11 }, "Too many rows");
            ensure!((15..=60).contains(&tab.split), "Label width outside 15 to 60 percent");
            for r in &tab.rows {
                ensure!(r.items.len() <= 6, "Too many controls");
                ensure!(r.items.iter().filter(|i| i.style == Style::Slider).count() <= 2, "Too many sliders in a row");
                ensure!(r.reset.len() <= 64 && (r.reset.is_empty() || ids.insert(&r.reset)), "Invalid or duplicate reset ID");
            }
        }
        for item in form.toolbar.iter().chain(form.tabs.iter().flat_map(|t| &t.rows).flat_map(|r| &r.items)) {
            ensure!(item.id.len() <= 64 && (item.id.is_empty() || ids.insert(&item.id)), "Invalid or duplicate control ID");
            ensure!(item.options.is_empty() || item.checked.is_none(), "Ambiguous control");
            ensure!(item.command.is_some() == item.id.is_empty(), "Expected a command or event ID");
            ensure!(item.options.is_empty() || (1..=item.options.len()).contains(&item.selected), "Selection out of range");
            ensure!(item.normal <= item.options.len(), "Standard option out of range");
            let fits = match item.style {
                Style::List => true,
                Style::Slider => item.options.len() >= 2,
                Style::Segments => (2..=4).contains(&item.options.len()),
            };
            ensure!(fits, "Wrong number of options for this style");
            if let Some(cmd) = &item.command {
                ensure!(game.is_some() || matches!(cmd, Command::SavePreset | Command::DeletePreset), "Live action during setup");
            }
        }
        if form.reset || !form.patch.is_empty() {
            ensure!(!input.id.is_empty(), "Unsolicited edit");
            let plain = Rules::default();
            *draft = patch_rules(if form.reset { &plain } else { draft }, &form.patch)?;
            form.patch.clear();
        }
        Ok(form)
    }
}

fn snapshot(g: &Game) -> Value {
    let players = g
        .players
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.out)
        .map(|(i, p)| {
            json!({
                "id":i,"name":p.name,"cash":p.cash,"trains":g.trains.iter().filter(|t|t.owner==i).count()
            })
        })
        .collect::<Vec<_>>();
    let places = |city: bool| {
        g.producers
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.owner, Owner::City(_)) == city)
            .map(|(i, p)| json!({"id":i,"name":p.name,"level":p.level}))
            .collect::<Vec<_>>()
    };
    json!({"players":players,"cities":places(true),"industries":places(false),
        "can_add":g.players.len()<crate::players::MAX_PLAYERS,"auction":g.auction.is_some(),
        "over":g.goals.over,"year":g.calendar.year,"month":g.calendar.month,
        "routing":g.routing,"unlimited":g.unlimited})
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub message: String,
    pub ticks: u32,
}

impl Command {
    /// The only route from form buttons to live game changes.
    pub fn apply(&self, g: &mut Game, index: usize) -> Result<Outcome> {
        let mut result = Outcome::default();
        let msg = &mut result.message;
        match *self {
            Self::Cash { player, .. } | Self::Renew { player } | Self::Remove { player } | Self::TakeOver { player } => {
                ensure!(g.players.get(player).is_some_and(|p| !p.out), "Unknown railroad");
                if matches!(self, Self::Remove { .. } | Self::TakeOver { .. }) {
                    ensure!(player > 0 && g.players[player].ai, "Expected a rival");
                }
            }
            Self::Resize { place, .. } | Self::Fill { place } => ensure!(place < g.producers.len(), "Unknown place"),
            _ => (),
        }
        match *self {
            Self::Cash { player, amount } => {
                ensure!(amount.unsigned_abs() <= 10_000_000, "Cash amount too large");
                g.players[player].cash = g.players[player].cash.checked_add(amount).context("Cash overflow")?;
            }
            Self::Renew { player } => {
                g.renew_trains(player);
                *msg = "All trains are as good as new.".into();
            }
            Self::AddRival => {
                ensure!(g.players.len() < crate::players::MAX_PLAYERS, "No more room for rivals");
                *msg = match g.new_rival() {
                    Some(p) => format!("{} has joined the game.", g.players[p].name),
                    None => "There is no room for another rival.".into(),
                };
            }
            Self::Remove { player } => {
                *msg = format!("{} has left the game.", g.players[player].name);
                g.close_rival(player);
            }
            Self::TakeOver { player } => {
                *msg = format!("You have taken over {}.", g.players[player].name);
                g.take_over(0, player);
            }
            Self::Resize { place, larger } => {
                let p = &g.producers[place];
                let max = if matches!(p.owner, Owner::City(_)) { 3 } else { 2 };
                ensure!(if larger { p.level < max } else { p.level > 0 }, "Place size is at its limit");
                g.resize(place, larger);
            }
            Self::Fill { place } => {
                g.fill_store(place);
                *msg = format!("The storage of {} is full.", g.producers[place].name);
            }
            Self::News => {
                g.fire_event();
                *msg = "The newspaper appears when you close this window.".into();
            }
            Self::Mayor => {
                *msg = if g.offer_mayor() { "You have an offer from a mayor." } else { "No mayor has an offer right now." }.into();
            }
            Self::Patent => {
                ensure!(g.auction.is_none(), "Auction in progress");
                g.offer_patent();
                *msg = if g.auction.is_some() {
                    "The auction starts when you close this window."
                } else {
                    "No patents are available right now."
                }
                .into();
            }
            Self::Skip { months } => {
                ensure!(!g.goals.over && (1..=300).contains(&months), "Invalid skip");
                result.ticks = months.checked_mul(g.calendar.turns).context("Skip too long")?;
            }
            Self::Routing => {
                ensure!((1..=2).contains(&index), "Invalid routing");
                g.routing = (index - 1) as u8;
            }
            Self::Unlimited => g.unlimited ^= true,
            Self::SavePreset | Self::DeletePreset => anyhow::bail!("Preset commands require a user dialog"),
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
