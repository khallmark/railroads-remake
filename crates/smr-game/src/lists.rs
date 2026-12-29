//! The game's common lists (`Assets/XML/RRT_*.xml`) as a player's map has them. The original reads
//! the common list and then the scenario's, if that has another name (and the like): what the scenario says of a thing counts, the
//! rest stays, and things only it knows are added. Which of them are in play is up to those who
//! read the list. What the mods in use add is laid in before, in the same way. A list of the common
//! name in a map stands for the common one and those of the mods.
//!
//! So the later one counts: the game, the mods, the map. The game's own maps go by the same order
//! where they define things ([`with_scenario`]): on the holiday map its lists count over the mods.
//! Only its names (`Names_ENU.xml`, a copy of all the game's) come before those of the mods.

use crate::files::{self, file, map};
use crate::world::{ScenarioFiles, read_xml};
use anyhow::Result;
use smr_data::XmlElement;
use std::path::{Path, PathBuf};

/// Common list, the tag a scenario names its own with, the things in it, and what names them.
pub(crate) const LISTS: [(&str, &str, &[&str], &str); 11] = [
    ("RRT_Goods.xml", "GoodsXMLFile", &["Good"], "szName"),
    ("RRT_Trains.xml", "TrainsXMLFile", &["Train"], "szName"),
    ("RRT_TrainCars.xml", "TrainCarsXMLFile", &["TrainCar", "TenderCar"], "szName"),
    ("RRT_Industries.xml", "IndustriesXMLFile", &["RRTIndustry"], "szName"),
    ("RRT_Cities.xml", "CityXMLFile", &["Model"], "szNifName"),
    ("RRT_Depots.xml", "DepotsXMLFile", &["Depot"], "szName"),
    ("RRT_Bridges.xml", "BridgeXMLFile", &["Bridge"], "szName"),
    ("RRT_Tunnels.xml", "TunnelXMLFile", &["Tunnel"], "szName"),
    ("RRT_Events.xml", "EventsXMLFile", &["Event"], "szTitle"),
    ("RRT_Decorations.xml", "DecorationsXMLFile", &["RRTDecoration"], "szName"),
    ("RRT_Clutter.xml", "ClutterXMLFile", &[], ""),
];

/// The common list of that name with what the mods and a player's map say in it.
pub fn tree(install: &Path, common: &str) -> Result<XmlElement> {
    joined(install, common, true, true)
}

/// The same without the mods, for what must not change when one comes or goes.
pub fn without_mods(install: &Path, common: &str) -> Result<XmlElement> {
    joined(install, common, false, true)
}

/// The common list with the mods and what the scenario of one of the game's maps says over them: the
/// holiday map defines wagons, industries, buildings and events. A name alone only picks a thing.
pub fn with_scenario(install: &Path, common: &str, scenario: Option<&XmlElement>) -> Result<XmlElement> {
    under(tree(install, common)?, install, common, scenario)
}

/// The same without the mods.
pub fn with_scenario_alone(install: &Path, common: &str, scenario: Option<&XmlElement>) -> Result<XmlElement> {
    under(without_mods(install, common)?, install, common, scenario)
}

fn under(mut all: XmlElement, install: &Path, common: &str, scenario: Option<&XmlElement>) -> Result<XmlElement> {
    // (that of a player's map is in it already)
    if let Some(own) = scenario.filter(|_| map(install).is_none())
        && let Some((_, _, things, name)) = LISTS.iter().find(|l| l.0 == common)
    {
        let mut own = own.clone();
        forget_picks(&mut own, things, name);
        lay(&mut all, &own, things, name);
    }
    Ok(all)
}

/// Leaves out the things of which only the name is said.
fn forget_picks(e: &mut XmlElement, things: &[&str], name: &str) {
    let says = |c: &XmlElement| c.children.iter().any(|f| f.name != name && !(f.text.trim().is_empty() && f.children.is_empty()));
    e.children.retain(|c| !things.contains(&c.name.as_str()) || says(c));
    e.children.iter_mut().for_each(|c| forget_picks(c, things, name));
}

