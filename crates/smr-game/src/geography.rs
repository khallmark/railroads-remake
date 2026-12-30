//! Fixed city locations on the shipped geographic maps. See docs/city-geography.md.
//! Sites use the unstretched 601-sample atlas, with north at row zero.

use crate::cities::Lcg;
use crate::world::{City, SPACING, World};

pub(super) struct Region {
    prefix: &'static str,
    // Tag suffix, original XML coordinates (a guard for edited scenarios), atlas site.
    moves: &'static [(&'static str, [i32; 2], [u16; 2])],
    // The first half are also present at 1.5×. Order is part of the save format.
    extra: &'static [(&'static str, [u16; 2])],
}

pub(super) fn region(folder: &str) -> Option<&'static Region> {
    match folder.to_ascii_lowercase().as_str() {
        "us_east" => Some(&US_EAST),
        "us_midwest" => Some(&US_MIDWEST),
        "us_northwest" => Some(&US_NORTHWEST),
        "us_southwest" => Some(&US_SOUTHWEST),
        "uk" => Some(&UK),
        "france" => Some(&FRANCE),
        "germany" => Some(&GERMANY),
        "multiplayer_01" => Some(&ISLANDS),
        "multiplayer_05" => Some(&FIERY_AXIS),
        "multiplayer_03" => Some(&MULTIPLAYER_03),
        "tutorial" => Some(&TUTORIAL),
        _ => None,
    }
}

impl Region {
    pub(super) fn has_regional_towns(&self) -> bool {
        !self.extra.is_empty()
    }

    pub(super) fn site(&self, tag: &str, start: [i32; 2]) -> Option<[u16; 2]> {
        let key = tag.strip_prefix(self.prefix)?;
        self.moves.iter().find(|&&(name, old, _)| key == name && start == old).map(|&(_, _, grid)| grid)
    }

    /// Tutorial factories have authored offsets from the old city centres.
    pub(super) fn factory_offset(&self, city: &City, scale: f32) -> Option<[f32; 2]> {
        let key = city.tag.strip_prefix(self.prefix)?;
        let &(_, start, grid) = self.moves.iter().find(|&&(name, _, _)| key == name)?;
        let old = smr_map::city_world_xy_single(start, SPACING).ok()?;
        let new = position(grid);
        (city.pos == new.map(|v| v * scale)).then(|| [new[0] - old[0], new[1] - old[1]])
    }

    // Like the original generator, vary the size and orientation by seed, but never
    // the identity or position. Append before stretching so all cities scale together.
    pub(super) fn populate(&self, world: &mut World, rng: &mut Lcg) {
        let count = ((world.cities.len() as f32) * (crate::bigmap::richness(world.layout.size) - 1.0)).round() as usize;
        for &(name, grid) in self.extra.iter().take(count) {
            let tag = format!("{}{}", self.prefix, name.replace(' ', "_").to_uppercase());
            if world.cities.iter().any(|c| c.tag.eq_ignore_ascii_case(&tag) || c.name.eq_ignore_ascii_case(name)) {
                continue;
            }
            let pos = world.grid_to_world(grid.map(f32::from));
            let level = match rng.pick(10) {
                0 => 2,
                1..=3 => 1,
                _ => 0,
            };
            let turn = rng.pick(8) as f32 * std::f32::consts::FRAC_PI_4;
            world.cities.push(City {
                name: name.into(),
                tag,
                level,
                first_level: level,
                pos,
                landmark: None,
                start: false,
                turn,
                songs: Vec::new(),
            });
        }
    }
}

pub(super) fn position([col, row]: [u16; 2]) -> [f32; 2] {
    [(f32::from(col) - 300.0) * SPACING, (300.0 - f32::from(row)) * SPACING]
}

// These two fictional sites fall below the filtered shoreline at some sizes.
// Move them inland on the same landmass, keeping the normal extra-town generator.
const ISLANDS: Region = Region { prefix: "TAG_MP01_NAME_", moves: &[("ALEXIA", [385, -62], [472, 132])], extra: &[] };
const FIERY_AXIS: Region = Region { prefix: "TAG_MP_05_NAME_", moves: &[("DANEKER", [261, 347], [385, 451])], extra: &[] };

