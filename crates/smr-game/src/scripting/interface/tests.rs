use super::*;
fn example(name: &str) -> Window {
    Window::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods").join(name).join("Lua")).unwrap()
}
#[test]
fn interface_presets_and_pages_match_native() {
    let form = example("GameRules").render(&mut Rules::default(), None, &Input::default()).unwrap();
    assert_eq!(form.tabs.iter().map(|t| t.rows.len()).collect::<Vec<_>>(), [2, 9, 9, 8, 10]);
    let expected = crate::rules::ready();
    assert_eq!(form.presets.len(), expected.len());
    for (preset, (name, rules)) in form.presets.iter().zip(expected) {
        assert_eq!(preset.name, name);
        assert_eq!(preset.rules().unwrap(), rules);
    }
}
#[test]
fn interface_rejects_malformed_content() {
    for code in [
        "while true do end",
        "local a={} a[1]=a return a",
        "local a={'shared'} for i=1,15 do a={a,a} end return a",
        "return {title='X',tabs={{label='x',rows={{items={{id='a'},{id='a'}}}}}}}",
        "return {title='X',tabs={{label='x'}},patch={speed=2}}",
        "return {title='X',tabs={{label='x',rows={{items={{command={op='news'}}}}}}}}",
        "return {title='X',tabs={{label='x',rows={{items={{id='test',options={'1'},selected=2}}}}}}}",
        "return {title='X',tabs={{label='x',rows={{items={{id='test',options={'1'},selected=1,style='slider'}}}}}}}",
        "return {title='X',tabs={{label='x',rows={{items={{id='test',options={'1','2'},selected=1,normal=3}}}}}}}",
        "return {title='X',tabs={{label='x',rows={{items={{id='test',options={'1','2'},selected=1,style='dial'}}}}}}}",
        "return {title='X',tabs={{label='x',rows={{items={{id='test',options={'1','2','3','4','5'},selected=1,style='segments'}}}}}}}",
        "return {title='X',tabs={{label='x',rows={{reset='a',items={{id='a'}}}}}}}",
        "return {title='X',tabs={{label='x',split=90}}}",
        "local s={} for i=1,3 do s[i]={id='s'..i,options={'1','2'},selected=1,style='slider'} end return {title='X',tabs={{label='x',rows={{items=s}}}}}",
    ] {
        let w = Window { id: "test".into(), code: code.into(), config: json!({}) };
        let mut d = Rules::default();
        assert!(w.render(&mut d, None, &Input::default()).is_err(), "{code}");
        assert_eq!(d, Rules::default());
    }
}

#[test]
fn interface_all_choices_match_native() {
    use crate::rules::{Kind, rows};
    let window = example("GameRules");
    let form = window.render(&mut Rules::default(), None, &Input::default()).unwrap();
    for (r, control) in rows().zip(form.tabs.iter().flat_map(|t| &t.rows)) {
        assert_eq!(control.tip, r.about);
        assert_eq!(control.items.len(), if matches!(r.kind, Kind::Two(..)) { 2 } else { 1 });
        for (side, item) in control.items.iter().enumerate() {
            let labels: Vec<String> = match r.kind {
                Kind::Check(_) => vec![],
                Kind::Choice(c, _) => c.iter().map(|s| s.to_string()).collect(),
                Kind::One(s, _) | Kind::Two(s, _) => s.values.iter().map(|&v| s.said(v)).collect(),
            };
            assert_eq!(item.options, labels, "{}", r.label);
            for k in 0..labels.len().max(1) {
                let mut expected = Rules::default();
                match r.kind {
                    Kind::Check(f) => *f(&mut expected) ^= true,
                    Kind::One(s, f) => *f(&mut expected) = s.values[k],
                    Kind::Two(s, f) => f(&mut expected)[side] = s.values[k],
                    Kind::Choice(_, f) => *f(&mut expected) = k as u8,
                }
                let mut draft = Rules::default();
                let e = Input { id: item.id.clone(), index: k + 1, ..Default::default() };
                window.render(&mut draft, None, &e).unwrap();
                assert_eq!(draft, expected, "{} option {}", r.label, k);
            }
        }
    }
}