/// The list that a player's map brings in the place of a common one.
pub fn brought(install: &Path, common: &str) -> Option<PathBuf> {
    let list = format!("Assets/XML/{common}");
    let own = file(install, &list);
    (own != file(&files::base(install), &list)).then_some(own)
}

/// What the mods in use add to a common list: nothing on a map that brings one in its place.
pub fn added(install: &Path, common: &str) -> Vec<PathBuf> {
    if brought(install, common).is_some() { Vec::new() } else { files::lists(install, common) }
}

/// A list the engines need, which are on every map: the common one, what the mods add to it and what a
/// player's map brings under its name. What a later one says of a thing counts.
pub fn layers(install: &Path, path: &str) -> Vec<PathBuf> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let own = map(install).and_then(|m| m.file(name).map(Path::to_path_buf));
    std::iter::once(file(&files::base(install), path)).chain(files::lists(install, name)).chain(own).collect()
}

/// City types inherit missing fields by name in cities::types. Applying the scenario
/// here as well would replace the entire RRTCityTypes section and lose those defaults.
pub(crate) fn city_defaults(install: &Path) -> Result<XmlElement> {
    joined(install, "RRT_Cities.xml", true, false)
}

fn joined(install: &Path, common: &str, mods: bool, scenario: bool) -> Result<XmlElement> {
    let mut all = read_xml(&file(install, &format!("Assets/XML/{common}")))?.tree;
    let Some((_, tag, things, name)) = LISTS.iter().find(|l| l.0 == common) else { return Ok(all) };
    let mut more = if mods { added(install, common) } else { Vec::new() };
    if scenario && map(install).is_some() {
        let own = ScenarioFiles::find(install, "")?.list(tag);
        more.extend(own.filter(|own| !own.file_name().is_some_and(|n| n.eq_ignore_ascii_case(common))));
    }
    for list in more {
        match read_xml(&list) {
            Ok(list) => lay(&mut all, &list.tree, things, name),
            Err(e) => eprintln!("{e:#}"),
        }
    }
    // the engines of the game and the mods are on every map, and so is what they pull
    if brought(install, common).is_some() && matches!(common, "RRT_Trains.xml" | "RRT_TrainCars.xml") {
        add(&mut all, &joined(&files::base(install), common, mods, scenario)?, things, name);
    }
    Ok(all)
}

/// Is `t` that thing, called so?
fn is(t: &XmlElement, thing: &str, name: &str, called: &str) -> bool {
    t.name == thing && t.value(name).is_some_and(|v| v.eq_ignore_ascii_case(called))
}

/// Puts the things that only `other` knows at the end of `all`.
fn add(all: &mut XmlElement, other: &XmlElement, things: &[&str], name: &str) {
    for thing in things {
        let mut theirs = Vec::new();
        other.descendants(thing, &mut theirs);
        let list = &mut holder(all, thing).children;
        for t in theirs {
            if t.value(name).is_some_and(|called| !list.iter().any(|c| is(c, thing, name, called))) {
                list.push(t.clone());
            }
        }
    }
}

/// Lays the things of `own` over those of `all`, and what else is at its top.
fn lay(all: &mut XmlElement, own: &XmlElement, things: &[&str], name: &str) {
    for thing in things {
        let mut theirs = Vec::new();
        own.descendants(thing, &mut theirs);
        let list = &mut holder(all, thing).children;
        for t in theirs {
            let Some(called) = t.value(name) else { continue };
            match list.iter_mut().find(|c| is(c, thing, name, called)) {
                Some(known) => take(known, t),
                None => list.push(t.clone()),
            }
        }
    }
    let holds = |e: &XmlElement| things.iter().any(|t| e.name == *t || e.children.iter().any(|c| c.name == *t));
    let rest = XmlElement { children: own.children.iter().filter(|c| !holds(c)).cloned().collect(), ..own.clone() };
    take(all, &rest);
}

/// The element things of a kind lie in; the list itself while there are none.
fn holder<'a>(all: &'a mut XmlElement, thing: &str) -> &'a mut XmlElement {
    fn has(e: &XmlElement, thing: &str) -> bool {
        e.children.iter().any(|c| c.name == thing || has(c, thing))
    }
    if all.children.iter().any(|c| c.name == thing) || !has(all, thing) {
        return all;
    }
    let k = all.children.iter().position(|c| has(c, thing)).unwrap_or(0);
    holder(&mut all.children[k], thing)
}

