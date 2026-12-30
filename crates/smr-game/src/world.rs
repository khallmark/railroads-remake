//! Static world loaded from the original game files: terrain grid and cities.

use crate::files::{Folder, file};
use crate::landscape::Layout;
use crate::lists::tree;
use anyhow::{Context, Result, ensure};
use smr_data::{DecodePolicy, parse_xml};
use std::cell::LazyCell;
use std::path::{Path, PathBuf};

/// Height samples per side of the scenario grid. A larger map (ours) has more: [`World::grid`].
pub const GRID: usize = 601;
/// World units between neighbouring height samples.
pub const SPACING: f32 = 64.0;
/// Vertical scale applied by the original height filter.
pub const VERTICAL_SCALE: f32 = 12.0;

/// Folder of the original game ([`crate::locate`]); one that does not exist when there is none.
pub fn install_dir() -> PathBuf {
    crate::locate::game_dir().unwrap_or_else(|_| "data".into())
}

/// Locomotive definition from RRT_Trains.xml (fields used by the motion model).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Engine {
    pub name: String,
    /// What the player reads: "4-4-0 American" ([`Names`]).
    #[serde(default)]
    pub title: String,
    pub year: i32,
    pub max_speed: f32,
    pub speed0: f32,
    pub power: f32,
    pub cost: i64,
    pub maintenance: i64,
    /// How fast it wears out; 1 in a plain game (`rules.rs`).
    #[serde(default = "plain_wear")]
    pub wear: f32,
    /// `szModel` (.kfm), `szDummyModel` (its couplings) and `szTenderCar` (a RRT_TrainCars name).
    pub kfm: String,
    #[serde(default)]
    pub dummies: String,
    pub tender: Option<String>,
    /// `szCar`: wagon model variant it pulls (`_v1`, `_v2`, `_TGV`).
    #[serde(default)]
    pub car: String,
    /// Coupled length of engine and tender, and of its wagon per good (0 = unknown).
    #[serde(default)]
    pub len: f32,
    /// Length of the locomotive alone without its tender.
    #[serde(default)]
    pub loco_len: f32,
    #[serde(default)]
    pub car_lens: Vec<f32>,
    /// Back hookup of its tender (or 0) and of its wagon per good, from their origins (negative).
    #[serde(default)]
    pub tender_back: f32,
    #[serde(default)]
    pub car_backs: Vec<f32>,
    /// From the engine's origin to its front hookup.
    #[serde(default)]
    pub front: f32,
    /// `<PassengersAndMailOnly>` (e.g. TGV): carries passengers and mail only.
    #[serde(default)]
    pub passengers_and_mail_only: bool,
    /// `szNewTrainImage`: newspaper picture when it comes on sale.
    pub image: Option<String>,
    /// `BitmapIcon`: its picture on the routing screen.
    #[serde(default)]
    pub icon: Option<String>,
    /// `szManufacturerName`.
    #[serde(default)]
    pub manufacturer: String,
    /// `rgbDefaultColor` (copied to a new train's model colour).
    #[serde(default)]
    pub color: [u8; 3],
    /// `RunLength`: way of one round of the wheels' animation, in the model's units.
    #[serde(default)]
    pub run_length: f32,
    /// `HasEngineer`: he is seen in the cab.
    #[serde(default)]
    pub engineer: bool,
}

fn plain_wear() -> f32 {
    1.0
}

impl Engine {
    /// The age that `ticks` of service have given it.
    pub fn aged(&self, ticks: u32) -> u32 {
        if self.wear == 1.0 { ticks } else { (ticks as f32 * self.wear) as u32 }
    }

    /// What it looks like when it is new.
    pub fn look(&self) -> crate::train::Look {
        crate::train::Look { color: self.color, skin: 0, logo: 1 }
    }

    /// The passenger and mail cars sold for this engine, by model file.
    pub(crate) fn passenger_style(&self, year: u32) -> &str {
        const STYLES: &[(&str, &str)] =
            &[("EMD_F3_A", crate::steel::STYLE), ("EMD_GP38_2", crate::steel::STYLE), ("4_8_4_GS_2", crate::steel::STYLE)];
        if self.car != "_v2" || self.year < 1935 || year < 1935 {
            return &self.car;
        }
        let model = crate::assets::stem(&self.kfm).rsplit(['/', '\\']).next().unwrap_or_default();
        STYLES.iter().find(|(name, _)| model.eq_ignore_ascii_case(name)).map_or(&self.car, |&(_, style)| style)
    }

    /// An empty car as specified in the engine's data, also for saves without car bodies.
    pub fn new_car(&self, good: usize) -> crate::economy::Car {
        let size = self.car_lens.get(good).zip(self.car_backs.get(good));
        let body = size.map(|(&len, &back)| crate::economy::Body { style: self.car.clone(), len, back });
        crate::economy::Car { body, ..crate::economy::Car::empty(good) }
    }

    /// "Preferred Cargo" of the new-engine panel: Power ≤ Speed0 → Passenger,
    /// Power > 2·Speed0 → Freight, otherwise Mixed.
    pub fn preferred_cargo(&self) -> &'static str {
        if self.power <= self.speed0 {
            "Passenger"
        } else if self.power > 2.0 * self.speed0 {
            "Freight"
        } else {
            "Mixed"
        }
    }

    /// What it is called in texts; in older saves without a title the wheel arrangement in the
    /// name of its model `4_4_0_American.kfm`, then the name.
    pub fn model_name(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        let stem = crate::assets::stem(&self.kfm);
        let parts: Vec<&str> = stem.split('_').collect();
        let n = parts.iter().take_while(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())).count();
        if n == 0 || n == parts.len() {
            return self.name.clone();
        }
        format!("{} {}", parts[..n].join("-"), parts[n..].join(" "))
    }
}

#[derive(Clone, Debug)]
pub struct City {
    pub name: String,
    /// `<szName>`: what goals and lists of industries call it ([`city_tagged`]).
    pub tag: String,
    /// The size of its kind ([`World::city_type`]), and the one it began with.
    pub level: u32,
    pub first_level: u32,
    /// World position (x east, y north), origin at the grid centre.
    pub pos: [f32; 2],
    /// `<szLandmark>` model, if any.
    pub landmark: Option<String>,
    /// `<bIsStartLocation>`: a railroad may begin here.
    pub start: bool,
    /// `<Rotation>`: the whole city is turned by this angle (radians, counter-clockwise).
    pub turn: f32,
    /// `<CitySongs>`: sound scripts and the eras they are heard in.
    pub songs: Vec<(String, Vec<String>)>,
}

impl City {
    /// World position of a point given from the centre of the unturned city.
    pub fn at(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.turn.sin_cos();
        [self.pos[0] + p[0] * c - p[1] * s, self.pos[1] + p[0] * s + p[1] * c]
    }
}

impl World {
    /// The kind of city of that size.
    pub fn city_type(&self, level: u32) -> Option<&crate::cities::CityType> {
        self.city_types.iter().find(|t| t.size == level)
    }
}

/// The sign a scenario puts before amounts.
pub fn currency(scenario: &smr_data::XmlElement) -> String {
    scenario.value("Currency").unwrap_or_default().trim().to_string()
}

/// The city of that tag. There is none for `ANY_CITY` and misspelt ones.
pub fn city_tagged(cities: &[City], tag: &str) -> Option<usize> {
    cities.iter().position(|c| c.tag.eq_ignore_ascii_case(tag))
}

/// One `<Resource>` of a producer: input and output good names ("None" = no good),
/// `InputOutputRatio` and `MaxStorage` (industries compute their own storage).
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeDef {
    pub input: Option<String>,
    pub output: Option<String>,
    pub ratio: f32,
    pub max: f32,
}

impl RecipeDef {
    pub(crate) fn parse(r: &smr_data::XmlElement, default_ratio: f32) -> Result<Self> {
        let good = |k: &str| r.value(k).map(str::trim).filter(|v| !v.is_empty() && *v != "None").map(str::to_string);
        Ok(Self {
            input: good("Input"),
            output: good("Output"),
            ratio: r.number::<f32>("InputOutputRatio")?.unwrap_or(default_ratio),
            max: r.number::<f32>("MaxStorage")?.unwrap_or(0.0),
        })
    }
}

