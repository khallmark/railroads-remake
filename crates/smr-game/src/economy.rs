//! Calendar, city supply and delivery payment.

use crate::world::Good;
use anyhow::Result;
use smr_sim::{
    CalendarTickInput, GoodsQuoteInput, MONTH_TICKS, TransportReceiptInput, advance_calendar, goods_quote_single, transport_receipt_single,
};

/// SIM steps per calendar subtick: the 250 ms world tick runs one SIM step per train.
pub const STEPS_PER_SUBTICK: u32 = 1;
pub const START_YEAR: u32 = 1830;
/// Market demand growth per world tick (`0x3c888889`).
pub const DEMAND_PER_TICK: f32 = 1.0 / 60.0;
/// Plain depot station multiplier (upgrades raise it, e.g. 1.5).
pub const STATION_MULTIPLIER: f32 = 1.0;

pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Calendar {
    pub month: u32,
    pub year: u32,
    pub subtick: u32,
    pub cycle: u32,
    steps: u32,
    /// The Start Year (of the scenario's first era, or chosen).
    #[serde(default = "start_default")]
    pub start: u32,
    /// World ticks of a month (`iTurnsPerMonth` of the scenario since 1.1).
    #[serde(default = "turns_default")]
    pub turns: u32,
}

fn turns_default() -> u32 {
    MONTH_TICKS
}

fn start_default() -> u32 {
    START_YEAR
}

impl Default for Calendar {
    fn default() -> Self {
        Self { month: 1, year: START_YEAR, subtick: 0, cycle: 0, steps: 0, start: START_YEAR, turns: MONTH_TICKS }
    }
}

impl Calendar {
    /// The first of January of the Start Year `year`, with months of `turns` ticks.
    pub fn starting(year: u32, turns: u32) -> Self {
        let c = Self { start: year, turns, ..Self::default() };
        Self { year: c.first_year(), ..c }
    }

    /// The year the game began in: 1830 when the Start Year is before that, as the UK's is, or
    /// after 2005.
    pub fn first_year(&self) -> u32 {
        if (START_YEAR..=2005).contains(&self.start) { self.start } else { START_YEAR }
    }

    /// The train history slot of this month (month - 1 + (year mod 5)*12).
    pub fn slot(&self) -> usize {
        (self.month.clamp(1, 12) - 1 + (self.year % 5) * 12) as usize
    }

    /// The next step is a world tick.
    pub fn due(&self) -> bool {
        self.steps + 1 >= STEPS_PER_SUBTICK
    }

    /// One SIM step; returns true when a world tick passed. With `hold` the date stands still.
    pub fn step(&mut self, hold: bool) -> bool {
        self.steps += 1;
        if self.steps < STEPS_PER_SUBTICK {
            return false;
        }
        self.steps = 0;
        let now = CalendarTickInput { month: self.month, year: self.year, subtick: self.subtick, cycle: self.cycle, hold };
        let next = advance_calendar(&now, self.turns).expect("calendar state stays in bounds");
        self.month = next.month;
        self.year = next.year;
        self.subtick = next.subtick;
        self.cycle = next.cycle;
        true
    }

    /// Whole months in so many world ticks.
    pub fn months(&self, ticks: u32) -> u32 {
        ticks / self.turns
    }

    /// Day of the month, shown when months are long (of 1.1).
    pub fn day(&self) -> Option<u32> {
        let days = match self.month {
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        let day = (self.subtick as f32 / (self.turns as f32 / days as f32)) as u32 + 1;
        (self.turns >= 60).then_some(day.min(days))
    }

    pub fn label(&self) -> String {
        format!("{} {}", MONTHS[(self.month - 1) as usize], self.year)
    }
}

/// One freight car: what it carries and since when.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Car {
    /// Index into `World::goods`.
    pub good: usize,
    /// Load in [0, 1]; full is exactly 1.0.
    pub amount: f32,
    /// Station the load came from.
    pub source: Option<usize>,
    /// Where that station stands and the city it serves, which outlast it.
    #[serde(default)]
    pub origin: Option<([f32; 3], Option<usize>)>,
    /// Steps since loading (the car counter of the receipt formula).
    pub counter: u32,
    /// Its model; `None` in older saves: that of the engine pulling it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
}

/// The model chosen when the car was added. A new engine refits passenger and mail cars.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Body {
    /// Ending of the model's name, like "_v2" or "_steel".
    pub style: String,
    /// Length from hookup to hookup.
    pub len: f32,
    /// Back hookup from the car's origin.
    pub back: f32,
}

impl Car {
    pub fn empty(good: usize) -> Self {
        Self { good, amount: 0.0, source: None, origin: None, counter: 0, body: None }
    }
}