#[test]
fn interface_marks_changes_and_undoes_one_row() {
    use crate::rules::rows;
    let window = example("GameRules");
    let full = Rules {
        cash: [2.0, 3.0],
        fares: [1.0, 2.0],
        growth: [2.0, 3.0],
        shrink: false,
        temper: 3,
        sold_for: 20.0,
        off: [["Steam".to_string()].into(), Default::default()],
        ..Default::default()
    };
    let form = window.render(&mut full.clone(), None, &Input::default()).unwrap();
    assert_eq!(form.tabs.iter().map(|t| t.changes as usize).sum::<usize>(), full.changes());
    assert_eq!(form.tabs.iter().map(|t| t.changes).collect::<Vec<_>>(), [2, 2, 3, 0, 1]);
    for (native, row) in rows().zip(form.tabs.iter().flat_map(|t| &t.rows)) {
        assert_eq!(row.changed, native.changed(&full), "{}", native.label);
        let mut draft = full.clone();
        let after = window.render(&mut draft, None, &Input { id: row.reset.clone(), index: 1, ..Default::default() }).unwrap();
        // the row alone goes back, others and the engine lists stay
        assert!(!native.changed(&draft), "{}", native.label);
        assert_eq!(draft.changes(), full.changes() - usize::from(row.changed), "{}", native.label);
        assert_eq!(draft.off, full.off);
        assert_eq!(after.tabs.iter().flat_map(|t| &t.rows).count(), rows().count());
    }
    let plain = window.render(&mut Rules::default(), None, &Input::default()).unwrap();
    for item in plain.tabs.iter().flat_map(|t| &t.rows).flat_map(|r| &r.items).filter(|i| i.style == Style::Slider) {
        assert_eq!(item.normal, item.selected, "{}", item.id);
    }
}

#[test]
fn interface_independent_and_random_edits() {
    let window = example("GameRules");
    let mut draft = Rules::default();
    draft.off[0].insert("Steam".into());
    for seed in 1..20 {
        window.render(&mut draft, None, &Input { id: "surprise".into(), seed, ..Default::default() }).unwrap();
        assert!(draft.off[0].contains("Steam"));
        assert_eq!((draft.old_ways, draft.old_rivals), (0, 0));
        assert_eq!(draft.clone().tidy(), draft);
    }
    window.render(&mut draft, None, &Input { id: "reset".into(), ..Default::default() }).unwrap();
    assert_eq!(draft, Rules::default());
    let second = example("LongWeekends");
    second.render(&mut draft, None, &Input { id: "slow".into(), ..Default::default() }).unwrap();
    second.render(&mut draft, None, &Input { id: "fares".into(), index: 3, ..Default::default() }).unwrap();
    assert_eq!(draft, Rules { year: 4.0, fares: [3.0, 1.0], ..Default::default() });
    assert!(patch_rules(&draft, &BTreeMap::from([("production".into(), json!(-10))])).is_err());
    assert!(patch_rules(&draft, &BTreeMap::from([("unknown".into(), json!(1))])).is_err());
}

#[test]
#[ignore = "needs the original game"]
fn interface_live_actions_and_ordinary_save() {
    use crate::world::{World, install_dir};
    let world = World::load_us_east(&install_dir()).unwrap();
    let mut g = Game::new(world.clone());
    let window = example("GameRules");
    let mut draft = g.rules.clone();
    let before = g.players[0].cash;
    let f = window.render(&mut draft, Some(&g), &Input::default()).unwrap();
    let now = &f.tabs[5];
    assert_eq!(now.label, "Right Now");
    let commands = now.rows.iter().flat_map(|r| &r.items).filter(|i| i.command.is_some()).count();
    assert_eq!(commands, 25);
    let click = |g: &mut Game, label: &str| {
        let it = now.rows.iter().flat_map(|r| &r.items).find(|a| a.label == label).unwrap();
        it.command.as_ref().unwrap().apply(g, 1).unwrap()
    };
    click(&mut g, &format!("+ {}", crate::players::money(1_000_000)));
    assert_eq!(g.players[0].cash, before + 1_000_000);
    assert!(Command::TakeOver { player: 0 }.apply(&mut g, 1).is_err());
    assert!(Command::Resize { place: usize::MAX, larger: true }.apply(&mut g, 1).is_err());
    assert!(Command::Skip { months: 301 }.apply(&mut g, 1).is_err());
    let old = g.unlimited;
    click(&mut g, "Unlimited money for you");
    assert_ne!(old, g.unlimited);
    let ticks = click(&mut g, "Skip a Month").ticks;
    assert_eq!(ticks, g.calendar.turns);
    assert!(g.skip(ticks));
    window.render(&mut draft, Some(&g), &Input { id: "speed".into(), index: 5, ..Default::default() }).unwrap();
    assert_ne!(draft, g.rules);
    g.change_rules(g.difficulty, draft.clone());
    let path = std::env::temp_dir().join(format!("rr-interface-{}.json", std::process::id()));
    g.save_game(&path).unwrap();
    let plain = Game::load_game(world, &path).unwrap();
    assert_eq!(plain.rules, draft);
    assert_eq!(g.players[0].cash, plain.players[0].cash);
    std::fs::remove_file(path).unwrap();
}
