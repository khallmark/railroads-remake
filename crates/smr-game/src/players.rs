//! Railroads (players): the human and up to ten AI rivals (the original has three).

use crate::network::START_CASH;

/// Most AI rivals in a game (ours; the original stops at three).
pub const MAX_RIVALS: usize = 10;
/// Most players in a game (setup slots, stock matrices).
pub const MAX_PLAYERS: usize = MAX_RIVALS + 1;

fn usual(brain: &u32) -> bool {
    *brain == 0
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Player {
    /// Character (`RRT_Characters.xml` `szName`) and railroad name.
    pub name: String,
    pub railroad: String,
    /// Computer player (`+8` bit 0).
    pub ai: bool,
    /// Additional human railroads have their own scenario records. Seat zero uses Game::goals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) progress: Option<Box<crate::goals::Progress>>,
    /// Taken over by another company (`+8` bit 1): skipped everywhere.
    pub out: bool,
    /// `iRobberSkill` 0..=4 of the character.
    pub robber: u32,
    pub cash: i64,
    /// Company value counted at the start of every world tick: what goals, the score
    /// and the rivals go by.
    #[serde(default)]
    pub worth: i64,
    /// Cash log (description, signed amount) for the HUD.
    pub ledger: Vec<(String, i64)>,
    /// Money in (+) and out (-) by line in each of the last six years, the newest last: the three
    /// rows of history on the finance page.
    #[serde(default)]
    pub books: Vec<(u32, std::collections::BTreeMap<String, i64>)>,
    /// The same of the whole game.
    #[serde(default)]
    pub lifetime: std::collections::BTreeMap<String, i64>,
    /// Delivery income so far.
    pub income: i64,
    pub prestige: i64,
    /// This month's income and train upkeep (stock price).
    pub month: [i64; 2],
    /// Income and upkeep of the last 12 months, newest last (history rows).
    #[serde(default)]
    pub history: std::collections::VecDeque<[i64; 2]>,
    /// Income and upkeep of the completed months of the running two-year row of its history
    /// (every 384 ticks).
    #[serde(default)]
    pub row: [i64; 2],
    /// All it spent in the running row, and income and spending of the row before: what rivals go by.
    #[serde(default)]
    pub outlay: i64,
    #[serde(default)]
    pub last_row: [i64; 2],
    /// Money put into track, stations and trains (company value).
    #[serde(default)]
    pub capital: i64,
    /// AI slush fund added to every income.
    #[serde(default)]
    pub slush: i64,
    /// Most recently built track piece.
    #[serde(default)]
    pub last_piece: Option<usize>,
    /// Cars delivered of each good, whole game (history row hash): "Industry Leaders".
    #[serde(default)]
    pub delivered: Vec<u32>,
    /// AI controller state (unused for the human).
    #[serde(default)]
    pub ai_state: crate::ai::AiState,
    /// How a rival thinks: bits that tell it from the others (`ai::BY_ORIGINAL`), 0 = the usual one.
    #[serde(default, skip_serializing_if = "usual")]
    pub brain: u32,
    /// Colour and logo its new trains get, once put on all of them (company the original
    /// of version 1.1).
    #[serde(default)]
    pub paint: (Option<[u8; 3]>, Option<u8>),
}

impl Player {
    pub fn new(name: &str, railroad: &str, ai: bool) -> Self {
        Self {
            name: name.into(),
            railroad: railroad.into(),
            ai,
            progress: None,
            out: false,
            robber: 0,
            cash: START_CASH,
            worth: 0,
            ledger: Vec::new(),
            books: Vec::new(),
            lifetime: Default::default(),
            income: 0,
            prestige: 0,
            month: [0; 2],
            row: [0; 2],
            history: Default::default(),
            outlay: 0,
            last_row: [0; 2],
            capital: 0,
            slush: 0,
            last_piece: None,
            delivered: Vec::new(),
            ai_state: Default::default(),
            brain: 0,
            paint: (None, None),
        }
    }

    /// The human: always the character "Sidney Bruce".
    pub fn human() -> Self {
        Self::new("Sidney Bruce", "Your Railroad", false)
    }
}

impl Player {
    /// Enter `amount` on `line` of year `year`'s book.
    pub fn book(&mut self, year: u32, line: &str, amount: i64) {
        if amount == 0 {
            return;
        }
        if self.books.last().is_none_or(|b| b.0 != year) {
            self.books.push((year, Default::default()));
            let old = self.books.len().saturating_sub(6);
            self.books.drain(..old);
        }
        if let Some((_, lines)) = self.books.last_mut() {
            *lines.entry(line.into()).or_default() += amount;
        }
        *self.lifetime.entry(line.into()).or_default() += amount;
    }

    /// A line of the finance page in year `now` of a game begun in year `first`: the running row of
    /// its history, the two before it, and the whole game (of version 1.1). A row is
    /// two years, though the page calls the first "This Year" and the others by single years.
    pub fn accounts(&self, line: &str, first: u32, now: u32) -> [i64; 4] {
        let row = |year: u32| year.saturating_sub(first) / 2;
        let sum = |k: u32| self.books.iter().filter(|b| row(b.0) + k == row(now)).filter_map(|b| b.1.get(line)).sum();
        [sum(0), sum(1), sum(2), self.lifetime.get(line).copied().unwrap_or(0)]
    }

    /// Older saves keep no sums of the whole game: those of the years they have must do.
    pub fn add_up(&mut self) {
        if self.lifetime.is_empty() {
            for (line, v) in self.books.iter().flat_map(|b| &b.1) {
                *self.lifetime.entry(line.clone()).or_default() += v;
            }
        }
    }

    /// One more car of `good` delivered.
    pub fn count_delivery(&mut self, good: usize) {
        if self.delivered.len() <= good {
            self.delivered.resize(good + 1, 0);
        }
        self.delivered[good] += 1;
    }

    /// Income and upkeep over the last year, this month included.
    pub fn year(&self) -> [i64; 2] {
        self.history.iter().fold(self.month, |a, h| [a[0] + h[0], a[1] + h[1]])
    }
}

thread_local! {
    static CURRENCY: std::cell::RefCell<String> = std::cell::RefCell::new("$".into());
}

/// The sign before every amount from now on: the map's `<Currency>`, "$" when it
/// has none.
pub fn set_currency(sign: &str) {
    CURRENCY.with(|c| *c.borrow_mut() = if sign.is_empty() { "$" } else { sign }.into());
}

pub fn currency() -> String {
    CURRENCY.with(|c| c.borrow().clone())
}

fn signed(loss: bool, digits: String) -> String {
    let sum = CURRENCY.with(|c| format!("{}{digits}", c.borrow()));
    if loss { format!("({sum})") } else { sum }
}

/// An amount the way the original writes it (@DOLLAR): "$1,234,500", a loss "($5,000)".
pub fn money(v: i64) -> String {
    signed(v < 0, grouped(v.abs()))
}

/// A price with its hundredths (@CURRENCY): "$32.50".
pub fn money_exact(v: f32) -> String {
    let hundredths = (v.abs() as f64 * 100.0).round() as i64;
    signed(v < 0.0, format!("{}.{:02}", grouped(hundredths / 100), hundredths % 100))
}

/// Whole miles in whole kilometers, feet in meters.
pub fn kilometers(miles: i64) -> i64 {
    (miles as f32 * 1.609_344 + 0.5) as i64
}

pub fn meters(feet: i64) -> i64 {
    (feet as f32 * 0.3048 + 0.5) as i64
}

/// A speed the way the original writes it: the fraction is dropped, then the unit changed.
pub fn speed(mph: f32, metric: bool) -> String {
    if metric { format!("{} km/h", kilometers(mph as i64)) } else { format!("{} mph", mph as i64) }
}

/// A number the way the original writes it (@NUM): "1,234,500".
pub fn grouped(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if v < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_carry_the_sign_of_the_map() {
        assert_eq!([money(1_234_500), money(-5_000), money_exact(32.5)], ["$1,234,500", "($5,000)", "$32.50"]);
        set_currency("DM");
        assert_eq!([money(1_000), money(-5_000), money_exact(1_234.005)], ["DM1,000", "(DM5,000)", "DM1,234.01"]);
        set_currency("");
        assert_eq!(money(0), "$0");
    }

    #[test]
    fn a_row_of_the_books_is_two_years() {
        let mut p = Player::human();
        (1830..1838).for_each(|year| p.book(year, "Coal", 10));
        p.book(1837, "Trains", -5);
        assert_eq!(p.accounts("Coal", 1830, 1836), [20, 20, 20, 80]);
        assert_eq!(p.accounts("Coal", 1830, 1838), [0, 20, 20, 80]);
        assert_eq!(p.accounts("Trains", 1830, 1837), [-5, 0, 0, -5]);
        // a save from before the sums of the whole game
        p.lifetime.clear();
        p.add_up();
        assert_eq!(p.accounts("Coal", 1830, 1837)[3], 60);
    }
}
