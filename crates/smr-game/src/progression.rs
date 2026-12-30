//! Optional introduction years from Extended mods. Keep the indices of goods, industry
//! types and existing producers stable for trains, stations, auctions and saved games.
use crate::economy::Market;
use crate::game::{Game, ModData};
use crate::industries::{Industry, IndustryType};
use crate::producers::{industry_producer, market_capacity, recipe};
use crate::world::World;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Schedule {
    goods: BTreeMap<String, u32>,
    industries: BTreeMap<String, u32>,
}

impl Schedule {
    fn good(&self, name: &str) -> u32 {
        self.goods.get(name).copied().unwrap_or(0)
    }

    fn opens(&self, ty: &IndustryType) -> u32 {
        let year = self.industries.get(&ty.name).copied().unwrap_or(0);
        ty.inputs.iter().chain(&ty.outputs).map(|name| self.good(name)).fold(year, u32::max)
    }

    // An output can appear as soon as any of its sources can open. For example, a
    // furniture plant can supply manufactured goods before a refinery can.
    fn resolve(&mut self, world: &World) {
        for _ in 0..world.goods.len() {
            let mut changed = false;
            for g in &world.goods {
                if world.city_types.iter().any(|t| t.recipes.iter().any(|r| r.output.as_ref() == Some(&g.name))) {
                    continue;
                }
                let sources = world.industry_types.iter().filter(|t| t.outputs.contains(&g.name));
                if let Some(first) = sources.map(|t| self.opens(t)).min()
                    && first > self.good(&g.name)
                {
                    self.goods.insert(g.name.clone(), first);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
}

// All timeline layers resolve to one economy, regardless of the mod folders' names.
const NAMESPACE: &str = "IndustryProgression";
const VERSION: u32 = 1;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Progression {
    version: u32,
    schedule: Schedule,
    pending: Vec<Industry>,
    year: u32,
}

impl Progression {
    fn new(schedule: Schedule) -> Self {
        Self { version: VERSION, schedule, pending: Vec::new(), year: 0 }
    }

    pub fn load(install: &Path) -> Result<Option<Self>> {
        let mut schedule = Schedule::default();
        for path in crate::files::lists(install, "IndustryProgression.json") {
            let layer: Schedule = serde_json::from_slice(&std::fs::read(&path)?).with_context(|| path.display().to_string())?;
            schedule.goods.extend(layer.goods);
            schedule.industries.extend(layer.industries);
        }
        Ok((!schedule.goods.is_empty() || !schedule.industries.is_empty()).then_some(Self::new(schedule)))
    }

    fn valid(&self, world: &World) -> bool {
        self.pending.iter().all(|i| i.ty < world.industry_types.len() && i.city.is_none_or(|c| c < world.cities.len()))
    }
}

impl World {
    pub(crate) fn save_progression(&self, data: &mut ModData) -> Result<()> {
        if let Some(p) = &self.progression {
            data.insert(NAMESPACE.into(), serde_json::to_value(p)?);
        }
        Ok(())
    }

    pub(crate) fn restore_progression(&mut self, data: &mut ModData) -> Result<()> {
        let Some(value) = data.remove(NAMESPACE) else { return Ok(()) };
        ensure!(value["version"] == VERSION, "Unsupported {NAMESPACE} data version");
        let p: Progression = serde_json::from_value(value).context("Invalid industry progression data")?;
        ensure!(p.valid(self), "Industry progression sites do not match this map");
        self.progression = Some(p);
        Ok(())
    }

    pub(crate) fn start_industries(&mut self, year: u32) {
        let Some(mut p) = self.progression.take() else { return };
        p.schedule.resolve(self);
        p.year = year;
        (self.industries, p.pending) =
            std::mem::take(&mut self.industries).into_iter().partition(|i| p.schedule.opens(&self.industry_types[i.ty]) <= year);
        self.progression = Some(p);
    }

    pub fn good_available(&self, g: usize) -> bool {
        self.goods.get(g).is_some_and(|good| self.progression.as_ref().is_none_or(|p| p.schedule.good(&good.name) <= p.year))
    }

    pub fn available_goods(&self) -> impl Iterator<Item = usize> + Clone + '_ {
        (0..self.goods.len()).filter(|&g| self.good_available(g))
    }

    pub fn industry_available(&self, ty: usize) -> bool {
        self.progression.as_ref().is_none_or(|p| p.schedule.opens(&self.industry_types[ty]) <= p.year)
    }
}

impl Game {
    /// Release scheduled sites before rivals and producers get their first turn of the year.
    pub(crate) fn advance_industries(&mut self, announce: bool) {
        let Some(p) = &mut self.world.progression else { return };
        let year = self.calendar.year;
        let before = p.year;
        if year <= before {
            return;
        }
        p.year = year;
        let opens = |y: u32| before < y && y <= year;
        let new_goods: Vec<_> =
            self.world.goods.iter().enumerate().filter_map(|(g, good)| opens(p.schedule.good(&good.name)).then_some(g)).collect();
        let names: Vec<_> = self.world.industry_types.iter().filter(|t| opens(p.schedule.opens(t))).map(|t| t.name.clone()).collect();
        if new_goods.is_empty() && names.is_empty() {
            return;
        }
        let (ready, later): (Vec<_>, _) =
            std::mem::take(&mut p.pending).into_iter().partition(|i| p.schedule.opens(&self.world.industry_types[i.ty]) <= year);
        p.pending = later;
        // Extend the current recipe list without resetting stocks, growth or ownership.
        for (c, city) in self.world.cities.iter().enumerate() {
            let Some(kind) = self.world.city_type(city.level) else { continue };
            for r in kind.recipes.iter().filter_map(|d| recipe(&self.world, d, d.max)) {
                if [r.input, r.output].into_iter().flatten().any(|g| new_goods.contains(&g)) {
                    self.producers[c].recipes.push(r);
                }
            }
        }
        let first = self.producers.len();
        for ind in ready {
            // A railroad may have built on a free lot in the meantime.
            if ind.city.is_some_and(|c| self.check_industry_lot(c, ind.ty).is_err()) {
                continue;
            }
            let i = self.world.industries.len();
            self.world.industries.push(ind);
            let mut producer = industry_producer(&self.world, i);
            if !producer.in_city
                && let Some(towns) = &mut self.towns
            {
                towns.add_yard(&self.world, &self.net, i);
            }
            for r in producer.recipes.iter_mut().filter(|r| r.input.is_none()) {
                r.stock_out = 0.25 * r.max;
            }
            self.producers.push(producer);
        }
        let capacity = market_capacity(&self.producers, self.markets.len());
        let added = market_capacity(&self.producers[first..], self.markets.len());
        for (g, market) in self.markets.iter_mut().enumerate() {
            if new_goods.contains(&g) {
                *market = Market::start(capacity[g]);
            } else {
                market.c += added[g];
                market.b += added[g];
            }
        }
        self.refresh_trade();
        if announce {
            let mut entries = names;
            entries.extend(new_goods.iter().map(|&g| self.world.goods[g].name.clone()));
            self.news.push(format!("New industries and goods in {year}\n{}", entries.join(", ")));
        }
    }
}

#[cfg(test)]
const MOD: &str = include_str!("../../../mods/HistoricalIndustryProgression/Lists/IndustryProgression.json");

#[cfg(test)]
pub(crate) fn historical(mut world: World) -> Game {
    world.progression = Some(Progression::new(serde_json::from_str(MOD).unwrap()));
    Game::new(world)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::install_dir;

    #[test]
    fn progression_only_claims_its_own_save_data() {
        let mut data = ModData::from([("OtherMod".into(), serde_json::json!({"key": [1, 2]}))]);
        let original = data.clone();
        let mut w = World::default();
        w.save_progression(&mut data).unwrap();
        assert_eq!(data, original);
        w.progression = Some(Progression::new(serde_json::from_str(MOD).unwrap()));
        w.start_industries(1830);
        w.save_progression(&mut data).unwrap();
        let mut loaded = World::default();
        loaded.restore_progression(&mut data).unwrap();
        assert_eq!(data, original);
        let p = loaded.progression.unwrap();
        assert_eq!(p.year, 1830);
        assert_eq!(p.schedule.good("Automobiles"), 1896);
    }

    #[test]
    fn progression_uses_enabled_mod_lists_only() {
        let _mods = crate::files::Modded::game();
        let root = std::env::temp_dir().join(format!("smr-progression-{}", std::process::id()));
        let folder = root.join("Packs/TestTimeline/Lists");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("IndustryProgression.json"), MOD).unwrap();
        let p = Progression::load(&root).unwrap().unwrap();
        assert_eq!(p.schedule.good("Automobiles"), 1896);
        assert_eq!(p.schedule.good("Coal"), 0);
        crate::files::leave_out(&["TestTimeline".into()]);
        assert!(Progression::load(&root).unwrap().is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "needs the original game"]
    fn progression_respects_each_scenarios_start_and_goods() {
        let install = install_dir();
        let scenarios = crate::world::scenarios(&install);
        assert!(!scenarios.is_empty());
        for (folder, _) in scenarios {
            let mut g = historical(World::load_scenario(&install, &folder).unwrap());
            for year in [1830, 1856, 1859, 1882, 1896] {
                if year > g.calendar.year {
                    g.set_start(1, year);
                }
                assert_eq!(g.producers.len(), g.world.cities.len() + g.world.industries.len(), "{folder}");
                assert!(g.world.industries.iter().all(|i| g.world.industry_available(i.ty)), "{folder}");
                for r in g.producers.iter().flat_map(|p| &p.recipes) {
                    assert!([r.input, r.output].into_iter().flatten().all(|k| g.world.good_available(k)), "{folder}");
                }
            }
            assert!(g.world.progression.as_ref().unwrap().pending.is_empty(), "{folder}");
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn progression_opens_the_whole_chain_and_keeps_other_trade() {
        let w = World::load_us_east(&install_dir()).unwrap();
        let good = |n: &str| w.goods.iter().position(|g| g.name == n).unwrap();
        let ty = |n: &str| w.industry_types.iter().position(|t| t.name == n).unwrap();
        let (steel, oil, autos) = (good("Steel"), good("Oil"), good("Automobiles"));
        let factory = ty("Automobile Factory");
        let mut g = historical(w.clone());
        g.set_unlimited();
        assert_eq!(g.calendar.year, 1830);
        g.set_city_level(0, 3);
        assert!(!g.producers[0].accepts(autos));
        assert!(g.world.good_available(good("Manufactured Goods")));
        assert!(g.world.industry_available(ty("Furniture Plant")));
        assert!(g.world.industries.iter().all(|i| g.world.industry_available(i.ty)));
        for k in [oil, steel, autos] {
            assert_eq!(g.car_price(k), 0);
            assert!(g.producers.iter().all(|p| !p.makes(k) && !p.accepts(k)));
            assert!(g.buy_train(0, 1, &[k]).unwrap_err().to_string().contains("Cargo"));
        }
        let event = g
            .world
            .events
            .iter()
            .position(|e| e.effects.iter().any(|fx| matches!(fx, crate::events::Effect::Good { good, .. } if *good == oil)))
            .unwrap();
        g.fire_event_of(event);
        assert_eq!(g.markets[oil].event_count, -1);
        assert!(g.build_industry(0, factory).is_err());
        g.set_start(1, 1856);
        assert!(g.world.industry_available(ty("Steel Mill")));
        assert!(!g.world.industry_available(ty("Refinery")));
        g.open_towns(&install_dir());
        g.set_start(1, 1859);
        g.tend_towns();
        assert!(g.world.industry_available(ty("Refinery")));
        assert!(g.producers.iter().any(|p| p.available(oil) > 0.0));
        assert!(g.markets[oil].c > 0.0);
        assert!(!g.world.industry_available(ty("Power Plant")));
        g.set_start(1, 1895);
        assert!(g.world.industry_available(ty("Power Plant")));
        assert!(g.build_industry(0, factory).is_err());
        g.calendar.month = 12;
        g.calendar.subtick = g.calendar.turns - 1;
        g.step();
        assert_eq!(g.calendar.year, 1896);
        assert!(g.producers[0].accepts(autos));
        assert_eq!(g.events.prices[autos].len(), 1);
        assert!(g.car_price(autos) > 0);
        g.fire_event_of(event);
        assert!(g.markets[oil].event_count > 0);
        let c = (0..g.world.cities.len()).find(|&c| g.check_industry_lot(c, factory).is_ok()).unwrap();
        let i = g.build_industry(c, factory).unwrap();
        let p = &mut g.producers[g.world.cities.len() + i];
        p.receive(steel, 1.0);
        p.tick_by(1.0, &mut g.markets);
        assert!(p.available(autos) > 0.0);
        g.set_city_level(0, 0);
        assert!(!g.producers[0].accepts(autos));
        g.set_city_level(0, 3);
        assert!(g.producers[0].accepts(autos));
    }

    #[test]
    #[ignore = "needs the original game"]
    fn progression_keeps_rivals_and_trains_valid_across_unlocks() {
        let w = World::load_us_east(&install_dir()).unwrap();
        for old_rivals in [0, 1] {
            let mut g = historical(w.clone());
            g.rules.old_rivals = old_rivals;
            g.add_ai(2);
            g.start_cities(None).unwrap();
            g.set_unlimited();
            for year in [1855, 1858, 1881, 1895] {
                g.set_start(1, year);
                for _ in 0..g.calendar.turns * 13 {
                    g.step();
                    assert!(g.trains.iter().flat_map(|t| &t.plan).flat_map(|p| &p.cars).all(|&k| g.world.good_available(k)));
                    assert!(g.players.iter().flat_map(|p| &p.ai_state.missions).flat_map(|m| &m.chain).all(|&k| g.world.good_available(k)));
                }
                assert_eq!(g.calendar.year, year + 1);
                assert!(crate::health::check(&g).is_empty());
            }
            assert!(g.trains.iter().any(|t| t.owner > 0));
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn progression_belongs_to_the_save_even_after_toggling_the_mod() {
        let w = World::load_us_east(&install_dir()).unwrap();
        let auto = w.goods.iter().position(|g| g.name == "Automobiles").unwrap();
        let path = std::env::temp_dir().join(format!("smr-progression-{}.json", std::process::id()));
        let mut g = historical(w.clone());
        g.set_start(1, 1856);
        g.save_game(&path).unwrap();
        assert_eq!(Game::bad_save(&path), None);
        let save: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(save["version"], 2);
        assert!(save.get("progression").is_none());
        assert_eq!(save["mod_data"][NAMESPACE]["version"], 1);
        assert_eq!(save["mod_data"][NAMESPACE]["schedule"]["goods"]["Automobiles"], 1896);
        assert!(!save["mod_data"][NAMESPACE]["pending"].as_array().unwrap().is_empty());
        let mut save = save;
        let unknown = serde_json::json!({"version": 42, "visited": ["Rome", "Paris"]});
        save["mod_data"]["AnotherMod"] = unknown.clone();
        std::fs::write(&path, serde_json::to_vec(&save).unwrap()).unwrap();
        let mut h = Game::load_game(w.clone(), &path).unwrap();
        assert!(!h.world.good_available(auto));
        assert_eq!(h.world.industries.len(), g.world.industries.len());
        h.set_start(1, 1931);
        assert!(h.world.good_available(auto));
        let count = h.world.industries.len();
        h.save_aside(path.clone()).recv().unwrap().unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["mod_data"]["AnotherMod"], unknown);
        assert!(saved["mod_data"][NAMESPACE]["pending"].as_array().unwrap().is_empty());
        let mut again = Game::load_game(w.clone(), &path).unwrap();
        again.set_start(1, 1940);
        assert_eq!(again.world.industries.len(), count);
        assert_eq!(again.producers.len(), count + w.cities.len());
        save["mod_data"][NAMESPACE]["version"] = 99.into();
        std::fs::write(&path, serde_json::to_vec(&save).unwrap()).unwrap();
        assert!(Game::load_game(w.clone(), &path).err().unwrap().to_string().contains(NAMESPACE));
        let plain = Game::new(w.clone());
        assert!(plain.world.good_available(auto));
        plain.save_game(&path).unwrap();
        let save: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(save["version"], 2);
        assert!(save.get("mod_data").is_none());
        let mut enabled = w;
        enabled.progression = g.world.progression;
        let old = Game::load_game(enabled, &path).unwrap();
        assert!(old.world.good_available(auto));
        assert_eq!(old.world.industries.len(), plain.world.industries.len());
        std::fs::remove_file(path).unwrap();
    }
}