/// An element of a list as text again.
pub fn written(e: &XmlElement) -> String {
    let safe = e.text.trim().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!("<{0}>{safe}{1}</{0}>", e.name, e.children.iter().map(written).collect::<String>())
}

/// Every field `theirs` fills in stands for all of that name in `mine`.
fn take(mine: &mut XmlElement, theirs: &XmlElement) {
    let filled = |e: &&XmlElement| !e.text.trim().is_empty() || !e.children.is_empty();
    let new: Vec<&XmlElement> = theirs.children.iter().filter(filled).collect();
    mine.children.retain(|c| !new.iter().any(|n| n.name == c.name));
    mine.children.extend(new.into_iter().cloned());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(text: &str) -> XmlElement {
        smr_data::parse_xml("test", text.as_bytes(), smr_data::DecodePolicy::ObservedGame).unwrap().tree
    }

    #[test]
    fn a_scenario_adds_to_the_common_list_and_changes_it() {
        let mut all = xml(
            "<L><Offset>1</Offset><Goods><Good><szName>Ore</szName><Min>5</Min><Max>9</Max></Good><Good><szName>Oil</szName><Min>2</Min></Good></Goods></L>",
        );
        let own = xml(
            "<L><Offset>3</Offset><Good><szName>ore</szName><Min>7</Min><Max/></Good><Good><szName>Salt</szName><Min><szName>1</szName></Min></Good></L>",
        );
        lay(&mut all, &own, &["Good"], "szName");
        let goods = all.child("Goods").unwrap();
        let of = |n: &str, k: &str| {
            goods
                .named("Good")
                .find(|g| g.value("szName").is_some_and(|v| v.eq_ignore_ascii_case(n)))
                .and_then(|g| g.value(k))
                .map(str::to_string)
        };
        assert_eq!(goods.named("Good").count(), 3);
        assert_eq!(of("Ore", "Min").as_deref(), Some("7"));
        assert_eq!(of("Ore", "Max").as_deref(), Some("9"), "an empty field says nothing");
        assert_eq!(of("Oil", "Min").as_deref(), Some("2"));
        assert_eq!(of("Salt", "Min").as_deref(), Some("1"), "what is written inside another element");
        assert_eq!(all.value("Offset"), Some("3"));
        assert_eq!(all.named("Good").count(), 0);
        // a list that stands for the common one keeps what it says and gets what it does not know
        let mut brought = xml("<L><Goods><Good><szName>Oil</szName><Max>4</Max></Good></Goods></L>");
        add(&mut brought, &all, &["Good"], "szName");
        let goods = brought.child("Goods").unwrap();
        assert_eq!(
            goods.named("Good").map(|g| (g.value("szName").unwrap(), g.value("Min"))).collect::<Vec<_>>(),
            [("Oil", None), ("ore", Some("7")), ("Salt", Some("1"))]
        );
    }

    #[test]
    fn a_map_of_the_game_counts_over_the_mods() {
        let no_map = Path::new("no player's map");
        let modded = || xml("<L><Event><szTitle>Snow</szTitle><fProbability>1</fProbability><szImage>mod.dds</szImage></Event></L>");
        let own = xml(
            "<L><Event><szTitle>Elves</szTitle><fProbability>3</fProbability></Event><Event><szTitle>Snow</szTitle><fProbability>2</fProbability></Event><Event><szTitle>Unknown</szTitle></Event></L>",
        );
        let all = under(modded(), no_map, "RRT_Events.xml", Some(&own)).unwrap();
        let said: Vec<_> = all.named("Event").map(|e| ["szTitle", "fProbability", "szImage"].map(|k| e.value(k))).collect();
        assert_eq!(said, [[Some("Snow"), Some("2"), Some("mod.dds")], [Some("Elves"), Some("3"), None]]);
        assert_eq!(under(modded(), no_map, "RRT_Events.xml", None).unwrap(), modded());
    }
}