const US_EAST: Region = Region {
    prefix: "TAG_US_NORTHEAST_NAME_",
    moves: &[
        ("NEW_YORK", [299, 45], [448, 156]),
        ("BALTIMORE", [20, 254], [190, 399]),
        ("HARRISBURG", [13, 118], [149, 257]),
        ("TRENTON", [236, 119], [367, 266]),
        ("DOVER", [136, 264], [298, 425]),
        ("FREDERICK", [-34, 213], [105, 381]),
        ("LANCASTER", [70, 150], [192, 304]),
        ("ALLENTOWN", [139, 88], [288, 202]),
        ("VINELAND", [270, 210], [375, 384]),
        ("ATLANTIC_CITY", [310, 230], [436, 393]),
        ("YORK", [40, 170], [154, 314]),
        ("READING", [114, 121], [257, 252]),
        ("ABERDEEN", [77, 220], [180, 370]),
        ("EASTON_PA", [170, 70], [321, 185]),
        ("SCRANTON", [130, 30], [258, 118]),
        ("WILLIAMSPORT", [4, 36], [121, 144]),
        ("WILKES_BARRE", [69, 46], [230, 153]),
        ("NEWARK", [280, 110], [412, 177]),
        ("EASTON_MD", [40, 320], [241, 483]),
        ("CAPE_MAY", [210, 270], [399, 462]),
    ],
    extra: &[
        ("New Brunswick", [388, 212]),
        ("Paterson", [413, 152]),
        ("Hazleton", [229, 196]),
        ("Pottsville", [208, 210]),
        ("Gettysburg", [118, 344]),
        ("Lebanon", [187, 255]),
        ("West Chester", [279, 303]),
        ("Chestertown", [233, 417]),
        ("Annapolis", [185, 423]),
        ("Port Jervis", [340, 129]),
        ("Toms River", [444, 292]),
        ("Bloomsburg", [193, 160]),
        ("Carlisle", [103, 275]),
        ("Doylestown", [313, 245]),
        ("Long Branch", [446, 260]),
        ("Milford", [306, 456]),
        ("Bel Air", [151, 359]),
        ("Georgetown", [318, 491]),
        ("Sunbury", [147, 227]),
        ("Hagerstown", [104, 360]),
        ("Monticello", [338, 110]),
        ("Lewistown", [110, 223]),
        ("Poughkeepsie", [450, 107]),
    ],
};
const US_MIDWEST: Region = Region {
    prefix: "TAG_US_MIDWEST_NAME_",
    moves: &[
        ("BATTLE_CREEK", [100, 110], [256, 245]),
        ("CHARLESTON", [240, 290], [372, 425]),
        ("CHICAGO", [-18, 96], [159, 253]),
        ("COLUMBUS", [210, 210], [324, 350]),
        ("DETROIT", [170, 90], [315, 248]),
        ("INDIANAPOLIS", [32, 234], [228, 364]),
        ("LEXINGTON", [156, 349], [276, 449]),
        ("LOUISVILLE", [96, 320], [247, 452]),
        ("PITTSBURGH", [300, 180], [427, 324]),
        ("TORONTO", [270, 10], [421, 162]),
    ],
    extra: &[
        ("Milwaukee", [158, 211]),
        ("Grand Rapids", [236, 215]),
        ("Lansing", [283, 220]),
        ("South Bend", [215, 274]),
        ("Toledo", [313, 283]),
        ("Erie", [427, 255]),
        ("Buffalo", [462, 224]),
        ("London", [382, 210]),
        ("Dayton", [285, 355]),
        ("Terre Haute", [176, 381]),
        ("Peoria", [116, 320]),
        ("Akron", [371, 313]),
        ("Huntington", [341, 426]),
        ("Flint", [307, 216]),
        ("Traverse City", [243, 126]),
        ("Youngstown", [400, 298]),
        ("Rockford", [134, 248]),
    ],
};
const US_NORTHWEST: Region = Region {
    prefix: "TAG_US_NORTHWEST_NAME_",
    moves: &[
        ("SEATTLE", [90, 60], [255, 228]),
        ("VANCOUVER", [131, -17], [225, 161]),
        ("PORTLAND", [80, 200], [237, 332]),
        ("BOISE", [305, 239], [431, 398]),
        ("OLYMPIA", [57, 132], [223, 268]),
        ("SALEM", [90, 270], [227, 364]),
        ("BEND", [170, 320], [275, 399]),
        ("LEWISTON", [314, 136], [411, 289]),
        ("MISSOULA", [353, 29], [481, 272]),
        ("SPOKANE", [274, -11], [389, 217]),
        ("FOSSIL", [178, 253], [312, 355]),
    ],
    extra: &[
        ("Victoria", [202, 198]),
        ("Bellingham", [249, 189]),
        ("Yakima", [301, 290]),
        ("Pasco", [319, 299]),
        ("Walla Walla", [371, 302]),
        ("Eugene", [226, 402]),
        ("The Dalles", [286, 334]),
        ("Baker City", [374, 369]),
        ("Kalispell", [479, 207]),
        ("Wenatchee", [293, 231]),
        ("Kelowna", [335, 124]),
        ("Burns", [346, 422]),
        ("Astoria", [208, 317]),
    ],
};
const US_SOUTHWEST: Region = Region {
    prefix: "TAG_US_SOUTHWEST_NAME_",
    moves: &[
        ("LAS_VEGAS", [160, 40], [300, 202]),
        ("LOS_ANGELES", [0, 220], [157, 346]),
        ("SAN_DIEGO", [42, 311], [200, 423]),
        ("FLAGSTAFF", [353, 131], [443, 273]),
        ("YUMA", [140, 321], [284, 431]),
        ("BLYTHE", [100, 220], [247, 368]),
        ("BULLHEAD_CITY", [127, 109], [317, 269]),
        ("TEHACHAPI", [0, 150], [147, 282]),
        ("ELOY", [300, 350], [431, 425]),
        ("BARSTOW", [60, 150], [207, 303]),
        ("BISHOP", [0, 60], [159, 156]),
    ],
    extra: &[
        ("Bakersfield", [113, 278]),
        ("San Bernardino", [193, 351]),
        ("Palm Springs", [223, 367]),
        ("Prescott", [387, 335]),
        ("Tucson", [470, 476]),
        ("St. George", [369, 165]),
        ("Ridgecrest", [179, 247]),
        ("Kingman", [342, 282]),
        ("El Centro", [251, 419]),
        ("Tonopah", [202, 107]),
        ("Lake Havasu City", [291, 328]),
        ("Winslow", [485, 291]),
    ],
};
const UK: Region = Region {
    prefix: "TAG_UK_NAME_",
    moves: &[
        ("LONDON", [255, 158], [364, 307]),
        ("LIVERPOOL", [0, 10], [188, 193]),
        ("HASTINGS", [320, 220], [433, 373]),
        ("LLANDRINDOD_WELLS", [10, 120], [164, 271]),
        ("LINCOLN", [187, -49], [340, 164]),
        ("NORWICH", [320, -10], [464, 206]),
        ("IPSWICH", [320, 80], [454, 251]),
        ("BRISTOL", [65, 235], [228, 367]),
    ],
    extra: &[
        ("Leeds", [281, 131]),
        ("Sheffield", [273, 179]),
        ("Leicester", [310, 229]),
        ("Cambridge", [394, 259]),
        ("Oxford", [304, 316]),
        ("Swindon", [266, 341]),
        ("Exeter", [178, 438]),
        ("Plymouth", [117, 459]),
        ("Brighton", [382, 387]),
        ("Canterbury", [463, 339]),
        ("Shrewsbury", [203, 259]),
        ("Swansea", [127, 354]),
        ("Stoke-on-Trent", [236, 209]),
        ("York", [298, 108]),
        ("Hull", [364, 131]),
        ("Doncaster", [314, 157]),
        ("Worcester", [248, 275]),
        ("Hereford", [205, 306]),
        ("Coventry", [294, 257]),
        ("Reading", [333, 345]),
        ("Northampton", [332, 266]),
    ],
};
const FRANCE: Region = Region {
    prefix: "TAG_FRANCE_NAME_",
    moves: &[
        ("BREST", [30, 10], [193, 188]),
        ("PARIS", [240, 0], [344, 173]),
        ("NANTES", [108, 95], [254, 246]),
        ("LYON", [263, 138], [408, 284]),
        ("ORLEANS", [200, 51], [330, 205]),
        ("SAN_SEBASTIAN", [50, 220], [229, 365]),
    ],
    extra: &[
        ("Rennes", [240, 198]),
        ("Lille", [354, 111]),
        ("Reims", [392, 152]),
        ("Tours", [303, 218]),
        ("Poitiers", [291, 255]),
        ("Limoges", [317, 285]),
        ("Clermont-Ferrand", [365, 283]),
        ("Grenoble", [447, 305]),
        ("Montpellier", [370, 340]),
        ("Pau", [277, 353]),
        ("Bilbao", [207, 370]),
        ("Valladolid", [157, 416]),
        ("Rouen", [325, 167]),
        ("Angers", [266, 225]),
        ("Perpignan", [350, 361]),
        ("Amiens", [345, 138]),
        ("Bourges", [349, 240]),
        ("La Rochelle", [265, 270]),
    ],
};
const GERMANY: Region = Region {
    prefix: "TAG_GERMANY_NAME_",
    moves: &[
        ("HAMBURG", [100, -4], [260, 160]),
        ("MUNICH", [170, 200], [311, 357]),
        ("DRESDEN", [260, 83], [379, 234]),
        ("NUREMBERG", [193, 151], [299, 294]),
        ("VIENNA", [320, 270], [445, 371]),
        ("LUXEMBOURG", [-65, 171], [150, 307]),
        ("SZCZECIN", [316, -11], [412, 156]),
        ("POZAN", [393, 43], [466, 192]),
        ("BOZEN", [143, 340], [289, 431]),
        ("TURIN", [10, 401], [197, 480]),
        ("ROTTERDAM", [-42, 34], [109, 226]),
    ],
    extra: &[
        ("Hanover", [247, 202]),
        ("Dortmund", [191, 228]),
        ("Kassel", [248, 234]),
        ("Erfurt", [298, 249]),
        ("Magdeburg", [307, 200]),
        ("Stuttgart", [247, 337]),
        ("Salzburg", [347, 378]),
        ("Innsbruck", [315, 394]),
        ("Graz", [423, 402]),
        ("Zürich", [229, 385]),
        ("Milan", [260, 467]),
        ("Brno", [447, 311]),
        ("Wrocław", [468, 245]),
        ("Kiel", [277, 116]),
        ("Lübeck", [288, 150]),
        ("Mannheim", [215, 313]),
        ("Freiburg", [198, 368]),
        ("Regensburg", [330, 301]),
        ("Basel", [198, 386]),
        ("Verona", [293, 464]),
        ("Plzeň", [360, 289]),
        ("Arnhem", [149, 211]),
        ("Antwerp", [107, 246]),
    ],
};
const MULTIPLAYER_03: Region = Region {
    prefix: "TAG_MP_03_NAME_",
    moves: &[
        ("ARAD", [37, -40], [200, 170]),
        ("BELGRADE", [-20, 64], [138, 308]),
        ("BURGAS", [283, 181], [394, 324]),
        ("CHISINAU", [245, -92], [390, 133]),
        ("ISTANBUL", [320, 270], [427, 388]),
        ("PRISTINA", [3, 137], [167, 353]),
        ("SKOPJE", [39, 181], [209, 369]),
        ("SOFIA", [112, 143], [263, 348]),
        ("SZEGED", [-17, -77], [169, 161]),
        ("TITOGRAD", [-65, 171], [130, 349]),
    ],
    extra: &[
        ("Timișoara", [189, 200]),
        ("Brașov", [325, 202]),
        ("Cluj-Napoca", [271, 151]),
        ("Iași", [359, 146]),
        ("Craiova", [257, 271]),
        ("Varna", [401, 293]),
        ("Ruse", [344, 328]),
        ("Plovdiv", [307, 360]),
        ("Pleven", [286, 329]),
        ("Niš", [214, 321]),
        ("Novi Sad", [130, 259]),
        ("Sarajevo", [114, 303]),
        ("Larissa", [234, 462]),
        ("Kavala", [309, 401]),
        ("Alexandroupoli", [329, 397]),
        ("Çanakkale", [371, 422]),
        ("İzmit", [478, 415]),
        ("Oradea", [209, 138]),
        ("Bistrita", [285, 125]),
        ("Ploiești", [344, 247]),
        ("Ohrid", [176, 417]),
    ],
};
const TUTORIAL: Region = Region {
    prefix: "TAG_US_NORTHEAST_NAME_",
    moves: US_EAST.moves,
    extra: &[("Annapolis", [185, 423]), ("Bel Air", [151, 359]), ("Chestertown", [233, 417]), ("Hagerstown", [104, 360])],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bigmap, landscape::Layout, world};
    use std::collections::HashSet;

    #[test]
    fn regional_tables_are_unambiguous_and_within_play() {
        for r in
            [&ISLANDS, &FIERY_AXIS, &US_EAST, &US_MIDWEST, &US_NORTHWEST, &US_SOUTHWEST, &UK, &FRANCE, &GERMANY, &MULTIPLAYER_03, &TUTORIAL]
        {
            let mut names = HashSet::new();
            let mut sites = HashSet::new();
            for (name, grid) in r.moves.iter().map(|&(key, _, p)| (key, p)).chain(r.extra.iter().copied()) {
                assert!(names.insert(name.to_uppercase()) && sites.insert(grid), "{name}");
                assert!(grid.iter().all(|v| (90..=510).contains(v)), "{name}");
            }
        }
        assert_eq!(US_EAST.site("TAG_US_NORTHEAST_NAME_NEW_YORK", [299, 45]), Some([448, 156]));
        assert_eq!(US_EAST.site("TAG_US_NORTHEAST_NAME_NEW_YORK", [300, 45]), None);
        assert!(region("Multiplayer_02").is_none() && region("My Map").is_none());
    }

    #[test]
    fn older_layouts_keep_their_generator() {
        let mut v = serde_json::to_value(Layout::default().with_enhanced_sites("US_East", true)).unwrap();
        assert!(serde_json::from_value::<Layout>(v.clone()).unwrap().regional);
        v.as_object_mut().unwrap().remove("regional");
        let previous: Layout = serde_json::from_value(v).unwrap();
        assert!(!previous.regional && previous.manhattan);
        assert!(!Layout::old().regional);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn default_sites_match_the_authored_coordinates() {
        let install = world::install_dir();
        for (folder, _) in world::scenarios(&install) {
            let w = World::load_layout(&install, &folder, Layout::default()).unwrap();
            let xml = world::read_xml(w.files.cities.as_ref().unwrap()).unwrap();
            let mut checked = 0;
            for node in xml.tree.named("City") {
                let tag = node.value("szName").unwrap();
                let xy = ["StartX", "StartY"].map(|axis| node.number::<i32>(axis).unwrap().unwrap());
                let pos = smr_map::city_world_xy_single(xy, SPACING).unwrap();
                let id = world::city_tagged(&w.cities, tag).unwrap();
                assert_eq!(w.cities[id].pos, pos, "{folder} {tag}");
                checked += 1;
            }
            assert_eq!(checked, w.cities.len(), "{folder}");
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn installed_scenarios_keep_their_sites_at_every_size() {
        let install = world::install_dir();
        let mut regions = 0;
        let mut failures = Vec::new();
        for (folder, _) in world::scenarios(&install) {
            let r = region(&folder);
            let regional = r.is_some_and(Region::has_regional_towns);
            regions += usize::from(regional);
            let mut fixed = Vec::new();
            for size in 0..bigmap::SIZES {
                // Include the enhanced Tutorial from earlier saves, even though new tutorials are always original.
                let base = Layout { size, seed: 1830 + u32::from(size), ..Layout::default() };
                let layout = if folder == "Tutorial" {
                    Layout { regional: true, manhattan: true, ..base }
                } else {
                    base.with_enhanced_sites(&folder, true)
                };
                let w = World::load_layout(&install, &folder, layout).unwrap();
                let k = w.spread();
                let edge = w.grid_to_world([0., 0.])[1];
                assert_eq!(w.scenery_visibility([w.map_half(), -w.map_half()]), 1.);
                for side in [-edge, edge] {
                    assert_eq!(w.scenery_visibility([side, 0.]), 0.);
                    assert_eq!(w.scenery_visibility([0., side]), 0.);
                    let midway = w.scenery_visibility([side * 0.9, 0.]);
                    assert!(midway > 0. && midway < 1.);
                }
                let count = w.cities.len();
                eprintln!("{folder} {size} {count}");
                if let Some(region) = r {
                    if regional {
                        assert_eq!(count, (region.extra.len() as f32 * bigmap::richness(size)).round() as usize, "{folder}");
                    }
                    for &(key, _, grid) in region.moves {
                        let tag = format!("{}{key}", region.prefix);
                        if folder == "Tutorial" && !w.cities.iter().any(|c| c.tag == tag) {
                            continue;
                        }
                        let id = world::city_tagged(&w.cities, &tag).unwrap_or_else(|| panic!("{tag}"));
                        assert_eq!(w.cities[id].pos, position(grid).map(|v| v * k), "{tag}");
                    }
                }
                for (i, c) in w.cities.iter().enumerate() {
                    if i < fixed.len() {
                        let (tag, p): &(String, [f32; 2]) = &fixed[i];
                        assert_eq!(&c.tag, tag);
                        assert_eq!(c.pos, p.map(|v| v * k), "{tag}");
                    } else if size == 0 || regional {
                        fixed.push((c.tag.clone(), c.pos.map(|v| v / k)));
                    }
                    if w.in_water(c.pos)
                        || c.pos.iter().any(|v| v.abs() > w.map_half())
                        || w.cities[..i].iter().any(|a| a.tag == c.tag || a.pos == c.pos)
                    {
                        failures.push(format!("{folder} {size} {} {:?}", c.name, w.to_grid(c.pos)));
                    }
                }
                if folder == "Tutorial" {
                    for factory in &w.industries {
                        if let Some(id) = factory.city {
                            let p = w.cities[id].pos;
                            assert!((factory.pos[0] - p[0]).hypot(factory.pos[1] - p[1]) < 650.0 * k, "{}", w.cities[id].name);
                        }
                    }
                }
            }
        }
        assert_eq!(regions, 9);
        assert!(failures.is_empty(), "{failures:?}");
    }
}
