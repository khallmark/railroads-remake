//! Producers: cities and industries with their recipes and stocks.

use crate::economy::{Market, production_multiplier};
use crate::world::{RecipeDef, World};

/// One recipe with its stocks (record 0x14 B).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Recipe {
    /// Indices into `World::goods`.
    pub input: Option<usize>,
    pub output: Option<usize>,
    pub ratio: f32,
    pub max: f32,
    pub stock_in: f32,
    pub stock_out: f32,
    /// Loads a year worked up lately, over some year (ours, for `worth.rs`).
    #[serde(default)]
    pub worked: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Owner {
    City(usize),
    Industry(usize),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Producer {
    pub owner: Owner,
    pub name: String,
    pub level: u32,
    pub in_city: bool,
    /// World XYZ (delivery distance target).
    pub pos: [f32; 3],
    pub recipes: Vec<Recipe>,
    /// Growth score.
    pub growth: f32,
    /// Player who owns this industry (`+8` owner, −1 = none).
    pub holder: Option<usize>,
    /// Delivery credit this year, last year and in total.
    pub share: [i64; 3],
    /// Purchase price.
    pub price: i64,
    /// What a city took before it shrank: the rivals still count on it when they pick a run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub took: Vec<usize>,
}

impl Producer {
    /// Yearly revenue of its owner: the part of last year still ahead in this one
    /// (`month` 1…12, cut to whole dollars) and this year so far.
    pub fn yearly(&self, month: u32) -> i64 {
        (self.share[1] as f32 * (12 - month.min(12)) as f32 * (1.0 / 12.0)) as i64 + self.share[0]
    }

    /// "Est. Years Until Profit".
    pub fn years_to_profit(&self, month: u32) -> String {
        let profit = self.share[2] - self.price;
        match self.yearly(month) {
            _ if profit >= 1 => "Profitable".into(),
            0 => "Never!".into(),
            y => (profit / y).abs().to_string(),
        }
    }
}

/// World ticks over which `Recipe::worked` forgets.
const WORKED: f32 = 192.0;

/// Result of a growth score change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Growth {
    None,
    Grew,
    Shrank,
}

pub fn recipe(world: &World, def: &RecipeDef, max: f32) -> Option<Recipe> {
    let good = |n: &Option<String>| -> Option<Option<usize>> {
        match n {
            None => Some(None),
            Some(n) => world.goods.iter().position(|g| &g.name == n).filter(|&g| world.good_available(g)).map(Some),
        }
    };
    // goods missing from the scenario (Ore, Gold, ...) drop the recipe
    let (input, output) = (good(&def.input)?, good(&def.output)?);
    if input.is_none() && output.is_none() {
        return None;
    }
    Some(Recipe { input, output, ratio: def.ratio, max, stock_in: 0.0, stock_out: 0.0, worked: 0.0 })
}

/// All producers: cities first (index = city index), then industries
/// (index = cities.len + industry index). Each starts with a quarter of its storage full of what
/// it makes out of nothing (before the lots are pressed into the ground).
pub fn producers(world: &World) -> Vec<Producer> {
    let mut out = Vec::new();
    for (i, c) in world.cities.iter().enumerate() {
        let recipes = world.city_type(c.level).into_iter().flat_map(|t| &t.recipes).filter_map(|d| recipe(world, d, d.max)).collect();
        let pos = [c.pos[0], c.pos[1], world.surface_at(c.pos).0];
        out.push(Producer::new(Owner::City(i), c.name.clone(), c.level, false, pos, recipes));
    }
    for i in 0..world.industries.len() {
        out.push(industry_producer(world, i));
    }
    for r in out.iter_mut().flat_map(|p| &mut p.recipes).filter(|r| r.input.is_none()) {
        r.stock_out = 0.25 * r.max;
    }
    out
}

fn nearest_city(world: &World, p: [f32; 2]) -> String {
    let d = |c: &crate::world::City| (c.pos[0] - p[0]).hypot(c.pos[1] - p[1]);
    world.cities.iter().min_by(|a, b| d(a).total_cmp(&d(b))).map(|c| c.name.clone()).unwrap_or_default()
}