#[cfg_attr(test, derive(Default))]
#[derive(Clone)]
pub struct World {
    pub name: String,
    /// Height samples per side ([`GRID`], more on a larger map).
    pub grid: usize,
    /// The sign before amounts (`Currency`); empty = "$".
    pub currency: String,
    /// Sound of the conductor who calls people in (`szAllAboardSoundID`).
    pub shout: String,
    /// World ticks of a month (`iTurnsPerMonth`, since 1.1).
    pub turns_per_month: u32,
    /// Filtered heights in world units, row-major, row 0 = north edge.
    pub heights: Vec<f32>,
    /// Raw source height byte (atlas plane 0, red).
    pub source: Vec<u8>,
    /// Height filter blend byte (atlas plane 3, red).
    pub blend: Vec<u8>,
    /// Raw water byte (atlas plane 4, red); a sample is wet when water > source.
    pub water: Vec<u8>,
    /// Terrain material colour key (atlas plane 1, RGB; ~30 palette colours).
    pub material: Vec<[u8; 3]>,
    /// Colour tint multiplied into the terrain (atlas plane 2, RGB; white = none).
    pub tint: Vec<[u8; 3]>,
    /// Colours of shallow and deep water (`szShallowWaterColor`, `szDeepWaterColor`).
    pub water_colors: [[u8; 3]; 2],
    /// Light cube map (`szCubeLightTexture`).
    pub cube_light: String,
    /// Tree uID per sample (atlas plane 6, green; 0 = none, 1 = removed).
    pub clutter_tree: Vec<u8>,
    /// Rock or shrub uID per sample (atlas plane 7, red).
    pub clutter_rock: Vec<u8>,
    pub cities: Vec<City>,
    pub city_types: Vec<crate::cities::CityType>,
    /// Early, middle and late times of cities.
    pub ages: Vec<Age>,
    /// Every engine of the game: those the map's own list names first, in its order, then the rest.
    pub engines: Vec<Engine>,
    /// How many of them the map's own list names: what the rivals choose from.
    pub own_engines: usize,
    /// Year of the oldest engine of the game, whatever the map: prices and
    /// production count their years from it.
    pub first_year: u32,
    /// Scenario goods in RRT_Goods.xml order.
    pub goods: Vec<Good>,
    /// Scenario car types, one per good they carry.
    pub car_types: Vec<CarType>,
    /// Industry types and placed industries (filled by `industries::setup`).
    pub industry_types: Vec<crate::industries::IndustryType>,
    pub industries: Vec<crate::industries::Industry>,
    /// Bridge and tunnel types (RRT_Bridges.xml, RRT_Tunnels.xml).
    pub structures: crate::structures::Structures,
    /// Kinds of stations.
    pub depots: crate::depots::Depots,
    /// Rocks, rapids, animals and the like.
    pub decor: crate::decor::Decor,
    /// Width of a block of a city ([`crate::cities::block`]).
    pub block: f32,
    /// AI characters of the scenario (`<AICharacters>`): name, last name, iRobberSkill.
    pub ai_characters: Vec<(String, String, u32)>,
    /// The other characters of RRT_Characters.xml, for more rivals than the scenario names.
    pub ai_reserve: Vec<(String, String, u32)>,
    /// Characters with their sheets of faces (`szAvatarExpressionsFilename`) and pictures with a
    /// bidding paddle (`szAvatarBiddingFileName`), the human's first.
    pub portraits: Vec<(String, String, String)>,
    /// Scenario eras with victory conditions.
    pub eras: Vec<crate::goals::Era>,
    /// Retirement ranks (RRT_Quayle.xml): name, iMinScore.
    pub ranks: Vec<(String, i64)>,
    /// Rank name → its picture (`szImage`, Interface FPK).
    pub rank_images: Vec<(String, String)>,
    /// Where the scenario's files are.
    pub files: ScenarioFiles,
    pub layout: Layout,
    /// Difficulty levels (RRT_Difficulty.xml), Train Table first.
    pub difficulties: Vec<Difficulty>,
    /// Random events of the scenario and patents.
    pub events: Vec<crate::events::EventDef>,
    pub patents: Vec<crate::events::PatentDef>,
    /// Grid cells in a track's core: another track may only lower them.
    pub track_core: Vec<bool>,
    /// Terrain cells changed while recording (`earthworks::begin`).
    pub terrain_journal: Option<Vec<crate::earthworks::Saved>>,
    /// Every sample's distance to the shore (in samples) on the untouched map.
    pub shore: Vec<u32>,
    /// Every cell earthworks have written since the map was loaded: a save keeps them.
    pub reshaped: std::collections::BTreeSet<usize>,
}

/// A city good with its price range (RRT_Goods.xml MinPrice/MaxPrice).
#[derive(Clone, Debug, PartialEq)]
pub struct Good {
    pub name: String,
    /// Cargo class, also the receipt mode: Mail 0, Passengers 1.
    pub class: u32,
    pub min_price: f32,
    pub max_price: f32,
    /// `<Color>`: its line in the Goods report.
    pub color: [u8; 3],
    /// What the Competition report calls who ships the most of it (`szIndustryLeaderTitle`) and
    /// anybody else who ships it (`szIndustryPlayerTitle`).
    pub titles: [String; 2],
    pub pictures: Pictures,
    /// Where it stands in RRT_Goods.xml.
    pub place: usize,
    /// Its number in older saves: the scenario's list gave the order then.
    pub before: usize,
}

/// The pictures of a good, by the bare names of their files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pictures {
    /// Among a window's texts (`szGTMLIcon`).
    pub text: String,
    /// `BitmapLarge` (64×64), `BitmapSmall` (32×32) and `BitmapTiny` (16×16).
    pub large: String,
    pub small: String,
    pub tiny: String,
    /// Its car from the side, full (`BitmapCar`) and empty (`BitmapCarEmpty`): the sheet, and the
    /// place in it with its size.
    pub cars: [(String, [f32; 4]); 2],
}

impl Pictures {
    fn parse(good: &smr_data::XmlElement) -> Self {
        let bare = |s: Option<&str>| s.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("").to_string();
        let of = |tag: &str| bare(good.child(tag).and_then(|b| b.value("szFile")));
        // what is not said of the empty car is as with the full one
        let mut place = [0.0, 0.0, 32.0, 16.0];
        let cars = ["BitmapCar", "BitmapCarEmpty"].map(|tag| {
            for (v, k) in place.iter_mut().zip(["uiX", "uiY", "uiWidth", "uiHeight"]) {
                *v = good.child(tag).and_then(|b| b.value(k)).and_then(|s| s.trim().parse().ok()).unwrap_or(*v);
            }
            (of(tag), place)
        });
        Self { text: bare(good.value("szGTMLIcon")), large: of("BitmapLarge"), small: of("BitmapSmall"), tiny: of("BitmapTiny"), cars }
    }
}

impl Good {
    /// The passenger car carries Elves on the holiday map.
    pub fn is_passenger(&self) -> bool {
        self.class == 1
    }
}

/// A train car type (RRT_TrainCars.xml).
#[derive(Clone, Debug, PartialEq)]
pub struct CarType {
    pub name: String,
    /// Index into `World::goods`.
    pub good: usize,
    /// `szModel` (.kfm).
    pub kfm: String,
    /// `szDummyModel`: the file its couplings are in.
    pub dummies: String,
    /// `RunLength`, as of an engine.
    pub run_length: f32,
}

fn run_length(n: &smr_data::XmlElement) -> f32 {
    n.value("RunLength").and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
}

fn load_car_types(install: &Path, scenario: &Path, goods: &[Good]) -> Result<Vec<CarType>> {
    let theirs = if scenario.exists() { Some(read_xml(scenario)?) } else { None };
    let common = crate::lists::with_scenario(install, "RRT_TrainCars.xml", theirs.as_ref().map(|s| &s.tree))?;
    let mut wanted = Vec::new();
    if let Some(s) = &theirs {
        s.tree.descendants("TrainCar", &mut wanted);
    }
    let mut all = Vec::new();
    common.descendants("TrainCar", &mut all);
    let known = all.len();
    // (SMR Intercontinental gives the game's wagon for wine to a good of its own)
    let before = crate::lists::without_mods(install, "RRT_TrainCars.xml")?;
    before.descendants("TrainCar", &mut all);
    let (mut out, mut others) = (Vec::new(), Vec::new());
    for (k, c) in all.into_iter().enumerate() {
        let Some(name) = c.value("szName") else { continue };
        let own = wanted.iter().find(|w| w.value("szName").is_some_and(|v| v.eq_ignore_ascii_case(name)));
        // what the scenario says of a car stands before the common file (Germany: casks of beer)
        let value = |tag: &str| own.and_then(|w| w.value(tag)).filter(|v| !v.is_empty()).or_else(|| c.value(tag));
        let Some(good) = value("szGood").and_then(|g| goods.iter().position(|x| x.name == g)) else { continue };
        let car = CarType {
            name: name.to_string(),
            good,
            kfm: value("szModel").unwrap_or_default().to_string(),
            dummies: value("szDummyModel").unwrap_or_default().trim().to_string(),
            run_length: run_length(c),
        };
        if k < known && (wanted.is_empty() || own.is_some()) { out.push(car) } else { others.push(car) }
    }
    // (some players' maps leave out the wagon of a good they have)
    for car in others {
        if !out.iter().any(|c: &CarType| c.good == car.good) {
            out.push(car);
        }
    }
    Ok(out)
}

/// Cargo class number from `szClass`: it decides what is paid and
/// how heavy a carload is ([`crate::economy::CAR_LOAD`]).
fn class_number(class: &str) -> u32 {
    const CLASSES: [&str; 5] = ["Mail", "Passenger", "FastFreight", "Freight", "BulkFreight"];
    CLASSES.iter().position(|c| c.eq_ignore_ascii_case(class.trim_end_matches('s'))).unwrap_or(3) as u32
}

/// How cities sound at a time (RRT_Eras.xml, and the scenario's `EraXMLFile` for the songs).
#[derive(Clone, Debug)]
pub struct Age {
    pub id: String,
    /// The last year of it.
    pub stop: u32,
    /// Songs of the cities that have none of their own.
    pub songs: Vec<String>,
}

