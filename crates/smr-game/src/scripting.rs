//! Extended gameplay scripts. Only plain data survives an event. The VM never sees
//! a mutable game, filesystem paths, or any other mod's inputs or saved state.
use crate::game::{Game, ModData};
use crate::industries::Industry;
use crate::world::World;
use anyhow::{Context, Result, bail, ensure};
use mlua::{HookTriggers, Lua, LuaSerdeExt, StdLib, VmState, chunk::ChunkMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

const API: u32 = 1;
const HOST: &str = "@lua";
const LIMIT: usize = 128 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    api: u32,
    id: String,
    #[serde(default)]
    config: ModData,
}

#[derive(Clone)]
struct Script {
    code: String,
    config: Value,
    state: Value,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Rules {
    goods: BTreeSet<String>,
    industries: BTreeSet<String>,
    sites: BTreeSet<usize>,
}

struct Decision {
    rules: Rules,
    state: Value,
    news: Option<String>,
}

/// Site IDs refer to the original layout. Once placed, a site belongs to the simulation.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Host {
    rules: BTreeMap<String, Rules>,
    sites: BTreeMap<usize, Industry>,
}

#[derive(Clone, Default)]
pub(crate) struct Scripts {
    mods: BTreeMap<String, Script>,
    host: Host,
    goods: Vec<bool>,
    industries: Vec<bool>,
}

fn read(path: &Path) -> Result<String> {
    ensure!(path.symlink_metadata()?.is_file(), "Expected a regular file");
    let mut s = String::new();
    std::fs::File::open(path)?.take(LIMIT as u64 + 1).read_to_string(&mut s)?;
    ensure!(s.len() <= LIMIT, "File too large");
    Ok(s)
}

impl Scripts {
    fn load(install: &Path, enabled: &[String]) -> Result<Self> {
        let mut scripts = Self::default();
        if enabled.is_empty() {
            return Ok(scripts);
        }
        for folder in crate::files::mods(install).into_iter().filter(|m| enabled.contains(&m.id) && m.scripted) {
            let dir = folder.root.join("Lua");
            if !dir.join("mod.json").is_file() {
                continue;
            }
            scripts.add(&dir).with_context(|| format!("Lua mod {}", folder.id))?;
        }
        Ok(scripts)
    }

    fn add(&mut self, dir: &Path) -> Result<()> {
        ensure!(dir.symlink_metadata()?.is_dir(), "Invalid Lua folder");
        let m = Manifest::load(dir, "mod.json")?;
        ensure!(!self.mods.contains_key(&m.id), "Duplicate Lua mod ID {}", m.id);
        ensure!(self.mods.len() < 16, "Too many Lua mods");
        let code = read(&dir.join("main.lua"))?;
        self.mods.insert(m.id, Script { code, config: Value::Object(m.config.into_iter().collect()), state: json!({}) });
        Ok(())
    }
}

// Walk only JSON records. Count repeated references as well, so sharing a Lua
// table many times cannot turn a tiny result into a huge tree on the host.
fn record(value: mlua::Value, depth: usize, left: &mut usize) -> Result<Value> {
    use mlua::Value as L;
    ensure!(depth <= 16 && *left >= 16, "Lua state too deep or large");
    *left -= 16;
    Ok(match value {
        L::Boolean(b) => Value::Bool(b),
        L::Integer(i) => Value::from(i),
        L::Number(n) if n.is_finite() => Value::from(n),
        L::String(s) => {
            ensure!(s.as_bytes().len() <= *left, "Lua state too large");
            *left -= s.as_bytes().len();
            Value::from(s.to_str()?.as_ref())
        }
        L::Table(t) => {
            let mut map = serde_json::Map::new();
            for pair in t.pairs::<L, L>() {
                let (L::String(k), v) = pair? else { bail!("State keys must be strings") };
                ensure!(k.as_bytes().len() <= *left, "Lua state too large");
                *left -= k.as_bytes().len();
                map.insert(k.to_str()?.to_string(), record(v, depth + 1, left)?);
            }
            Value::Object(map)
        }
        _ => bail!("Unsupported Lua state value"),
    })
}

pub mod interface;
impl Manifest {
    fn load(dir: &Path, name: &str) -> Result<Self> {
        let m: Manifest = serde_json::from_str(&read(&dir.join(name))?)?;
        ensure!(m.api == API, "Unsupported Lua API {}", m.api);
        ensure!((1..=64).contains(&m.id.len()) && m.id.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)), "Invalid mod ID");
        Ok(m)
    }
}