/// What industry `i` is called: in a city like its kind, outside by a name of its own with the
/// nearest city's.
pub fn industry_name(world: &World, i: usize) -> String {
    let ind = &world.industries[i];
    let t = &world.industry_types[ind.ty];
    match ind.city {
        Some(c) => format!("{} {}", world.cities[c].name, t.name),
        None => match t.names.get(ind.called as usize) {
            Some(n) => n.replace("@CITY", &nearest_city(world, ind.pos)),
            None => t.name.clone(),
        },
    }
}

/// Producer of industry `i`: MaxStorage 4·(L+1+InCity).
pub fn industry_producer(world: &World, i: usize) -> Producer {
    let ind = &world.industries[i];
    let t = &world.industry_types[ind.ty];
    let in_city = ind.city.is_some();
    let max = 4.0 * (ind.level + 1 + in_city as u32) as f32;
    let recipes = t.recipes.iter().filter_map(|d| recipe(world, d, max)).collect();
    let pos = [ind.pos[0], ind.pos[1], world.surface_at(ind.pos).0];
    Producer::new(Owner::Industry(i), industry_name(world, i), ind.level, in_city, pos, recipes)
}

/// Market capacity per good, worked out once for a new game: C = Σ 4·(L + 1 + InCity) over the
/// recipes that make it, recipes in a row with the same output counted once.
pub fn market_capacity(producers: &[Producer], goods: usize) -> Vec<f32> {
    let mut c = vec![0.0; goods];
    for p in producers {
        let mut last = None;
        for g in p.recipes.iter().filter_map(|r| r.output) {
            if last != Some(g) {
                c[g] += 4.0 * (p.level + 1 + p.in_city as u32) as f32;
            }
            last = Some(g);
        }
    }
    c
}

impl Producer {
    pub fn new(owner: Owner, name: String, level: u32, in_city: bool, pos: [f32; 3], recipes: Vec<Recipe>) -> Self {
        Self { owner, name, level, in_city, pos, recipes, growth: 0.0, holder: None, share: [0; 3], price: 0, took: Vec::new() }
    }

    /// Per world tick score drift `x = f·(−0.05)`, f = L/3·0.25.
    pub fn decay(&self) -> f32 {
        self.level as f32 * (1.0 / 3.0) * 0.25 * -0.05
    }

    /// Add `x` to the growth score. Cities: L 0 ignores
    /// x < 0; > 30(L+1)+10 grows (up to level `top`), < −10−30(L+1) shrinks. Industries: L 0 ignores x < 0, rural x·1.25; > 100L+50 grows from
    /// L 0/1, < −50−100L shrinks from L 1/2. The score resets at a threshold. Industry
    /// levels apply here (MaxStorage: rural 4(L+1), in-city +2, never lowered); city levels
    /// need the scenario recipes, so the caller applies them.
    pub fn add_growth(&mut self, x: f32, top: u32) -> Growth {
        if self.level == 0 && x < 0.0 {
            return Growth::None;
        }
        let city = matches!(self.owner, Owner::City(_));
        let x = if !city && !self.in_city { x * 1.25 } else { x };
        self.growth += x;
        let l = self.level as f32;
        let (up, down) = if city { (30.0 * (l + 1.0) + 10.0, -10.0 - 30.0 * (l + 1.0)) } else { (100.0 * l + 50.0, -50.0 - 100.0 * l) };
        if self.growth > up {
            self.growth = 0.0;
            if city && self.level < top {
                return Growth::Grew;
            }
            if !city && self.level < 2 {
                self.level += 1;
                for r in self.recipes.iter_mut().filter(|r| r.max > 0.0) {
                    r.max = if self.in_city { r.max + 2.0 } else { 4.0 * (self.level + 1) as f32 };
                }
                return Growth::Grew;
            }
        } else if self.growth < down && self.level > 0 {
            self.growth = 0.0;
            if city {
                return Growth::Shrank;
            }
            if self.level < 3 {
                self.level -= 1;
                return Growth::Shrank;
            }
        }
        Growth::None
    }