/// Base price of a delivered load from the good's market profile;
/// `own` multiplies the interpolated price step by step: the deliverer's `GoodDeliveryBonus`
/// patents, then the difficulty.
pub fn goods_quote(good: &Good, market: &Market, amount: f32, year: u32, start: u32, own: &[f32]) -> Result<i32> {
    let year = year.max(start);
    let words = if market.c >= 1.0 && own.is_empty() {
        [market.a, market.b, market.c, good.min_price, good.max_price, market.event_mult]
    } else {
        let ratio = if market.c <= 0.0 || market.b == market.a {
            0.5
        } else if market.b > market.a {
            ((market.b - market.a) / market.c + 0.5).clamp(0.0, 1.0)
        } else {
            (0.5 - (market.a - market.b) / market.c).clamp(0.0, 1.0)
        };
        let interp = own.iter().fold((good.max_price - good.min_price) * ratio + good.min_price, |x, m| x * m);
        [0.0, 0.0, 1.0, interp, interp, market.event_mult]
    };
    goods_quote_single(&GoodsQuoteInput {
        market_bits: Some(words.map(f32::to_bits)),
        global_multiplier_bits: 1.0f32.to_bits(),
        quantity_bits: amount.to_bits(),
        classification: good.class,
        current_year: year,
        start_year: start,
    })
}

/// Load resistance of a carload by class: Mail (50 before
/// 1.1), Passengers, then freight.
pub const CAR_LOAD: [f32; 5] = [40.0, 65.0, 80.0, 95.0, 110.0];

/// Cash paid for a delivery of `quote` carried from `from` to `to` in `counter` steps.
/// `station` = `fPassengerAndMailModifier` of the delivery station.
pub fn receipt(good: &Good, from: [f32; 3], to: [f32; 3], counter: u32, quote: i32, station: f32) -> Result<i32> {
    if good.class >= 2 {
        // freight: neither distance nor station bonus (jumps over both)
        return Ok(quote);
    }
    Ok(transport_receipt_single(&TransportReceiptInput {
        source_xyz_bits: from.map(f32::to_bits),
        destination_xyz_bits: to.map(f32::to_bits),
        car_counter: counter.max(1),
        mode: good.class,
        base_quote: quote,
        station_multiplier_bits: station.to_bits(),
    })?
    .receipt)
}

/// Market profile of one good: A supply, B demand, C capacity.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Market {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    /// Event price multiplier (quote slot 5) and its target, countdown (−1 = idle)
    /// and approach rates.
    #[serde(default = "one")]
    pub event_mult: f32,
    #[serde(default = "one")]
    pub event_target: f32,
    #[serde(default = "idle")]
    pub event_count: i32,
    #[serde(default)]
    pub event_accel: f32,
    #[serde(default)]
    pub event_decel: f32,
    /// Loads a year brought lately, over some two years (ours, for `worth.rs`).
    #[serde(default)]
    pub brought: f32,
}

/// World ticks over which `Market::brought` forgets.
const BROUGHT: f32 = 384.0;

fn one() -> f32 {
    1.0
}

fn idle() -> i32 {
    -1
}

impl Market {
    /// Scenario start: A = 0, B = C = Σ 4·(level + 1) over producers of the good.
    pub fn start(capacity: f32) -> Self {
        Self {
            a: 0.0,
            b: capacity,
            c: capacity,
            event_mult: 1.0,
            event_target: 1.0,
            event_count: -1,
            event_accel: 0.0,
            event_decel: 0.0,
            brought: 0.0,
        }
    }
    pub fn tick(&mut self, demand: f32) {
        self.b = (self.b + DEMAND_PER_TICK * demand).clamp(0.0, self.c);
        self.brought -= self.brought / BROUGHT;
        // event multiplier: toward the target while the countdown runs, then back to 1
        if self.event_count != -1 {
            self.event_count -= 1;
        }
        if self.event_count > -1 {
            self.event_mult += (self.event_target - self.event_mult) * self.event_accel * 0.25;
        } else {
            self.event_target = 1.0;
            self.event_mult += (1.0 - self.event_mult) * self.event_decel * 0.25;
        }
        if (self.event_mult - self.event_target).abs() < 0.01 {
            self.event_mult = self.event_target;
        }
    }
    pub fn produced(&mut self, amount: f32) {
        self.a = (self.a + amount).clamp(0.0, self.c);
    }
    pub fn loaded(&mut self, amount: f32) {
        self.a = (self.a - amount).clamp(0.0, self.c);
    }
    pub fn delivered(&mut self, amount: f32) {
        self.b = (self.b - amount).clamp(0.0, self.c);
        self.brought += amount * 192.0 / BROUGHT;
    }
}

