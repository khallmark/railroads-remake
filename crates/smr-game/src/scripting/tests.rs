use super::*;

#[test]
fn only_opted_in_folders_supply_code() {
    let _mods = crate::files::Modded::game();
    let root = std::env::temp_dir().join(format!("rr-lua-{}", std::process::id()));
    let folder = root.join("Packs/Test/Lua");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("mod.json"), r#"{"api":1,"id":"example"}"#).unwrap();
    std::fs::write(folder.join("main.lua"), "state.started = true").unwrap();
    assert!(crate::files::mods(&root).iter().any(|m| m.id == "Test" && m.waits));
    assert!(Scripts::load(&root, &[]).unwrap().mods.is_empty());
    assert!(Scripts::load(&root, &["Test".into()]).unwrap().mods.contains_key("example"));
    std::fs::create_dir_all(root.join("Packs/Other/Lua")).unwrap();
    for file in ["mod.json", "main.lua"] {
        std::fs::copy(folder.join(file), root.join("Packs/Other/Lua").join(file)).unwrap();
    }
    assert!(Scripts::load(&root, &["Test".into(), "Other".into()]).is_err());
    std::fs::write(folder.join("mod.json"), r#"{"api":999,"id":"example"}"#).unwrap();
    assert!(Scripts::load(&root, &["Test".into()]).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn sandbox_rejects_unbounded_or_invalid_scripts() {
    for src in [
        "while true do end",
        "state.x=state",
        "state.x=function() end",
        "block_good('missing')",
        "local s='xx' for i=1,30 do s=s..s end",
        "state.x = 0/0",
        "state.x = 1/0",
    ] {
        assert!(run(src).is_err(), "{src}");
    }
    let result = run("assert(not _G and not io and not os and not load and not require and not package and not debug and not pcall and not math) state.count=1").unwrap();
    assert_eq!(result.state["count"], 1);
}

fn run(src: &str) -> Result<Decision> {
    let m = Script { code: src.into(), config: json!({}), state: json!({}) };
    m.evaluate("fixture", &World::default(), &json!({}))
}

use crate::world::install_dir;
const NAMESPACE: &str = "IndustryProgression";

fn with_mod(mut w: World, name: &str) -> World {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods").join(name).join("Lua");
    w.scripts.add(&dir).unwrap();
    w
}

pub(crate) fn historical(w: World) -> Game {
    Game::start(with_mod(w, "HistoricalIndustryProgression")).unwrap()
}

#[test]
fn rules_compose_and_failure_is_atomic() {
    let mut w = World::default();
    w.goods.push(crate::world::Good {
        name: "Widgets".into(),
        class: 2,
        min_price: 1.,
        max_price: 2.,
        color: [0; 3],
        titles: Default::default(),
        pictures: Default::default(),
        place: 0,
        before: 0,
    });
    for id in ["a", "b"] {
        w.scripts.mods.insert(id.into(), Script { code: "block_good('Widgets') state.n=1".into(), config: json!({}), state: json!({}) });
    }
    w.start_scripts(1800).unwrap();
    assert!(!w.good_available(0));
    w.scripts.mods.get_mut("a").unwrap().code = "state.n=2".into();
    w.scripts.mods.get_mut("b").unwrap().code = "error('broken')".into();
    assert!(w.dispatch("year_changed", 1801).is_err());
    assert_eq!(w.scripts.mods["a"].state["n"], 1);
    w.scripts.mods.get_mut("b").unwrap().code = "block_good('Widgets')".into();
    w.dispatch("year_changed", 1802).unwrap();
    assert!(!w.good_available(0));
    w.scripts.mods.get_mut("b").unwrap().code.clear();
    w.dispatch("year_changed", 1803).unwrap();
    assert!(w.good_available(0));
    w.scripts.mods.get_mut("a").unwrap().code = "block_good('Widgets')".into();
    assert!(w.dispatch("year_changed", 1804).is_err());
    assert!(w.good_available(0));
}

#[test]
#[ignore = "needs the original game"]
fn independent_city_rule_and_composition() {
    let mut w = World::load_us_east(&install_dir()).unwrap();
    for city in &mut w.cities {
        city.level = 1;
    }
    let auto = w.goods.iter().position(|g| g.name == "Automobiles").unwrap();
    let w = with_mod(w, "MetropolisMarket");
    let mut g = Game::start(w.clone()).unwrap();
    let mut both = historical(w);
    for game in [&mut g, &mut both] {
        assert!(!game.world.good_available(auto));
        for c in 0..3 {
            game.set_city_level(c, 3);
        }
        game.set_start(1, 1831);
    }
    assert!(g.world.good_available(auto));
    assert!(!both.world.good_available(auto));
    both.set_start(1, 1896);
    assert!(both.world.good_available(auto));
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
        assert!(g.world.scripts.host.sites.is_empty(), "{folder}");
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
fn progression_save_load_checks_dependencies_and_preserves_other_mods() {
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
    assert!(!save["mod_data"][HOST]["sites"].as_object().unwrap().is_empty());
    let mut save = save;
    let unknown = serde_json::json!({"version": 42, "visited": ["Rome", "Paris"]});
    save["mod_data"]["AnotherMod"] = unknown.clone();
    std::fs::write(&path, serde_json::to_vec(&save).unwrap()).unwrap();
    assert!(Game::load_game(w.clone(), &path).err().unwrap().to_string().contains("Enable"));
    let mut enabled = with_mod(w.clone(), "HistoricalIndustryProgression");
    enabled.scripts.mods.get_mut(NAMESPACE).unwrap().config = json!({});
    let mut h = Game::load_game(enabled.clone(), &path).unwrap();
    assert!(!h.world.good_available(auto));
    assert_eq!(h.world.industries.len(), g.world.industries.len());
    h.set_start(1, 1931);
    assert!(h.world.good_available(auto));
    let count = h.world.industries.len();
    h.save_aside(path.clone()).recv().unwrap().unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["mod_data"]["AnotherMod"], unknown);
    assert!(saved["mod_data"][HOST]["sites"].as_object().unwrap().is_empty());
    let mut again = Game::load_game(enabled.clone(), &path).unwrap();
    again.set_start(1, 1940);
    assert_eq!(again.world.industries.len(), count);
    assert_eq!(again.producers.len(), count + w.cities.len());
    save["mod_data"][NAMESPACE]["version"] = 99.into();
    std::fs::write(&path, serde_json::to_vec(&save).unwrap()).unwrap();
    assert!(Game::load_game(enabled.clone(), &path).err().unwrap().to_string().contains(NAMESPACE));
    let plain = Game::new(w.clone());
    assert!(plain.world.good_available(auto));
    plain.save_game(&path).unwrap();
    let save: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(save["version"], 2);
    assert!(save.get("mod_data").is_none());
    enabled.scripts.mods.get_mut(NAMESPACE).unwrap().code = "error('must not run')".into();
    let old = Game::load_game(enabled, &path).unwrap();
    assert!(old.world.good_available(auto));
    assert_eq!(old.world.industries.len(), plain.world.industries.len());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn example_scripts_run_without_installed_data() {
    let mut w = with_mod(with_mod(World::default(), "HistoricalIndustryProgression"), "MetropolisMarket");
    let good = |name: &str| crate::world::Good {
        name: name.into(),
        class: 2,
        min_price: 1.,
        max_price: 2.,
        color: [0; 3],
        titles: Default::default(),
        pictures: Default::default(),
        place: 0,
        before: 0,
    };
    w.goods = vec![good("Steel"), good("Automobiles"), good("Widgets")];
    w.industry_types.push(crate::industries::IndustryType {
        name: "Workshop".into(),
        inputs: vec!["Steel".into()],
        outputs: vec!["Widgets".into()],
        ..Default::default()
    });
    w.start_scripts(1830).unwrap();
    assert_eq!(w.available_goods().count(), 0);
    let (_, news) = w.dispatch("year_changed", 1856).unwrap();
    assert_eq!(w.available_goods().collect::<Vec<_>>(), [0, 2]);
    assert!(news.iter().any(|n| n.contains("Workshop")));
    w.dispatch("year_changed", 1900).unwrap();
    assert!(!w.good_available(1));
    let mut data = ModData::new();
    w.save_scripts(&mut data).unwrap();
    w.scripts.mods.get_mut("MetropolisMarket").unwrap().code.clear();
    assert!(w.restore_scripts(&mut data, 1900).is_err());
}

#[test]
fn interface_is_optional_even_for_saved_games() {
    let _mods = crate::files::Modded::game();
    let root = std::env::temp_dir().join(format!("rr-ui-{}", std::process::id()));
    let folder = root.join("Packs/Tool/Lua");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("ui.json"), r#"{"api":1,"id":"Tool"}"#).unwrap();
    std::fs::write(folder.join("ui.lua"), "return {title='Independent tool'}").unwrap();
    let on = &["Tool".to_string()];
    assert!(crate::files::mods(&root).iter().any(|m| m.id == "Tool" && m.scripted && m.waits));
    assert!(interface::discover(&root, &[]).unwrap().is_empty());
    assert_eq!(interface::discover(&root, on).unwrap()[0].id, "Tool");
    std::fs::write(folder.join("ui.json"), "{").unwrap();
    assert!(interface::discover(&root, on).is_err());
    assert!(Scripts::load(&root, on).unwrap().mods.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}