    /// One world tick of every recipe.
    pub fn tick(&mut self, years: u32, markets: &mut [Market]) {
        self.tick_by(production_multiplier(years), markets);
    }

    pub fn tick_by(&mut self, much: f32, markets: &mut [Market]) {
        let x = ((self.level as f32 * (1.0 / 3.0) * 0.25 + 0.2) * much) * 0.05;
        for r in &mut self.recipes {
            let mut out = match r.input {
                None => x * r.ratio,
                Some(_) => {
                    r.worked -= r.worked / WORKED;
                    if r.stock_in <= 0.0 {
                        continue;
                    }
                    let take = x.min(r.stock_in);
                    r.stock_in -= take;
                    r.worked += take * 192.0 / WORKED;
                    if r.output.is_none() {
                        continue; // city demand: consumption only
                    }
                    take * r.ratio
                }
            };
            let Some(g) = r.output else { continue };
            if out + r.stock_out > r.max {
                out = r.max - r.stock_out;
            }
            r.stock_out += out;
            markets[g].produced(out);
        }
    }

    pub fn makes(&self, good: usize) -> bool {
        self.recipes.iter().any(|r| r.output == Some(good))
    }

    pub fn accepts(&self, good: usize) -> bool {
        self.recipes.iter().any(|r| r.input == Some(good))
    }

    /// It takes `good`, or did before it shrank.
    pub fn took(&self, good: usize) -> bool {
        self.accepts(good) || self.took.contains(&good)
    }

    /// Waiting output of `good` (Σ over recipes).
    pub fn available(&self, good: usize) -> f32 {
        self.recipes.iter().filter(|r| r.output == Some(good)).map(|r| r.stock_out).sum()
    }

    /// Take up to `want` of `good` from the output stocks; returns the amount taken.
    pub fn take(&mut self, good: usize, want: f32) -> f32 {
        let mut taken = 0.0;
        for r in self.recipes.iter_mut().filter(|r| r.output == Some(good)) {
            let t = r.stock_out.min(want - taken);
            r.stock_out -= t;
            taken += t;
        }
        taken
    }

    /// Delivered goods go to the first recipe with that input, without a limit.
    pub fn receive(&mut self, good: usize, amount: f32) {
        if let Some(r) = self.recipes.iter_mut().find(|r| r.input == Some(good)) {
            r.stock_in += amount;
        }
    }
}