fn environment() -> Result<(Lua, mlua::Table)> {
    let lua = Lua::new_with(StdLib::NONE, Default::default())?;
    lua.set_memory_limit(8 * 1024 * 1024)?;
    lua.set_hook(HookTriggers::new().every_nth_instruction(1_000_000), |_, _| {
        Err::<VmState, _>(mlua::Error::runtime("Lua instruction limit exceeded"))
    })?;
    let env = lua.create_table()?;
    for key in ["assert", "error", "ipairs", "type"] {
        env.set(key, lua.globals().get::<mlua::Value>(key)?)?;
    }
    Ok((lua, env))
}

impl Script {
    fn evaluate(&self, id: &str, world: &World, context: &Value) -> Result<Decision> {
        let (lua, env) = environment()?;
        env.set("game", lua.to_value(context)?)?;
        env.set("config", lua.to_value(&self.config)?)?;
        env.set("state", lua.to_value(&self.state)?)?;
        let mut rules = Rules::default();
        let mut news = None;
        lua.scope(|scope| {
            env.set(
                "block_good",
                scope.create_function_mut(|_, name: mlua::LuaString| {
                    let name = name.to_str()?;
                    if !world.goods.iter().any(|g| g.name == name.as_ref()) {
                        return Err(mlua::Error::runtime("Unknown good"));
                    }
                    rules.goods.insert(name.to_string());
                    Ok(())
                })?,
            )?;
            env.set(
                "block_industry",
                scope.create_function_mut(|_, name: mlua::LuaString| {
                    let name = name.to_str()?;
                    if !world.industry_types.iter().any(|t| t.name == name.as_ref()) {
                        return Err(mlua::Error::runtime("Unknown industry"));
                    }
                    rules.industries.insert(name.to_string());
                    Ok(())
                })?,
            )?;
            env.set(
                "hold_site",
                scope.create_function_mut(|_, site: usize| {
                    if !world.scripts.host.sites.contains_key(&site) {
                        return Err(mlua::Error::runtime("Unknown site"));
                    }
                    rules.sites.insert(site);
                    Ok(())
                })?,
            )?;
            env.set(
                "notify",
                scope.create_function_mut(|_, message: mlua::LuaString| {
                    if news.is_some() || message.as_bytes().len() > 1024 {
                        return Err(mlua::Error::runtime("Limit of one short notification per event"));
                    }
                    news = Some(message.to_str()?.to_string());
                    Ok(())
                })?,
            )?;
            lua.load(self.code.as_str()).set_name(id).set_mode(ChunkMode::Text).set_environment(env.clone()).exec()
        })?;
        let state = record(env.get("state")?, 0, &mut { LIMIT })?;
        ensure!(state.is_object() && serde_json::to_vec(&state)?.len() <= LIMIT, "Expected a small state record");
        Ok(Decision { rules, state, news })
    }
}
#[cfg(test)]
pub(crate) mod tests;

impl World {
    /// Only the options selected by the user can supply executable code.
    pub fn enable_scripts(&mut self, install: &Path, enabled: &[String]) -> Result<()> {
        self.scripts = Scripts::load(install, enabled)?;
        Ok(())
    }

    pub fn good_available(&self, g: usize) -> bool {
        g < self.goods.len() && self.scripts.goods.get(g).copied().unwrap_or(true)
    }