/// Texts of the children of that name.
fn texts(node: &smr_data::XmlElement, name: &str) -> Vec<String> {
    node.named(name).map(|n| n.text.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn load_ages(install: &Path, scenario: Option<&Path>) -> Vec<Age> {
    let songs = scenario.and_then(|p| read_xml(p).ok());
    let of = |id: &str| {
        let era = songs.as_ref()?.tree.named("Era").find(|e| e.value("szEraID") == Some(id))?;
        Some(texts(era.child("EraCitySongs")?, "szEraCitySong"))
    };
    let Ok(years) = read_xml(&file(install, "Assets/XML/RRT_Eras.xml")) else { return Vec::new() };
    let age = |e: &smr_data::XmlElement| {
        let id = e.value("szEraID")?.to_string();
        Some(Age { stop: e.number("iStopYear").ok()??, songs: of(&id).unwrap_or_default(), id })
    };
    years.tree.named("Era").filter_map(age).collect()
}

/// Scenario goods: Passengers and Mail (some players' maps do without one of them, and the holiday
/// map has Elves in the passenger car) and those of the
/// scenario's list, all of the common list without one, in the order of RRT_Goods.xml
/// (the scenario's file only picks).
fn load_goods(install: &Path, scenario_goods: Option<&Path>) -> Result<Vec<Good>> {
    let common = tree(install, "RRT_Goods.xml")?;
    let theirs = scenario_goods.filter(|p| p.exists()).map(read_xml).transpose()?;
    let mut found = Vec::new();
    theirs.as_ref().map_or(&common, |s| &s.tree).descendants("Good", &mut found);
    let found: Vec<&str> = found.iter().filter_map(|g| g.value("szName")).filter(|n| !n.is_empty()).collect();
    let has = |all: &[String], n: &str| all.iter().any(|x| x.eq_ignore_ascii_case(n));
    let mut names: Vec<String> =
        ["Passengers", "Mail"].map(String::from).into_iter().filter(|n| found.iter().any(|f| f.eq_ignore_ascii_case(n))).collect();
    for n in found {
        if !has(&names, n) {
            names.push(n.to_string());
        }
    }
    let mut known = Vec::new();
    common.descendants("Good", &mut known);
    let mut goods = Vec::new();
    for (before, name) in names.iter().enumerate() {
        let name = name.as_str();
        let (place, node) = known
            .iter()
            .enumerate()
            .find(|g| g.1.value("szName").is_some_and(|v| v.eq_ignore_ascii_case(name)))
            .with_context(|| format!("RRT_Goods.xml has no {name}"))?;
        let class = class_number(node.value("szClass").unwrap_or(""));
        goods.push(Good {
            name: name.into(),
            class,
            min_price: node.number::<f32>("MinPrice")?.unwrap_or(0.0),
            max_price: node.number::<f32>("MaxPrice")?.unwrap_or(0.0),
            color: {
                let mut c = node.value("Color").unwrap_or("").split(',').map(|v| v.trim().parse().unwrap_or(128));
                [0; 3].map(|_: u8| c.next().unwrap_or(128))
            },
            titles: ["szIndustryLeaderTitle", "szIndustryPlayerTitle"].map(|t| node.value(t).unwrap_or("").trim().to_string()),
            pictures: Pictures::parse(node),
            place,
            before,
        });
    }
    goods.sort_by_key(|g| g.place);
    Ok(goods)
}

impl World {
    /// Column and row of the middle sample.
    fn half(&self) -> f32 {
        (self.grid - 1) as f32 * 0.5
    }

    /// World position -> fractional grid coordinates (column, row).
    pub fn to_grid(&self, p: [f32; 2]) -> [f32; 2] {
        [p[0] / SPACING + self.half(), self.half() - p[1] / SPACING]
    }

    /// Grid coordinates (column, row) -> world position.
    pub fn grid_to_world(&self, g: [f32; 2]) -> [f32; 2] {
        [(g[0] - self.half()) * SPACING, (self.half() - g[1]) * SPACING]
    }

    /// How much further apart than its scenario says everything on it lies: more than once on a
    /// map stretched by `bigmap`.
    pub fn spread(&self) -> f32 {
        if self.layout.size == 0 { 1.0 } else { (self.grid - 1) as f32 / (GRID - 1) as f32 }
    }

    /// The map in play reaches this far from the centre, 0.7 of the terrain:
    /// the minimap's picture and the camera's limits.
    pub fn map_half(&self) -> f32 {
        self.half() * SPACING * 0.7
    }

    /// Only the unused margin fades. Finish before the outermost terrain samples.
    pub(crate) fn haze_bounds(&self) -> [f32; 2] {
        let edge = self.half() * SPACING;
        [edge * 0.80, edge * 0.99]
    }

    /// Match the terrain shader's smoothstep along both axes, including corners.
    pub(crate) fn scenery_visibility(&self, pos: [f32; 2]) -> f32 {
        let [start, end] = self.haze_bounds();
        pos.into_iter()
            .map(|v| {
                let t = ((v.abs() - start) / (end - start)).clamp(0.0, 1.0);
                1.0 - t * t * (3.0 - 2.0 * t)
            })
            .product()
    }

    /// Which of [`Self::ages`] a year is in; after them all the last one goes on.
    pub fn age(&self, year: u32) -> usize {
        self.ages.iter().position(|a| year <= a.stop).unwrap_or(self.ages.len().saturating_sub(1))
    }

    pub fn load_us_east(install: &Path) -> Result<Self> {
        Self::load_scenario(install, "US_East")
    }

    /// Load scenario `folder` of `Assets/XML/_SCENARIOS_` (US_East, UK, France, …).
    pub fn load_scenario(install: &Path, folder: &str) -> Result<Self> {
        Self::load_layout(install, folder, Layout::default())
    }

    /// The same with a game's own industries, buildings and, if chosen, land and city places.
    pub fn load_layout(install: &Path, folder: &str, layout: Layout) -> Result<Self> {
        let files = ScenarioFiles::find(install, folder)?;
        let scenario = read_xml(&files.xml)?;
        let name = scenario.tree.value("szMapName").unwrap_or(folder).to_string();
        let mut map = files.map.clone().ok_or_else(|| anyhow::anyhow!("{folder}: no map"))?;
        if !layout.exact {
            // begun before the patch was there, which has another land for Multiplayer_04
            map = crate::files::unpatched(install, map);
        }
        let raw = std::fs::read(&map).context("Reading terrain atlas")?;
        let atlas = crate::tga::decode(&raw).with_context(|| format!("{}: not a map", map.display()))?;
        // squares under one another, 601 a side on the maps of the game; the map editor makes them
        // up to 1501
        let grid = atlas.width;
        ensure!((3..=2001).contains(&grid) && atlas.height >= 5 * grid, "Atlas needs at least five planes");
        let planes: Vec<&[[u8; 4]]> = atlas.pixels.as_chunks::<4>().0.chunks_exact(grid * grid).collect();
        let rgb = |plane: usize| -> Vec<[u8; 3]> { planes[plane].iter().map(|&[r, g, b, _]| [r, g, b]).collect() };
        let material = rgb(1);
        let tint = rgb(2);
        // defaults, the original
        let colour = |tag: &str, default: [u8; 3]| {
            let parts: Vec<u8> = scenario.tree.value(tag).unwrap_or("").split(',').filter_map(|v| v.trim().parse().ok()).collect();
            <[u8; 3]>::try_from(parts).unwrap_or(default)
        };
        let water_colors = [colour("szShallowWaterColor", [33, 226, 238]), colour("szDeepWaterColor", [21, 72, 107])];
        let channel =
            |plane: usize, k: usize| -> Vec<u8> { planes.get(plane).map_or_else(Vec::new, |p| p.iter().map(|px| px[k]).collect()) };
        let (clutter_tree, clutter_rock) = (channel(6, 1), channel(7, 0));
        let source = channel(0, 0);
        let blend = channel(3, 0);
        let water = channel(4, 0);
        let heights = smr_map::filter_heights_single(grid, grid, &source, &blend, VERTICAL_SCALE)?;

        let names = Names::load(install, Some(&files));
        let cities_file = files.cities.as_ref().ok_or_else(|| anyhow::anyhow!("{folder}: no cities"))?;
        let cities_xml = read_xml(cities_file)?;
        let defaults = if layout.inherit_city_types {
            crate::lists::city_defaults(install)?
        } else if (layout.regional || layout.manhattan) && folder.eq_ignore_ascii_case("Santa") {
            // Early Super saves applied the holiday city list twice, changing the spacing
            // of random towns. Extended saves lack both placement flags.
            crate::lists::with_scenario(install, "RRT_Cities.xml", Some(&cities_xml.tree))?
        } else {
            tree(install, "RRT_Cities.xml")?
        };
        let city_types = crate::cities::types_from(&defaults, &cities_xml.tree)?;
        let region = if layout.regional
            && layout.manhattan
            && !layout.land
            && !layout.cities
            && grid == GRID
            && crate::files::map(install).is_none()
        {
            crate::geography::region(folder)
        } else {
            None
        };
        let mut cities = Vec::new();
        for node in cities_xml.tree.named("City") {
            let Some(tag) = node.value("szName") else {
                continue;
            };
            let (Some(x), Some(y)) = (node.number::<i32>("StartX")?, node.number::<i32>("StartY")?) else {
                continue;
            };
            let Ok(mut pos) = smr_map::city_world_xy_single([x, y], SPACING) else { continue };
            if let Some(grid) = region.and_then(|r| r.site(tag, [x, y])) {
                pos = crate::geography::position(grid);
            } else if !layout.regional
                && layout.manhattan
                && !layout.land
                && !layout.cities
                && folder.eq_ignore_ascii_case("US_East")
                && grid == GRID
                && tag == "TAG_US_NORTHEAST_NAME_NEW_YORK"
                && [x, y] == [299, 45]
            {
                // Saves between the Manhattan correction and the regional audit.
                pos = crate::geography::position([448, 156]);
            }
            // (a kind that is not listed counts as the smallest)
            let level = node.value("Type").and_then(|k| city_types.iter().find(|t| t.name.eq_ignore_ascii_case(k))).map_or(0, |t| t.size);
            cities.push(City {
                name: names.of(tag),
                tag: tag.to_string(),
                level,
                first_level: level,
                pos,
                landmark: node.value("szLandmark").filter(|s| !s.is_empty()).map(str::to_string),
                start: node.value("bIsStartLocation").is_some_and(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1"),
                // the original's rotation matrix turns clockwise
                turn: -node.number::<f32>("Rotation").ok().flatten().unwrap_or(0.0).to_radians(),
                songs: node
                    .child("CitySongs")
                    .into_iter()
                    .flat_map(|s| s.named("CitySong"))
                    .filter_map(|s| {
                        Some((s.value("szSongID")?.to_string(), s.child("SongEras").map(|e| texts(e, "szSongEra")).unwrap_or_default()))
                    })
                    .collect(),
            });
        }
        let quayle = file(install, "Assets/XML/RRT_Quayle.xml");
        let (mut engines, own_engines) = load_engines(install, files.trains.as_deref(), &names)?;
        let first_year = engines.iter().map(|e| e.year).min().unwrap_or(0).max(0) as u32;
        let goods = load_goods(install, files.goods.as_deref())?;
        let car_types = load_car_types(install, files.cars.as_deref().unwrap_or(Path::new("")), &goods)?;
        measure_trains(install, &mut engines, &goods, &car_types);
        let mut world = Self {
            name,
            grid,
            currency: currency(&scenario.tree),
            shout: scenario.tree.value("szAllAboardSoundID").unwrap_or("AS3D_ALL_ABOARD").to_string(),
            turns_per_month: scenario
                .tree
                .value("iTurnsPerMonth")
                .and_then(|v| v.trim().parse().ok())
                .filter(|&n| n > 0)
                .unwrap_or(smr_sim::MONTH_TICKS),
            heights,
            source,
            blend,
            water,
            material,
            tint,
            water_colors,
            cube_light: scenario.tree.value("szCubeLightTexture").unwrap_or("RRT_Cube_Light_map_128.dds").to_string(),
            clutter_tree,
            clutter_rock,
            cities,
            city_types,
            ages: load_ages(install, files.eras.as_deref()),
            engines,
            own_engines,
            first_year,
            goods,
            car_types,
            industry_types: Vec::new(),
            industries: Vec::new(),
            structures: Default::default(),
            depots: crate::depots::Depots::load(install, files.depots.as_deref())?,
            decor: Default::default(),
            block: crate::cities::block(install, files.cities.as_deref()),
            ai_characters: load_ai_characters(install, Some(&scenario.tree)),
            ai_reserve: Vec::new(),
            portraits: load_portraits(install),
            eras: Vec::new(),
            ranks: load_ranks(files.quayle.as_deref().unwrap_or(&quayle)),
            rank_images: load_rank_images(files.quayle.as_deref().unwrap_or(&quayle)),
            difficulties: load_difficulties(install),
            events: Vec::new(),
            patents: Vec::new(),
            track_core: Vec::new(),
            terrain_journal: None,
            shore: Vec::new(),
            reshaped: Default::default(),
            files: files.clone(),
            layout,
        };
        world.ai_reserve =
            load_ai_characters(install, None).into_iter().filter(|c| !world.ai_characters.iter().any(|a| a.0 == c.0)).collect();
        let mut rng = crate::cities::Lcg(layout.seed);
        if layout.land {
            let trees: Vec<u8> = crate::clutter::ClutterSets::load(install)?.trees.iter().map(|t| t.uid).collect();
            crate::landscape::randomize_land(&mut world, &trees, &mut rng);
            world.rebuild_heights()?;
        }
        let listed = world.cities.len();
        if layout.size > 0 {
            let region = region.filter(|r| r.has_regional_towns());
            let mut towns = crate::cities::Lcg(layout.seed ^ 0xB166);
            if let Some(r) = region {
                r.populate(&mut world, &mut towns);
            }
            let grid = crate::bigmap::grid_of(layout.size);
            crate::bigmap::stretch(&mut world, grid);
            world.rebuild_heights()?;
            let k = world.spread();
            for c in &mut world.cities {
                c.pos = [c.pos[0] * k, c.pos[1] * k];
            }
            if region.is_none() {
                crate::bigmap::add_cities(&mut world, install, &mut towns);
            }
        }
        if layout.cities {
            crate::landscape::randomize_cities(&mut world, &mut rng);
        }
        if layout.exact {
            let tags: Vec<String> = world.cities[..listed].iter().map(|c| c.tag.clone()).collect();
            let order = crate::tables::order(&tags.iter().map(String::as_str).collect::<Vec<_>>());
            // (those a larger map has got stay behind them)
            world.cities[..listed].sort_by_key(|c| order.iter().position(|o| o.eq_ignore_ascii_case(&c.tag)));
        }
        world.eras = crate::goals::parse_eras(&scenario.tree, &world.cities);
        world.events = crate::events::load_events(install, files.events.as_deref(), &world.goods);
        world.patents = crate::events::load_patents(install, &world.goods);
        match crate::structures::Structures::load(install, files.bridges.as_deref(), files.tunnels.as_deref()) {
            Ok(s) => world.structures = s,
            Err(e) => eprintln!("structures: {e:#}"),
        }
        // industries press their stamps into the terrain, so they are part of loading the map
        if let Err(e) = crate::industries::setup(&mut world, install) {
            eprintln!("industries: {e:#}");
        }
        // (none on a random landscape)
        if !layout.land {
            match crate::decor::Decor::load(install, files.decorations.as_deref(), &world) {
                Ok(d) => world.decor = d,
                Err(e) => eprintln!("decorations: {e:#}"),
            }
        }
        Ok(world)
    }

    /// Recompute filtered heights after `source` changed (terrain stamps).
    pub fn rebuild_heights(&mut self) -> Result<()> {
        self.heights = smr_map::filter_heights_single(self.grid, self.grid, &self.source, &self.blend, VERTICAL_SCALE)?;
        Ok(())
    }

    /// The same for the samples in and next to columns c0..c1 and rows r0..r1.
    pub fn refilter(&mut self, (c0, c1, r0, r1): (usize, usize, usize, usize)) {
        for row in r0.saturating_sub(2)..(r1 + 2).min(self.grid) {
            for col in c0.saturating_sub(2)..(c1 + 2).min(self.grid) {
                let i = self.index(col, row);
                self.heights[i] = smr_map::filter_height_at(self.grid, self.grid, &self.source, &self.blend, VERTICAL_SCALE, col, row);
            }
        }
    }

    pub fn index(&self, col: usize, row: usize) -> usize {
        row * self.grid + col
    }

    pub fn is_wet(&self, col: usize, row: usize) -> bool {
        let i = self.index(col, row);
        self.water[i] > self.source[i]
    }

    /// Whether the water reaches the ground of a sample as it is drawn, also where both are level.
    pub fn flooded(&self, col: usize, row: usize) -> bool {
        self.heights[self.index(col, row)] <= self.water_level(col, row)
    }

    /// Height of the water surface at a sample.
    pub fn water_level(&self, col: usize, row: usize) -> f32 {
        (self.water[self.index(col, row)] as f32 + 0.95) * VERTICAL_SCALE
    }

    /// Wet test at a world position (nearest sample; off-map counts as wet).
    pub fn is_wet_at(&self, p: [f32; 2]) -> bool {
        let g = self.to_grid(p);
        let (x, y) = (g[0].round(), g[1].round());
        if x < 0.0 || y < 0.0 || x > (self.grid - 1) as f32 || y > (self.grid - 1) as f32 {
            return true;
        }
        self.is_wet(x as usize, y as usize)
    }

    /// Whether the ground is under water at the sample of the cell `p` is in (a depot's place, 1.1).
    pub fn in_water(&self, p: [f32; 2]) -> bool {
        let [c, r] = self.to_grid(p).map(|v| v.clamp(0.0, (self.grid - 1) as f32) as usize);
        self.heights[self.index(c, r)] < self.water_level(c, r)
    }

    /// Whether the shore is within `reach` of `p`, water included.
    pub fn near_shore(&self, p: [f32; 2], reach: f32) -> bool {
        let [c, r] = self.to_grid(p).map(|v| v.clamp(0.0, (self.grid - 1) as f32) as usize);
        self.shore.get(self.index(c, r)).is_some_and(|&d| reach / SPACING >= d as f32)
    }

    /// The way ground of these height bytes faces at a sample, from the six triangles around it.
    fn facing(&self, heights: &[u8], col: usize, row: usize) -> [f32; 3] {
        let last = self.grid as i64 - 1;
        let h = |dc: i64, dr: i64| {
            heights[self.index((col as i64 + dc).clamp(0, last) as usize, (row as i64 + dr).clamp(0, last) as usize)] as f32
        };
        let (w, n, ne, e, s, sw) = (h(-1, 0), h(0, -1), h(1, -1), h(1, 0), h(0, 1), h(-1, 1));
        let x = -(2.0 * (e - w) + (ne - n) + (s - sw)) * SPACING * VERTICAL_SCALE;
        let y = (2.0 * (s - n) + (e - ne) + (sw - w)) * SPACING * VERTICAL_SCALE;
        let z = 6.0 * SPACING * SPACING;
        let len = (x * x + y * y + z * z).sqrt();
        [x / len, y / len, z / len]
    }

    /// How the ground is lit at a sample, which way the picture of a cliff goes there and where a
    /// wave runs: the way it faces, with those around it mixed in as their heights are.
    pub fn slope(&self, col: usize, row: usize) -> [f32; 3] {
        // the edge of the map is like what is beside it
        let (col, row) = (col.clamp(1, self.grid - 2), row.clamp(1, self.grid - 2));
        let own = self.blend[self.index(col, row)] as f32 / 255.0;
        let corner = (1.0 - own) * 0.1;
        let mut out = [0.0; 3];
        for (dc, dr) in (0..9).map(|k| (k % 3, k / 3)) {
            let share = match (dc == 1, dr == 1) {
                (true, true) => own,
                (false, false) => corner,
                _ => corner * 1.5,
            };
            let faces = self.facing(&self.source, col + dc - 1, row + dr - 1);
            (0..3).for_each(|k| out[k] += share * faces[k]);
        }
        out
    }

    /// The same at a point, blended between the four samples around it; off the map
    /// it is straight up.
    pub fn facing_over(&self, heights: &[u8], p: [f32; 2]) -> [f32; 3] {
        let g = self.to_grid(p);
        if g.iter().any(|x| !(0.0..=(self.grid - 1) as f32).contains(x)) {
            return [0.0, 0.0, 1.0];
        }
        let (c, r) = (g[0].floor() as usize, g[1].floor() as usize);
        let (fx, fy) = (g[0].fract(), g[1].fract());
        let (c1, r1) = ((c + 1).min(self.grid - 1), (r + 1).min(self.grid - 1));
        let corner = [(c, r), (c1, r), (c, r1), (c1, r1)].map(|(c, r)| self.facing(heights, c, r));
        std::array::from_fn(|k| {
            (corner[0][k] * (1.0 - fx) + corner[1][k] * fx) * (1.0 - fy) + (corner[2][k] * (1.0 - fx) + corner[3][k] * fx) * fy
        })
    }

    pub fn facing_at(&self, p: [f32; 2]) -> [f32; 3] {
        self.facing_over(&self.source, p)
    }

    /// Terrain material (index into `terrain_mat::MATERIALS`) at the nearest sample.
    pub fn material_at(&self, p: [f32; 2]) -> u8 {
        let g = self.to_grid(p);
        let max = (self.grid - 1) as f32;
        let (c, r) = (g[0].round().clamp(0.0, max) as usize, g[1].round().clamp(0.0, max) as usize);
        crate::terrain_mat::material_of(self.material[self.index(c, r)])
    }

    /// Water surface `(water + 0.95)·12` at the nearest sample, when it is wet.
    pub fn water_surface_at(&self, p: [f32; 2]) -> Option<f32> {
        let g = self.to_grid(p);
        let max = (self.grid - 1) as f32;
        let (c, r) = (g[0].round().clamp(0.0, max) as usize, g[1].round().clamp(0.0, max) as usize);
        self.is_wet(c, r).then(|| (self.water[self.index(c, r)] as f32 + 0.95) * VERTICAL_SCALE)
    }

    /// Height with water (as version 1.1 has it): the
    /// ground as [`Self::height_at`] has it, or the water where that does not rise over it, at its
    /// level in the sample up and to the left; then it is wet. Off the map it is 0 and dry.
    pub fn surface_at(&self, p: [f32; 2]) -> (f32, bool) {
        self.over_water(p, |i| self.heights[i])
    }

    /// The same over the map's own height bytes, which is what planned track is measured against.
    pub fn base_at(&self, p: [f32; 2]) -> (f32, bool) {
        self.over_water(p, |i| self.source[i] as f32 * VERTICAL_SCALE)
    }

    fn over_water(&self, p: [f32; 2], ground: impl Fn(usize) -> f32) -> (f32, bool) {
        let g = self.to_grid(p);
        if g.iter().any(|x| !(0.0..=(self.grid - 1) as f32).contains(x)) {
            return (0.0, false);
        }
        let (h, water) = (self.between(g, ground), self.water_level(g[0] as usize, g[1] as usize));
        if h > water { (h, false) } else { (water, true) }
    }

    /// Height of the ground alone, be it under water; off the map that of the nearest edge.
    pub fn height_at(&self, p: [f32; 2]) -> f32 {
        self.between(self.to_grid(p).map(|x| x.clamp(0.0, (self.grid - 1) as f32)), |i| self.heights[i])
    }

    /// Between the four samples around a place on the grid.
    fn between(&self, g: [f32; 2], of: impl Fn(usize) -> f32) -> f32 {
        let [c, r] = g.map(|x| x as usize);
        let (c1, r1) = ((c + 1).min(self.grid - 1), (r + 1).min(self.grid - 1));
        let (fx, fy) = (g[0] - c as f32, g[1] - r as f32);
        let h = |c, r| of(self.index(c, r));
        let top = h(c, r) * (1.0 - fx) + h(c1, r) * fx;
        let bottom = h(c, r1) * (1.0 - fx) + h(c1, r1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// Height of the ground's sample nearest to a world position.
    pub fn sample_height(&self, p: [f32; 2]) -> f32 {
        let [c, r] = self.to_grid(p).map(|x| x.round_ties_even().clamp(0.0, (self.grid - 1) as f32) as usize);
        self.heights[self.index(c, r)]
    }
}

/// `Scale` of RRT_Trains.xml: engines and their tenders (gets it for the tender);
/// wagons have the 1.0 of RRT_TrainCars.xml.
pub const ENGINE_SCALE: f32 = 2.0;

/// The model and the couplings (`szModel`, `szDummyModel`) of a wagon in an engine's variant, which
/// goes before the ending (`Mail_Car.kfm`, `_v2` -> `Mail_Car_v2.kfm`). Where there is no such model
/// (ours; mods and players' maps have some) it is the later one of the game's two, or the first.
pub fn car_variant(assets: &crate::assets::Assets, kfm: &str, dummies: &str, variant: &str) -> (String, String) {
    let of = |name: &str, variant: &str| match name.rfind('.') {
        Some(dot) => format!("{}{variant}{}", &name[..dot], &name[dot..]),
        None => name.to_string(),
    };
    // (`_v15` came between them)
    let near = if variant == "_v15" { "_v1" } else { "_v2" };
    let first = |name: &str| [variant, near].iter().map(|v| of(name, v)).find(|n| assets.contains(n)).unwrap_or_else(|| of(name, "_v1"));
    (first(kfm), first(dummies))
}

/// A tender of RRT_TrainCars.xml.
#[derive(Clone, Debug)]
pub struct Tender {
    pub name: String,
    pub kfm: String,
    pub dummies: String,
    pub run_length: f32,
}

pub fn tender_models(install: &Path) -> Vec<Tender> {
    let Ok(x) = tree(install, "RRT_TrainCars.xml") else { return Vec::new() };
    let mut all = Vec::new();
    x.descendants("TenderCar", &mut all);
    let tender = |c: &&smr_data::XmlElement| {
        let text = |k: &str| c.value(k).unwrap_or_default().trim().to_string();
        Some(Tender {
            name: c.value("szName")?.to_string(),
            kfm: c.value("szModel")?.to_string(),
            dummies: text("szDummyModel"),
            run_length: run_length(c),
        })
    };
    all.iter().filter_map(tender).collect()
}

/// The engineers of RRT_Trains.xml (.kfm); each engine that has one gets any of them.
pub fn engineer_models(install: &Path) -> Vec<String> {
    let Ok(x) = tree(install, "RRT_Trains.xml") else { return Vec::new() };
    let mut all = Vec::new();
    x.descendants("Engineers", &mut all);
    all.iter().flat_map(|e| e.named("Model")).map(|m| m.text.trim().to_string()).collect()
}

/// Coupled lengths from the models' hookups, as the original measures a train.
fn measure_trains(install: &Path, engines: &mut [Engine], goods: &[Good], cars: &[CarType]) {
    use crate::model::Couplings;
    let Ok(assets) = crate::assets::Assets::open(install) else { return };
    let tenders = tender_models(install);
    let size = |kfm: &str, dummies: &str| Couplings::load(&assets, dummies, kfm).map_or((0.0, 0.0), |c| (c.length(), c.back));
    let mut variants: std::collections::HashMap<String, Vec<(f32, f32)>> = Default::default();
    for e in engines {
        let tender = e.tender.as_ref().and_then(|t| tenders.iter().find(|x| x.name == *t)).map_or((0.0, 0.0), |t| size(&t.kfm, &t.dummies));
        let own = Couplings::load(&assets, &e.dummies, &e.kfm);
        e.loco_len = own.map_or(0.0, |c| c.length()) * ENGINE_SCALE;
        e.len = e.loco_len + tender.0 * ENGINE_SCALE;
        e.tender_back = tender.1 * ENGINE_SCALE;
        e.front = own.map_or(0.0, |c| c.front) * ENGINE_SCALE;
        let sizes = variants.entry(e.car.clone()).or_insert_with(|| {
            let of = |c: &CarType| {
                let (kfm, dummies) = car_variant(&assets, &c.kfm, &c.dummies, &e.car);
                size(&kfm, &dummies)
            };
            (0..goods.len()).map(|g| cars.iter().find(|c| c.good == g).map_or((0.0, 0.0), of)).collect()
        });
        (e.car_lens, e.car_backs) = sizes.iter().copied().unzip();
    }
}

/// Every engine there is with the mods in use, before a map is chosen.
pub fn engines(install: &Path) -> Result<Vec<Engine>> {
    Ok(load_engines(install, None, &Names::load(install, None))?.0)
}

/// The mods that bring engines, by title, with the names of theirs that the game itself has not.
pub fn brought_engines(install: &Path) -> Vec<(String, std::collections::BTreeSet<String>)> {
    let names = |list: &smr_data::XmlElement| {
        list.named("Train").filter_map(|t| t.value("szName").map(engine_id)).collect::<std::collections::BTreeSet<String>>()
    };
    let mut known = crate::lists::without_mods(install, "RRT_Trains.xml").map(|t| names(&t)).unwrap_or_default();
    let mut all = Vec::new();
    for m in crate::files::mods(install) {
        let Some(list) = m.list("RRT_Trains.xml").and_then(|p| read_xml(&p).ok()) else { continue };
        let new: std::collections::BTreeSet<String> = names(&list.tree).difference(&known).cloned().collect();
        if !new.is_empty() {
            known.extend(new.iter().cloned());
            all.push((m.title, new));
        }
    }
    all
}

/// Every engine of the common RRT_Trains.xml, those of the scenario's list (names only) first, and
/// how many it names.
fn load_engines(install: &Path, list: Option<&Path>, names: &Names) -> Result<(Vec<Engine>, usize)> {
    let common = tree(install, "RRT_Trains.xml")?;
    let mut all = Vec::new();
    for node in common.named("Train") {
        let d = smr_data::TrainDefinition::from_xml(node, "RRT_Trains.xml")?;
        all.push(Engine {
            name: engine_id(&d.id),
            title: names.of(&d.id),
            year: d.year.unwrap_or(0),
            max_speed: d.maximum_speed.unwrap_or(0.0) as f32,
            speed0: d.reference_speed.unwrap_or(0.0) as f32,
            power: d.power.unwrap_or(1.0) as f32,
            cost: d.purchase_cost.unwrap_or(0),
            maintenance: d.maintenance_cost.unwrap_or(0),
            wear: 1.0,
            kfm: d.model.clone().unwrap_or_default(),
            dummies: d.data.value("szDummyModel").unwrap_or_default().trim().to_string(),
            tender: d.data.value("szTenderCar").filter(|s| !s.is_empty()).map(str::to_string),
            car: d.data.value("szCar").unwrap_or("_v1").to_string(),
            len: 0.0,
            loco_len: 0.0,
            car_lens: Vec::new(),
            tender_back: 0.0,
            car_backs: Vec::new(),
            front: 0.0,
            passengers_and_mail_only: d
                .data
                .value("PassengersAndMailOnly")
                .is_some_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true")),
            image: d.data.value("szNewTrainImage").filter(|s| !s.is_empty()).map(str::to_string),
            icon: d
                .data
                .child("BitmapIcon")
                .and_then(|b| b.value("szFile"))
                .and_then(|f| f.rsplit(['/', '\\']).next())
                .map(|f| f.trim().to_string()),
            manufacturer: d.data.value("szManufacturerName").unwrap_or("").to_string(),
            color: d
                .data
                .value("rgbDefaultColor")
                .map(|v| {
                    let c: Vec<u8> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    [c.first().copied().unwrap_or(255), c.get(1).copied().unwrap_or(255), c.get(2).copied().unwrap_or(255)]
                })
                .unwrap_or([255; 3]),
            run_length: run_length(&d.data),
            engineer: d.data.value("HasEngineer").is_some_and(|v| v.trim() == "1"),
        });
    }
    let brought = crate::lists::brought(install, "RRT_Trains.xml");
    let Some(list) = list.or(brought.as_deref()) else {
        let own = all.len();
        return Ok((all, own));
    };
    let wanted = read_xml(list)?;
    let names = wanted.tree.named("Train").filter_map(|t| t.value("szName"));
    let mut engines: Vec<Engine> = names.filter_map(|n| all.iter().find(|e| e.name.eq_ignore_ascii_case(&engine_id(n))).cloned()).collect();
    let own = engines.len();
    all.retain(|e| !engines.iter().any(|o| o.name == e.name));
    engines.append(&mut all);
    Ok((engines, own))
}

pub fn read_xml(path: &Path) -> Result<smr_data::XmlFile> {
    let raw = std::fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
    let parse = |raw: &[u8]| parse_xml(&path.to_string_lossy(), raw, DecodePolicy::ObservedGame);
    parse(&raw).or_else(|e| parse(&closed(&raw).ok_or(e)?))
}

/// A list whose last tag does not close it, as in one of the players' maps; the original reads it.
fn closed(raw: &[u8]) -> Option<Vec<u8>> {
    let from = raw.windows(2).position(|w| w[0] == b'<' && w[1].is_ascii_alphabetic())?;
    let name = raw[from + 1..].split(|b| !b.is_ascii_alphanumeric() && *b != b'_').next()?;
    let body = raw.trim_ascii_end();
    let opened_again = [b"<", name, b">"].concat();
    let body = body.strip_suffix(&opened_again[..]).unwrap_or(body);
    Some([body, b"</", name, b">"].concat())
}

/// What the game calls its cities and engines, by their tags (`Names_ENU.xml`).
#[derive(Clone, Debug, Default)]
pub struct Names(std::collections::HashMap<String, String>);

impl Names {
    /// The game's own, those beside its scenario (the holiday map has some), those of the mods over
    /// them, and those of a player's map.
    pub fn load(install: &Path, scenario: Option<&ScenarioFiles>) -> Self {
        const COMMON: &str = "Names_ENU.xml";
        let mut all = Self::default();
        // (installers of mods leave a list with their names among the other lists)
        let common = ["Localization", "XML"].map(|dir| file(install, &format!("Assets/{dir}/{COMMON}")));
        let beside = scenario.filter(|_| crate::files::map(install).is_none()).map(|s| scenario_folder(install, &s.folder).join(COMMON));
        let theirs = scenario.and_then(|s| s.names.clone());
        let lists = common.into_iter().chain(beside).chain(crate::files::lists(install, COMMON)).chain(theirs);
        lists.filter_map(|p| read_xml(&p).ok()).for_each(|x| all.add(&x.tree));
        all
    }

    fn add(&mut self, tree: &smr_data::XmlElement) {
        let mut keys = Vec::new();
        tree.descendants("TextKey", &mut keys);
        self.0.extend(
            keys.iter().filter_map(|k| Some((k.value("Tag")?.to_string(), k.value("Text").filter(|t| !t.is_empty())?.to_string()))),
        );
    }

    /// The text of a tag; one that is not in the list says it itself ([`display_name`]).
    pub fn of(&self, tag: &str) -> String {
        self.0.get(tag).cloned().unwrap_or_else(|| display_name(tag))
    }
}

/// What saved games know an engine by: `TAG_NAME_IRON_DUKE` -> `Iron Duke`.
pub fn engine_id(tag: &str) -> String {
    if tag.starts_with("TAG_NAME_") { display_name(tag) } else { tag.to_string() }
}

/// `TAG_US_NORTHEAST_NAME_ATLANTIC_CITY` -> `Atlantic City`.
pub fn display_name(tag: &str) -> String {
    let short = tag.rsplit_once("_NAME_").map_or(tag, |(_, n)| n);
    short
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let lower = w.to_lowercase();
            if w.len() <= 2 && w != "OF" {
                return w.to_string(); // state codes like PA, MD
            }
            let mut c = lower.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the original game"]
    fn every_scenario_loads() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let all = scenarios(&install);
        assert_eq!(all.iter().filter(|s| s.0 != "Santa").count(), 16, "{all:?}");
        for (folder, name) in &all {
            let w = World::load_scenario(&install, folder).unwrap_or_else(|e| panic!("{folder}: {e:#}"));
            let g = crate::game::Game::new(w);
            eprintln!(
                "{folder:<15} {name:<20} {} cities, {} industries, {} goods, {} engines, {} events, start {}/{}",
                g.world.cities.len(),
                g.world.industries.len(),
                g.world.goods.len(),
                g.world.engines.len(),
                g.world.events.len(),
                g.calendar.month,
                g.calendar.year
            );
            assert!(!g.world.cities.is_empty() && !g.world.engines.is_empty() && !g.world.goods.is_empty(), "{folder}");
        }
    }

    #[test]
    #[ignore = "needs the Mac game"]
    fn old_random_holiday_saves_keep_their_city_sites() {
        let install = install_dir();
        if !crate::locate::mac_version(&install) {
            return;
        }
        let old: Layout = serde_json::from_str(
            r#"{"seed":1830,"land":false,"cities":true,"exact":true,"apart":true,"last_try":true,"manhattan":true,"regional":true}"#,
        )
        .unwrap();
        assert!(!old.inherit_city_types);
        let extended = Layout { regional: false, manhattan: false, ..old };
        for (layout, expected) in
            [(old, [-716.8, -460.8]), (extended, [-460.8, -768.0]), (Layout { cities: true, ..Layout::default() }, [-460.8, -768.0])]
        {
            let w = World::load_layout(&install, "Santa", layout).unwrap();
            let city = w.cities.iter().find(|c| c.tag == "TAG_SANTA_NAME_JULEMANDEN").unwrap();
            assert!((city.pos[0] - expected[0]).abs() < 0.01 && (city.pos[1] - expected[1]).abs() < 0.01, "{:?}", city.pos);
        }
    }

    #[test]
    #[ignore = "needs the Mac game"]
    fn holiday_scenario_uses_its_own_lists() {
        let install = install_dir();
        if !crate::locate::mac_version(&install) {
            return;
        }
        assert!(scenarios(&install).iter().any(|(id, name)| id == "Santa" && name == "A Tycoon's Tale"));
        let w = World::load_scenario(&install, "Santa").unwrap();
        let workshop = w.cities.iter().position(|c| c.name == "Santa's Workshop").unwrap();
        assert_eq!(w.cities[workshop].level, 3);
        let producers = crate::producers::producers(&w);
        for name in ["Wooden Horses", "Dolls"] {
            let good = w.goods.iter().position(|g| g.name == name).unwrap();
            assert!(producers[workshop].accepts(good), "{name}");
        }
        assert_eq!(w.cities.iter().filter(|c| c.start).count(), 7);
        assert!(!w.cities[workshop].start);
        assert!(w.goods.iter().any(|g| g.name == "Toy Soldiers"));
        assert!(w.goods.iter().any(|g| g.name == "Elves" && g.is_passenger()));
        assert!(w.goods.iter().any(|g| g.name == "Mail" && !g.is_passenger()));
        let cars = |name: &str| &w.goods.iter().find(|g| g.name == name).unwrap().pictures.cars;
        for i in 0..2 {
            assert_eq!(cars("Cookies")[i].1, cars("Coal")[i].1);
            assert_ne!(cars("Cookies")[i].0, cars("Coal")[i].0);
        }
        assert!(w.industry_types.iter().any(|i| i.kfm.eq_ignore_ascii_case("CookieFactory.kfm")));
        assert!(w.engines[..w.own_engines].iter().any(|e| e.title.contains("Holiday Special")));
        assert!(w.events.iter().any(|e| e.title == "ELF_WOOD_INCREASE" && !e.effects.is_empty()));
        assert!((0..w.goods.len()).all(|i| w.car_types.iter().any(|c| c.good == i)));
        let cities = ScenarioFiles::find(&install, "Santa").unwrap().cities.unwrap();
        let models = crate::cities::CityModels::load(&install, &cities).unwrap();
        assert!(models.models.iter().any(|m| m.nif.eq_ignore_ascii_case("SantaTree.nif")));
        let mut game = crate::game::Game::new(w);
        game.start_depot(0, workshop).unwrap();
        for _ in 0..1500 {
            game.step();
        }
        let (waiting, per_car) = game.people(0);
        assert!(waiting > 0 && per_car > 0);
        assert!(crate::files::map(&install).is_none());
    }

    #[test]
    fn grid_mapping_round_trips_and_centres() {
        let to_grid = |p: [f32; 2]| [p[0] / SPACING + 300.0, 300.0 - p[1] / SPACING];
        assert_eq!(to_grid([0.0, 0.0]), [300.0, 300.0]);
        let ny = smr_map::city_world_xy_single([299, 45], SPACING).unwrap();
        let g = to_grid(ny);
        assert!((g[0] - 419.2).abs() < 0.01 && (g[1] - 216.0).abs() < 0.01, "{g:?}");
        let back = [(g[0] - 300.0) * SPACING, (300.0 - g[1]) * SPACING];
        assert!((back[0] - ny[0]).abs() < 0.01 && (back[1] - ny[1]).abs() < 0.01);
    }

    #[test]
    fn names_are_readable() {
        assert_eq!(display_name("TAG_US_NORTHEAST_NAME_ATLANTIC_CITY"), "Atlantic City");
        assert_eq!(display_name("TAG_US_NORTHEAST_NAME_EASTON_PA"), "Easton PA");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn engines_have_their_announcement_names() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let w = World::load_us_east(&install).unwrap();
        let am = w.engines.iter().find(|e| e.name == "American").unwrap();
        assert_eq!(am.model_name(), "4-4-0 American");
        assert_eq!(am.manufacturer, "Campbell");
        assert!(w.cities.iter().any(|c| c.name == "Easton (PA)"), "as in Names_ENU.xml");
        let kinds: Vec<(&str, &str)> = w.engines.iter().map(|e| (e.name.as_str(), e.preferred_cargo())).collect();
        eprintln!("{kinds:?}");
        assert_eq!(w.engines.iter().find(|e| e.name == "Grasshopper").unwrap().preferred_cargo(), "Passenger");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn maps_have_their_own_currency() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let sign = |folder: &str| currency(&read_xml(&ScenarioFiles::find(&install, folder).unwrap().xml).unwrap().tree);
        let want = [
            ("France", "F"),
            ("Germany", "DM"),
            ("UK", "£"),
            ("US_East", "$"),
            ("Multiplayer_03", "DM"),
            ("Multiplayer_04", "F"),
            ("Multiplayer_07", "£"),
            ("Multiplayer_08", "$"),
        ];
        assert_eq!(want.map(|w| sign(w.0)), want.map(|w| w.1));
    }

    /// Coal is as heavy in France as in America, whatever its list begins with.
    #[test]
    #[ignore = "needs the original game"]
    fn a_carload_weighs_the_same_on_every_map() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        for folder in ["France", "UK", "Germany", "US_East"] {
            let w = World::load_scenario(&install, folder).unwrap();
            assert!(w.goods.iter().any(|g| g.name == "Passengers" && g.is_passenger()));
            assert!(w.goods.iter().any(|g| g.name == "Mail" && !g.is_passenger()));
            for (n, class) in [("Mail", 0), ("Passengers", 1), ("Food", 2), ("Wool", 2), ("Grain", 3), ("Nitrates", 3), ("Coal", 4)] {
                assert!(w.goods.iter().find(|g| g.name == n).is_none_or(|g| g.class == class), "{folder}: {n}");
            }
            assert!(w.goods.iter().any(|g| g.name == "Coal"), "{folder}");
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn the_games_maps_are_known_on_a_players_map() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let top = std::env::temp_dir().join(format!("smr-known-{}", std::process::id()));
        std::fs::create_dir_all(&top).unwrap();
        let own = top.join("RRT_Scenario_User_Here.xml");
        std::fs::write(&own, "<RRTScenario><szMapName>Here</szMapName></RRTScenario>").unwrap();
        let all = scenarios(&crate::files::Map::open(&install, &top, &own));
        std::fs::remove_dir_all(&top).unwrap();
        assert_eq!(all, scenarios(&install));
    }

    /// What mods add to the lists leaves the game's own maps with their goods and wagons.
    #[test]
    #[ignore = "needs the original game"]
    fn mods_take_no_wagon_away() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        for (folder, _) in scenarios(&install) {
            let load = || {
                let files = ScenarioFiles::find(&install, &folder).unwrap();
                let goods = load_goods(&install, files.goods.as_deref()).unwrap();
                let mut cars = load_car_types(&install, files.cars.as_deref().unwrap_or(Path::new("")), &goods).unwrap();
                cars.sort_by_key(|c| c.good);
                (goods.into_iter().map(|g| g.name).collect::<Vec<_>>(), cars)
            };
            let plain = load();
            let _modded = crate::files::Modded::game();
            assert_eq!(plain, load(), "{folder}");
            assert!((0..plain.0.len()).all(|g| plain.1.iter().any(|c| c.good == g)), "{folder}: a wagon for every good");
        }
    }

    /// Runs against the real install when present.
    #[test]
    #[ignore = "needs the original game"]
    fn us_east_loads_from_game_files() {
        let install = install_dir();
        if !install.exists() {
            eprintln!("game install not found, skipping");
            return;
        }
        let world = World::load_us_east(&install).unwrap();
        assert_eq!(world.cities.len(), 23);
        assert_eq!(world.heights.len(), GRID * GRID);
        // Engine transform: cities stand on dry land; port/river cities have water
        // within their footprint (~20 samples, about 1.3 km).
        let near_water = |name: &str, r: i32| {
            let c = world.cities.iter().find(|c| c.name == name).unwrap();
            let g = world.to_grid(c.pos);
            (-r..=r).any(|dy| {
                (-r..=r).any(|dx| {
                    let (x, y) = (g[0] as i32 + dx, g[1] as i32 + dy);
                    world.is_wet(x as usize, y as usize)
                })
            })
        };
        for c in &world.cities {
            assert!(!near_water(&c.name, 1), "{} placed in water", c.name);
        }
        for name in ["New York", "Philadelphia", "Wilmington", "Baltimore", "Washington", "Cape May"] {
            assert!(near_water(name, 20), "{name} should be near water");
        }
        assert!(!near_water("Wilkes-Barre", 40), "Wilkes-Barre is inland");
    }

    /// The UK names Robert Stephenson, who is not among the characters.
    #[test]
    #[ignore = "needs the original game"]
    fn a_rival_nobody_knows_is_the_first_of_the_table() {
        let w = World::load_scenario(&install_dir(), "UK").unwrap();
        let names: Vec<&str> = w.ai_characters.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(names, ["Isambard Brunel", "George Hudson", "George Stephenson", "Jim Hill"]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn mp_scenario_falls_back_to_all_characters_except_sidney_bruce() {
        let install = install_dir();
        if !install.exists() {
            return;
        }
        let mp = scenarios(&install).into_iter().find(|(f, _)| f.starts_with("MP"));
        let Some((folder, _)) = mp else { return };
        let w = World::load_scenario(&install, &folder).unwrap();
        assert!(!w.ai_characters.is_empty(), "{folder} must fall back to RRT_Characters.xml");
        assert!(!w.ai_characters.iter().any(|c| c.0 == "Sidney Bruce"), "Sidney Bruce excluded from AI pool");
    }
}

fn load_portraits(install: &Path) -> Vec<(String, String, String)> {
    let Ok(chars) = read_xml(&file(install, "Assets/XML/RRT_Characters.xml")) else { return Vec::new() };
    let mut all = Vec::new();
    chars.tree.descendants("Character", &mut all);
    let mut v: Vec<(String, String, String)> = all
        .iter()
        .filter_map(|c| {
            let file = |tag: &str| c.value(tag).map(|v| v.trim().to_string());
            Some((
                c.value("szName")?.to_string(),
                file("szAvatarExpressionsFilename")?,
                file("szAvatarBiddingFileName").unwrap_or_default(),
            ))
        })
        .collect();
    v.sort_by_key(|c| c.0 != "Sidney Bruce");
    v
}

/// `<AICharacters>` of the scenario with `szLastName` and `iRobberSkill` from
/// RRT_Characters.xml, or else, and without a scenario, all but the human's. A name that is
/// not there stands for the first of the table: Robert Stephenson of the UK is Jim Hill.
fn load_ai_characters(install: &Path, scenario: Option<&smr_data::XmlElement>) -> Vec<(String, String, u32)> {
    let Ok(chars) = read_xml(&file(install, "Assets/XML/RRT_Characters.xml")) else { return Vec::new() };
    let mut all = Vec::new();
    chars.tree.descendants("Character", &mut all);
    let called: Vec<&str> = all.iter().filter_map(|c| c.value("szName")).collect();
    let table = crate::tables::order(&called);
    let list = scenario.and_then(|s| s.child("AICharacters")).into_iter().flat_map(|l| &l.children);
    let list = list.map(|c| c.text.trim()).filter(|t| !t.is_empty());
    let mut names: Vec<&str> = list.filter_map(|n| called.iter().copied().find(|c| *c == n).or(table.first().copied())).collect();
    if names.is_empty() {
        names = table.into_iter().filter(|n| *n != "Sidney Bruce").collect();
    }
    names
        .iter()
        .filter_map(|n| {
            let c = all.iter().find(|c| c.value("szName") == Some(n))?;
            let last = c.value("szLastName").unwrap_or(n).to_string();
            let robber = c.value("iRobberSkill").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
            Some((n.to_string(), last, robber))
        })
        .collect()
}

/// RRT_Quayle.xml retirement ranks.
fn load_ranks(path: &Path) -> Vec<(String, i64)> {
    let Ok(x) = read_xml(path) else { return Vec::new() };
    x.tree.named("Rank").filter_map(|r| Some((r.value("szName")?.to_string(), r.value("iMinScore")?.trim().parse().ok()?))).collect()
}

/// RRT_Quayle.xml rank pictures.
fn load_rank_images(path: &Path) -> Vec<(String, String)> {
    let Ok(x) = read_xml(path) else { return Vec::new() };
    x.tree.named("Rank").filter_map(|r| Some((r.value("szName")?.to_string(), r.value("szImage")?.trim().to_string()))).collect()
}

/// A difficulty level (RRT_Difficulty.xml): 0 Train Table,
/// 1 Investor, 2 Financier, 3 Mogul, 4 Tycoon, 5 Insane.
#[derive(Clone, Debug, PartialEq)]
pub struct Difficulty {
    pub name: String,
    pub track_cost: f32,
    pub train_maint: f32,
    pub train_cost: f32,
    pub delivery_earn: f32,
    pub starting_cash: i64,
    pub starting_stock: u32,
    pub train_table: bool,
    pub simple_economy: bool,
    /// AI start pause and wait between missions, seconds at 1× (fMin/MaxStartTime,
    /// fMin/MaxWaitInterval).
    pub start_time: (f32, f32),
    pub wait_interval: (f32, f32),
}

impl Difficulty {
    /// Investor, the values the game used before levels were read.
    pub fn investor() -> Self {
        Self {
            name: "Investor".into(),
            track_cost: 1.0,
            train_maint: 1.0,
            train_cost: 1.0,
            delivery_earn: 1.0,
            starting_cash: 500_000,
            starting_stock: 4,
            train_table: false,
            simple_economy: true,
            start_time: (60.0, 120.0),
            wait_interval: (20.0, 90.0),
        }
    }
}

pub fn load_difficulties(install: &Path) -> Vec<Difficulty> {
    let Ok(x) = read_xml(&file(install, "Assets/XML/RRT_Difficulty.xml")) else { return Vec::new() };
    x.tree
        .named("Level")
        .filter_map(|l| {
            let f = |k: &str| l.value(k).and_then(|v| v.trim().parse::<f32>().ok());
            let b = |k: &str| l.value(k).is_some_and(|v| v.trim() == "1");
            Some(Difficulty {
                name: l.value("szName")?.to_string(),
                track_cost: f("fTrackCostModifier")?,
                train_maint: f("fTrainMaintModifier")?,
                train_cost: f("fTrainCostModifier")?,
                delivery_earn: f("fDeliveryEarnModifier")?,
                starting_cash: l.value("iStartingCash")?.trim().parse().ok()?,
                starting_stock: l.value("iStartingStock")?.trim().parse().ok()?,
                train_table: b("bTrainTableMode"),
                simple_economy: b("bSimpleEconomy"),
                start_time: (f("fMinStartTime")?, f("fMaxStartTime")?),
                wait_interval: (f("fMinWaitInterval")?, f("fMaxWaitInterval")?),
            })
        })
        .collect()
}

/// Where the scenarios' folders are.
pub const SCENARIOS: &str = "Assets/XML/_SCENARIOS_";

/// A scenario's folder and the XML files its scenario file names (`*XMLFile`), each
/// looked up in the folder, then `Assets/XML`, then the other scenario folders (the
/// multiplayer maps borrow US_East's files).
#[derive(Clone, Debug, Default)]
pub struct ScenarioFiles {
    pub folder: String,
    pub xml: PathBuf,
    pub map: Option<PathBuf>,
    pub cities: Option<PathBuf>,
    pub industries: Option<PathBuf>,
    pub depots: Option<PathBuf>,
    pub goods: Option<PathBuf>,
    pub trains: Option<PathBuf>,
    pub cars: Option<PathBuf>,
    pub events: Option<PathBuf>,
    pub bridges: Option<PathBuf>,
    pub tunnels: Option<PathBuf>,
    pub decorations: Option<PathBuf>,
    pub quayle: Option<PathBuf>,
    pub eras: Option<PathBuf>,
    /// What the player reads for the tags of a player's map.
    pub names: Option<PathBuf>,
    /// All of them by the tag that names them.
    lists: Vec<(String, PathBuf)>,
}

/// A folder of a scenario.
fn scenario_folder(install: &Path, folder: &str) -> Folder {
    Folder::new(install, &format!("{SCENARIOS}/{folder}"))
}

/// The file in it that describes the scenario; that of a player's map when `install` stands for one.
pub fn scenario_file(install: &Path, folder: &str) -> Result<PathBuf> {
    if let Some(map) = crate::files::map(install) {
        return Ok(map.scenario.clone());
    }
    let it = |p: &PathBuf| {
        p.file_name().and_then(|n| n.to_str()).map(str::to_lowercase).is_some_and(|n| n.starts_with("rrt_scenario") && n.ends_with(".xml"))
    };
    scenario_folder(install, folder).list().into_iter().find(it).with_context(|| format!("{folder}: no RRT_Scenario*.xml"))
}

impl ScenarioFiles {
    /// `install` may be a player's map, whose own scenario it is then.
    pub fn find(install: &Path, folder: &str) -> Result<Self> {
        let map = crate::files::map(install);
        let xml = scenario_file(install, folder)?;
        let tree = read_xml(&xml)?.tree;
        let dir = scenario_folder(install, folder);
        // (asked for once, and only when a file is in neither of the other places)
        let others = LazyCell::new(|| -> Vec<Folder> {
            Folder::new(install, SCENARIOS).list().iter().filter_map(|d| Some(scenario_folder(install, d.file_name()?.to_str()?))).collect()
        });
        let there = |p: PathBuf| p.is_file().then_some(p);
        let resolve = |tag: &str| -> Option<PathBuf> {
            let name = tree.value(tag).filter(|s| !s.is_empty())?;
            there(dir.join(name))
                .or_else(|| there(file(install, &format!("Assets/XML/{name}"))))
                .or_else(|| others.iter().find_map(|d| there(d.join(name))))
        };
        let lists: Vec<(String, PathBuf)> = tree
            .children
            .iter()
            .filter(|c| c.name.ends_with("XMLFile"))
            .filter_map(|c| Some((c.name.clone(), resolve(&c.name)?)))
            .collect();
        let listed = |tag: &str| lists.iter().find(|l| l.0 == tag).map(|l| l.1.clone());
        // the map editor calls the files of a map after it
        let short = xml.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
        let short = ["RRT_Scenario_User_", "RRT_Scenario_"].iter().find_map(|p| short.strip_prefix(p)).unwrap_or(short);
        let own = |name: String| map.as_ref().and_then(|m| m.file(&name)).map(Path::to_path_buf);
        let any_map =
            || map.as_ref()?.files().filter(|(n, _)| n.starts_with("map_") && n.ends_with(".tga")).map(|(_, p)| p.to_path_buf()).min();
        Ok(Self {
            folder: folder.to_string(),
            map: resolve("szMapFileName").or_else(|| own(format!("map_{short}.tga"))).or_else(any_map),
            names: listed("NamesXMLFile").or_else(|| own(format!("RRT_Names_{short}.xml"))),
            cities: listed("CityXMLFile"),
            industries: listed("IndustriesXMLFile"),
            depots: listed("DepotsXMLFile"),
            goods: listed("GoodsXMLFile"),
            trains: listed("TrainsXMLFile"),
            cars: listed("TrainCarsXMLFile"),
            events: listed("EventsXMLFile"),
            bridges: listed("BridgeXMLFile"),
            tunnels: listed("TunnelXMLFile"),
            decorations: listed("DecorationsXMLFile"),
            quayle: listed("QuayleXMLFile"),
            eras: listed("EraXMLFile"),
            lists,
            xml,
        })
    }

    /// The file one of the scenario's `*XMLFile` tags names, if it is there.
    pub fn list(&self, tag: &str) -> Option<PathBuf> {
        self.lists.iter().find(|l| l.0 == tag).map(|l| l.1.clone())
    }

    /// The picture of the map the new game screen shows.
    pub fn thumbnail(&self) -> Option<PathBuf> {
        let stem = self.map.as_ref()?.file_stem()?.to_str()?.to_lowercase();
        let beside = |p: &Path| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(str::to_lowercase)
                .is_some_and(|n| n.ends_with("_thumbnail.dds") && n.starts_with(&stem))
        };
        std::fs::read_dir(self.map.as_ref()?.parent()?).ok()?.flatten().map(|e| e.path()).find(|p| beside(p))
    }
}

/// The Mac version has its folders in small letters; saved games and the menu know them like this.
fn as_known(folder: String) -> String {
    const KNOWN: [&str; 9] = ["France", "Germany", "Santa", "Tutorial", "UK", "US_East", "US_Midwest", "US_Northwest", "US_Southwest"];
    let several = (1..=8).map(|n| format!("Multiplayer_{n:02}"));
    KNOWN.iter().map(|k| k.to_string()).chain(several).find(|k| k.eq_ignore_ascii_case(&folder)).unwrap_or(folder)
}

/// Scenario folders of the game with a scenario file: (folder, map name), sorted by folder.
pub fn scenarios(install: &Path) -> Vec<(String, String)> {
    // (every folder of a player's map would answer with that map)
    let install = &crate::files::base(install);
    let mut out: Vec<(String, String)> = Folder::new(install, SCENARIOS)
        .list()
        .into_iter()
        .filter_map(|p| Some(p.file_name()?.to_str()?.to_string()))
        .filter_map(|f| {
            let name = read_xml(&scenario_file(install, &f).ok()?).ok()?.tree.value("szMapName")?.to_string();
            Some((as_known(f), name))
        })
        .collect();
    out.sort();
    out
}