impl crate::game::Game {
    /// Restore eligible recipes and append newly placed sites. Existing indices,
    /// stocks, contracts and prices must survive an availability change.
    pub(crate) fn apply_supply(&mut self, ready: Vec<crate::industries::Industry>, new_goods: &[usize]) {
        let before = market_capacity(&self.producers, self.markets.len());
        if !new_goods.is_empty() {
            for (c, city) in self.world.cities.iter().enumerate() {
                let Some(kind) = self.world.city_type(city.level) else { continue };
                for r in kind.recipes.iter().filter_map(|d| recipe(&self.world, d, d.max)) {
                    if [r.input, r.output].into_iter().flatten().any(|g| new_goods.contains(&g)) {
                        self.producers[c].recipes.push(r);
                    }
                }
            }
            for i in 0..self.world.industries.len() {
                let p = &mut self.producers[self.world.cities.len() + i];
                for r in industry_producer(&self.world, i).recipes {
                    if [r.input, r.output].into_iter().flatten().any(|g| new_goods.contains(&g)) {
                        p.recipes.push(r);
                    }
                }
            }
        }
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

        let after = market_capacity(&self.producers, self.markets.len());
        for (g, m) in self.markets.iter_mut().enumerate() {
            if new_goods.contains(&g) {
                *m = crate::economy::Market::start(after[g]);
            } else {
                m.c += after[g] - before[g];
                m.b += after[g] - before[g];
            }
        }
        self.refresh_trade();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place in the water stands on its surface, by which the way to it is paid.
    #[test]
    #[ignore = "needs the original game"]
    fn places_in_the_water_stand_on_its_surface() {
        let w = World::load_scenario(&crate::world::install_dir(), "UK").unwrap();
        let above = producers(&w).iter().map(|q| q.pos[2] - w.height_at([q.pos[0], q.pos[1]])).collect::<Vec<_>>();
        assert!(above.iter().all(|&x| x >= 0.0));
        assert!(above.iter().filter(|&&x| x > 1.0).count() >= 5, "{above:?}");
    }

    fn town_passengers() -> Producer {
        let r = Recipe { input: None, output: Some(0), ratio: 0.33, max: 4.0, stock_in: 0.0, stock_out: 0.0, worked: 0.0 };
        Producer::new(Owner::City(0), "T".into(), 1, false, [0.0; 3], vec![r])
    }

    #[test]
    fn a_works_counts_what_it_gets_through_in_a_year() {
        let r = Recipe { input: Some(0), output: Some(1), ratio: 0.5, max: 4.0, stock_in: 0.0, stock_out: 0.0, worked: 0.0 };
        let mut p = Producer::new(Owner::Industry(0), String::new(), 1, false, [0.0; 3], vec![r]);
        let mut markets = vec![Market::start(8.0), Market::start(8.0)];
        // three loads a year for ten of them, nobody fetching what it makes
        for tick in 0..1_920 {
            if tick % 64 == 0 {
                p.receive(0, 1.0);
            }
            p.tick(0, &mut markets);
        }
        assert!((p.recipes[0].worked - 3.0).abs() < 0.6, "{}", p.recipes[0].worked);
        for _ in 0..1_536 {
            p.tick(0, &mut markets);
        }
        assert!(p.recipes[0].worked < 0.1);
    }

    #[test]
    fn town_production_matches_re() {
        // Town passengers 0.004675 per tick
        let mut p = town_passengers();
        let mut m = vec![Market::start(136.0)];
        p.tick(0, &mut m);
        assert!((p.recipes[0].stock_out - 0.004675).abs() < 1e-6);
        assert!((m[0].a - 0.004675).abs() < 1e-6);
        assert_eq!(production_multiplier(10), 1.0);
    }

    #[test]
    fn processing_takes_input_and_caps_output() {
        // steel mill: Coal -> Steel, ratio 1, storage 8
        let r = Recipe { input: Some(0), output: Some(1), ratio: 1.0, max: 8.0, stock_in: 0.0, stock_out: 7.99, worked: 0.0 };
        let mut p = Producer::new(Owner::Industry(0), "S".into(), 0, true, [0.0; 3], vec![r]);
        let mut m = vec![Market::start(8.0); 2];
        p.tick(0, &mut m);
        assert_eq!(p.recipes[0].stock_out, 7.99, "no input, no output");
        p.receive(0, 1.0);
        p.tick(0, &mut m);
        assert!((p.recipes[0].stock_in - 0.99).abs() < 1e-6, "takes x = 0.01");
        assert!((p.recipes[0].stock_out - 8.0).abs() < 1e-6, "capped at MaxStorage");
        assert_eq!(p.take(1, 0.5), 0.5);
        assert!(p.accepts(0) && p.makes(1) && !p.accepts(1));
    }

    /// The markets of two saved games of the original, started with the seeds they had; the first
    /// was saved after six ticks.
    #[test]
    #[ignore = "needs the original game"]
    fn markets_start_as_in_the_original() {
        let install = crate::world::install_dir();
        if !install.exists() {
            return;
        }
        let start = |map: &str, seed| {
            // (industries where the rule of 1.0 put them, which made these games)
            let layout = crate::landscape::Layout { seed, apart: false, ..Default::default() };
            crate::game::Game::new(World::load_layout(&install, map, layout).unwrap())
        };
        let mut east = start("US_East", 0x29E1_300E);
        for _ in 0..6 {
            east.step();
        }
        let want = [
            ("Passengers", 136.0, 0.5513),
            ("Mail", 136.0, 0.3533),
            ("Livestock", 40.0, 0.39),
            ("Wood", 40.0, 0.39),
            ("Steel", 24.0, 0.0),
            ("Paper", 24.0, 0.0),
            ("Coal", 28.0, 0.315),
            ("Manufactured Goods", 48.0, 0.0),
            ("Grain", 36.0, 0.365),
            ("Food", 48.0, 0.0),
            ("Automobiles", 24.0, 0.0),
            ("Oil", 20.0, 0.265),
        ];
        for (good, m) in east.world.goods.iter().zip(&east.markets) {
            let w = want.iter().find(|w| w.0 == good.name).unwrap();
            assert_eq!((m.b, m.c), (w.1, w.1), "{}", w.0);
            assert!((m.a - w.2).abs() < 0.0001, "{} {}", w.0, m.a);
        }
        let west = start("US_Southwest", 0x81CD_7283);
        let want = [
            ("Cornmeal", 40.0),
            ("Passengers", 80.0),
            ("Livestock", 40.0),
            ("Gold", 24.0),
            ("Mail", 80.0),
            ("Ore", 40.0),
            ("Manufactured Goods", 24.0),
            ("Grapes", 28.0),
            ("Food", 48.0),
            ("Oil", 32.0),
            ("Wine", 24.0),
        ];
        for (good, m) in west.world.goods.iter().zip(&west.markets) {
            assert!(want.contains(&(good.name.as_str(), m.c)), "{} {}", good.name, m.c);
        }
        assert_eq!((west.world.first_year, west.world.own_engines < west.world.engines.len()), (1828, true));
    }

    #[test]
    fn an_industry_forecasts_its_profit() {
        let mut p = Producer {
            owner: Owner::Industry(0),
            name: String::new(),
            level: 0,
            in_city: false,
            pos: [0.0; 3],
            recipes: Vec::new(),
            growth: 0.0,
            holder: Some(0),
            share: [0; 3],
            price: 100_000,
            took: Vec::new(),
        };
        assert_eq!(p.years_to_profit(3), "Never!");
        p.share = [5_000, 24_000, 29_000];
        assert_eq!(p.yearly(6), 17_000);
        assert_eq!(p.years_to_profit(6), "4");
        p.share[2] = 100_001;
        assert_eq!(p.years_to_profit(6), "Profitable");
    }

    #[test]
    fn industry_grows_at_threshold_and_keeps_storage_on_decline() {
        let r = Recipe { input: Some(0), output: Some(1), ratio: 1.0, max: 8.0, stock_in: 0.0, stock_out: 0.0, worked: 0.0 };
        let mut p = Producer::new(Owner::Industry(0), "S".into(), 0, true, [0.0; 3], vec![r]);
        assert_eq!(p.add_growth(-5.0, 3), Growth::None, "L 0 ignores losses");
        assert_eq!(p.growth, 0.0);
        assert_eq!(p.add_growth(50.0, 3), Growth::None, "50 is not above 50");
        assert_eq!(p.add_growth(0.5, 3), Growth::Grew);
        assert_eq!((p.level, p.recipes[0].max, p.growth), (1, 10.0, 0.0), "in-city storage +2");
        assert_eq!(p.add_growth(-150.5, 3), Growth::Shrank);
        assert_eq!((p.level, p.recipes[0].max), (0, 10.0), "storage is not lowered");
        // rural: x·1.25, storage 4(L+1)
        let r = Recipe { input: None, output: Some(1), ratio: 1.0, max: 4.0, stock_in: 0.0, stock_out: 0.0, worked: 0.0 };
        let mut farm = Producer::new(Owner::Industry(1), "F".into(), 0, false, [0.0; 3], vec![r]);
        assert_eq!(farm.add_growth(40.1, 3), Growth::Grew);
        assert_eq!(farm.recipes[0].max, 8.0);
        // cities: 30(L+1)+10
        let mut town = town_passengers();
        assert_eq!(town.add_growth(70.0, 3), Growth::None);
        assert_eq!(town.add_growth(0.1, 3), Growth::Grew);
        assert_eq!(town.level, 1, "the caller applies city levels");
        assert_eq!((town.add_growth(70.1, 1), town.growth), (Growth::None, 0.0), "the largest kind there is");
    }
}