    pub fn available_goods(&self) -> impl Iterator<Item = usize> + Clone + '_ {
        (0..self.goods.len()).filter(|&g| self.good_available(g))
    }

    pub fn industry_available(&self, ty: usize) -> bool {
        ty < self.industry_types.len() && self.scripts.industries.get(ty).copied().unwrap_or(true)
    }

    fn snapshot(&self, event: &str, year: u32) -> Value {
        let goods: Vec<_> = self.goods.iter().map(|g| &g.name).collect();
        let city_products: BTreeSet<_> = self.city_types.iter().flat_map(|t| &t.recipes).filter_map(|r| r.output.as_ref()).collect();
        let industries: Vec<_> =
            self.industry_types.iter().map(|t| json!({"name":t.name, "inputs":t.inputs, "outputs":t.outputs})).collect();
        let cities: Vec<_> = self.cities.iter().map(|c| json!({"name":c.name, "level":c.level})).collect();
        let sites: Vec<_> =
            self.scripts.host.sites.iter().map(|(id, i)| json!({"id":id,"industry":self.industry_types[i.ty].name})).collect();
        json!({"event":event, "year":year, "goods":goods, "city_products":city_products, "industries":industries, "cities":cities, "sites":sites})
    }

    // Each mod reissues its own vetoes. Once play starts, only relaxations are
    // safe. Removing a live producer would invalidate trains, auctions and saves.
    fn dispatch(&mut self, event: &str, year: u32) -> Result<(Vec<Industry>, Vec<String>)> {
        let snapshot = self.snapshot(event, year);
        let mut decisions = BTreeMap::new();
        for (id, script) in &self.scripts.mods {
            let d = script.evaluate(id, self, &snapshot).with_context(|| format!("Lua mod {id} ({event})"))?;
            if let Some(old) = self.scripts.host.rules.get(id) {
                ensure!(event != "load" || old == &d.rules, "Lua mod {id} no longer matches its saved rules");
                ensure!(
                    d.rules.goods.is_subset(&old.goods)
                        && d.rules.industries.is_subset(&old.industries)
                        && d.rules.sites.is_subset(&old.sites),
                    "Lua mod {id} tried to restrict an active item"
                );
            }
            decisions.insert(id.clone(), d);
        }
        let goods = self.goods.iter().map(|g| decisions.values().all(|d| !d.rules.goods.contains(&g.name))).collect();
        let industries: Vec<bool> =
            self.industry_types.iter().map(|t| decisions.values().all(|d| !d.rules.industries.contains(&t.name))).collect();
        let held = |id: &usize| decisions.values().any(|d| d.rules.sites.contains(id));
        for (id, site) in &self.scripts.host.sites {
            ensure!(held(id) || (event != "load" && industries[site.ty]), "Invalid Lua decision for site {id}");
        }
        // No changes are visible until every callback and command has passed validation.
        let s = &mut self.scripts;
        let ready = s.host.sites.extract_if(.., |id, _| !held(id)).map(|(_, i)| i).collect();
        s.goods = goods;
        s.industries = industries;
        let mut messages = Vec::new();
        for (id, d) in decisions {
            s.mods.get_mut(&id).unwrap().state = d.state;
            s.host.rules.insert(id, d.rules);
            messages.extend(d.news);
        }
        Ok((ready, messages))
    }

    pub(crate) fn start_scripts(&mut self, year: u32) -> Result<Vec<String>> {
        if self.scripts.mods.is_empty() {
            return Ok(Vec::new());
        }
        self.scripts.host.sites = (1..).zip(std::mem::take(&mut self.industries)).collect();
        let (active, news) = self.dispatch("start", year)?;
        self.industries = active;
        Ok(news)
    }

    pub(crate) fn save_scripts(&self, data: &mut ModData) -> Result<()> {
        if !self.scripts.host.rules.is_empty() {
            data.insert(HOST.into(), serde_json::to_value(&self.scripts.host)?);
            for (id, m) in &self.scripts.mods {
                data.insert(id.clone(), m.state.clone());
            }
        }
        Ok(())
    }

    pub(crate) fn restore_scripts(&mut self, data: &mut ModData, year: u32) -> Result<()> {
        let Some(host) = data.remove(HOST) else {
            self.scripts = Scripts::default();
            return Ok(());
        };
        let host: Host = serde_json::from_value(host).context("Invalid Lua save data")?;
        ensure!(
            !host.rules.is_empty()
                && host.sites.values().all(|i| i.ty < self.industry_types.len() && i.city.is_none_or(|c| c < self.cities.len())),
            "Invalid Lua site data"
        );
        self.scripts.mods.retain(|id, _| host.rules.contains_key(id));
        for id in host.rules.keys() {
            let m = self
                .scripts
                .mods
                .get_mut(id)
                .with_context(|| format!("Enable the required Lua mod '{id}' in Mods & Maps to load this game"))?;
            m.state = data.remove(id).context("Missing Lua mod state")?;
            ensure!(m.state.is_object() && serde_json::to_vec(&m.state)?.len() <= LIMIT, "Invalid state for {id}");
        }
        self.scripts.host = host;
        self.dispatch("load", year)?;
        Ok(())
    }
}

impl Game {
    pub(crate) fn script_event(&mut self, event: &str) {
        if self.world.scripts.host.rules.is_empty() {
            return;
        }
        let before = self.world.scripts.goods.clone();
        match self.world.dispatch(event, self.calendar.year) {
            Ok((ready, messages)) => {
                self.news.extend(messages);
                let added: Vec<_> = self.world.available_goods().filter(|&g| !before[g]).collect();
                if !ready.is_empty() || !added.is_empty() {
                    self.apply_supply(ready, &added);
                }
            }
            Err(e) => {
                eprintln!("{e:#}");
                self.news.push(format!("Mod error: {e}"));
            }
        }
    }
}