/// Global production multiplier (`game+8`) `years` after the year of the scenario's oldest
/// engine: 1.0 for the first 25 years, up to 1.25.
pub fn production_multiplier(years: u32) -> f32 {
    let years = years as f32;
    (1.0 / (100.0 / (years + 100.0)) - 0.25).clamp(1.0, 1.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passengers() -> Good {
        Good {
            name: "Passengers".into(),
            class: 1,
            min_price: 6000.0,
            max_price: 12000.0,
            color: [0; 3],
            titles: Default::default(),
            pictures: Default::default(),
            place: 0,
            before: 0,
        }
    }

    #[test]
    fn calendar_rolls_month_after_16_subticks() {
        let mut c = Calendar::default();
        for _ in 0..16 * STEPS_PER_SUBTICK {
            c.step(false);
        }
        assert_eq!((c.month, c.year, c.subtick), (2, 1830, 0));
        assert_eq!(c.label(), "Feb 1830");
        assert_eq!((c.day(), c.months(47)), (None, 2));
        // a scenario with longer months tells the day too
        let mut c = Calendar { turns: 96, ..Calendar::default() };
        let mut seen = Vec::new();
        for _ in 0..96 {
            seen.push(c.day().unwrap());
            c.step(false);
        }
        assert_eq!((c.month, c.subtick, c.day()), (2, 0, Some(1)));
        seen.dedup();
        assert_eq!(seen, (1..=31).collect::<Vec<_>>());
        // no game opens before 1830
        assert_eq!([1829, 1851, 2006].map(|y| Calendar::starting(y, 16).year), [1830, 1851, 1830]);
    }

    #[test]
    fn full_passenger_car_quote_in_first_year() {
        // start market A=0, B=C -> MaxPrice 12000; year factor max(2*22/22, 0.6) = 2
        let m = Market::start(136.0);
        assert_eq!(goods_quote(&passengers(), &m, 1.0, 1830, 1830, &[]).unwrap(), 24_000);
        assert_eq!(goods_quote(&passengers(), &m, 0.5, 1830, 1830, &[]).unwrap(), 12_000);
        // neutral market (A = B) sits mid-way
        let mid = Market { a: 68.0, b: 68.0, ..Market::start(136.0) };
        assert_eq!(goods_quote(&passengers(), &mid, 1.0, 1830, 1830, &[]).unwrap(), 18_000);
    }

    /// Eight New Year prices recorded in a save of the original (US_Southwest from 1850).
    #[test]
    fn prices_fall_with_the_years_since_the_oldest_engine() {
        let m = Market { a: 27.0, ..Market::start(80.0) };
        let price = |year| goods_quote(&passengers(), &m, 1.0, year, 1828, &[]).unwrap() / 1000;
        assert_eq!((1851..1859).map(price).collect::<Vec<_>>(), [11, 11, 11, 11, 10, 10, 10, 10]);
    }

    #[test]
    fn receipt_grows_with_distance_and_speed() {
        let slow = receipt(&passengers(), [0.0; 3], [3000.0, 0.0, 0.0], 200, 18_000, 1.0).unwrap();
        let fast = receipt(&passengers(), [0.0; 3], [3000.0, 0.0, 0.0], 100, 18_000, 1.0).unwrap();
        let far = receipt(&passengers(), [0.0; 3], [6000.0, 0.0, 0.0], 200, 18_000, 1.0).unwrap();
        assert!(fast > slow && far > slow, "{slow} {fast} {far}");
        // mail: 1.1 · 3000 / 100 · 0.1 · 0.45 of the quote, down to whole thousands
        let mail = Good { class: 0, ..passengers() };
        assert_eq!(receipt(&mail, [0.0; 3], [3000.0, 0.0, 0.0], 100, 18_000, 1.0).unwrap(), 26_000);
        let coal = Good { class: 3, ..passengers() };
        assert_eq!(receipt(&coal, [0.0; 3], [3000.0, 0.0, 0.0], 200, 18_000, 1.5).unwrap(), 18_000, "no bonus for freight");
        // 8000 · 3000·1.1/100 · 0.1 · 0.45, in whole thousands
        let mail = Good { class: 0, ..passengers() };
        assert_eq!(receipt(&mail, [0.0; 3], [3000.0, 0.0, 0.0], 100, 8_000, 1.0).unwrap(), 11_000);
    }

    #[test]
    fn goods_quote_handles_zero_capacity_and_patent_bonus() {
        let zero = Market::start(0.0);
        // C == 0 uses neutral ratio 0.5 -> midpoint price (9000) * year factor 2 = 18_000
        assert_eq!(goods_quote(&passengers(), &zero, 1.0, 1830, 1830, &[]).unwrap(), 18_000);
        // patent bonus multiplies the interpolated price directly
        assert_eq!(goods_quote(&passengers(), &zero, 1.0, 1830, 1830, &[1.25]).unwrap(), 22_000);
    }
}
