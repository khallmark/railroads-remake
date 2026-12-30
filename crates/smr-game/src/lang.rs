//! The other languages of the original. Its own texts are English, and the file
//! `str_XXX.STR` has what each of them is in German, Spanish, French, Italian and Dutch, found by a
//! checksum of the English one. Here the game, its news and its saved games stay in
//! English; a text is looked up only when it is written on the screen ([`tr`]), by the sentence of
//! the original it was made from ([`SENTENCES`]).

mod editor;
mod setup;
pub use editor::{editor, filled};
pub use setup::preset;

use crate::files::{Folder, file};
use crate::world::read_xml;
use smr_data::{HIGH, XmlElement};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The end of a language's files, its two letters elsewhere.
const LANGUAGES: [(&str, &str); 6] = [("ENU", "en"), ("DEU", "de"), ("ESP", "es"), ("FRA", "fr"), ("ITA", "it"), ("NLD", "nl")];

/// The original's sentences with something to fill in ("@CITY"; its kinds stand in `Text.ini`), as
/// its translations go by them, styles and all. Ours are: `@PLACE` (a city, an industry or a
/// station, by its own name or its kind's) and `@GOODS` (a list), `|` where the next text of the
/// original begins, `~` before the end that we write apart, `^` for one written in capitals.
const SENTENCES: &[&str] = &[
    // numbers
    "-@DOLLAR",
    "+@DOLLAR",
    "@DOLLAR (@NUM/@NUM)",
    "@NUM%",
    "@NUM mph",
    "@NUM km/h",
    "@NUM km",
    "@NUM mi.",
    "@NUM miles",
    "@NUM kilometers",
    "@MONTH, @NUM",
    "@MONTH @NUM, @NUM",
    // places
    "@NUM. @PLACE",
    "@PLACE",
    "@PLACE|-|@PLACE",
    "@PLACE @NAMEDTRAINSUFFIX",
    "@PLACE Demands",
    "@PLACE Processes",
    "demands @GOOD",
    "supplies @GOOD",
    "Altitude: @NUM ft.",
    "Altitude: @NUM meters",
    "Same altitude as @PLACE",
    "@NUM ft. uphill from @PLACE",
    "@NUM ft. downhill from @PLACE",
    "@NUM meters uphill from @PLACE",
    "@NUM meters downhill from @PLACE",
    // news
    "^Mayor of @CITY Solicits Railways",
    "Cash incentive offered to first line to deliver @NUM carloads of @GOOD",
    "@PLAYERNAME Rewarded!",
    "@CITY doles out @DOLLAR cash for completion of incentive offer.  Company stock on the rise.",
    "^NEW SPEED RECORD!\n@NUM MPH NEAR @PLACE",
    "^NEW SPEED RECORD!\n@NUM KM/H NEAR @PLACE",
    "@PLAYERNAME sets new speed record with the @TRAIN",
    "@MANUFACTURER ANNOUNCES NEW ENGINE!",
    "The @TRAIN: New king of the rails?",
    "@MANUFACTURER Announces A New Engine!",
    "<color=#@RGB>@PLAYERNAME</color> bought 10% of their own stock",
    "<color=#@RGB>@PLAYERNAME</color> bought 10% of <color=#@RGB>@PLAYERNAME</color> stock",
    "<color=#@RGB>@PLAYERNAME</color> sold 10% of their own stock",
    "<color=#@RGB>@PLAYERNAME</color> sold 10% of <color=#@RGB>@PLAYERNAME</color> stock",
    "All shares of @PLAYERNAME company have been purchased",
    "@PLAYERNAME now has @NUM% of their shares available for purchase",
    "@PLAYERNAME now has @NUM% of their stock available for purchase",
    "@PLAYERNAME BOOTED OUT IN HUMILIATING TAKEOVER BID!",
    "@PLAYERNAME now controls all of former RR",
    "@PLAYERNAME ORCHESTRATES AMAZING TAKEOVER",
    "@PLAYERNAME was dominated, analysts say",
    "END OF THE LINE FOR @PLAYERNAME",
    "Will anything slow down @PLAYERNAME ?",
    "@CITY has grown to be a @CITYTYPE.",
    "@CITY now demands the following goods:| |@GOODS|.",
    "@PLACE grew to medium size.",
    "@PLACE grew to large size.",
    "@PLACE converts faster and stores more.",
    "Produces @GOOD faster and stores more.",
    "Produces @GOOD and @GOOD faster and stores more.",
    "Generates more revenue for @PLAYERNAME.",
    "Try adding a parallel track at @PLACE.",
    "Try adding another parallel track at @PLACE.",
    "Try rerouting some of the @NUM trains going through @PLACE..",
    "Try rerouting some of the @NUM trains going through @PLACE.",
    // auctions
    "@PATENT Patent",
    "Auction: @PATENT Patent (@NUM sec)",
    "Auction: @PLACE (@NUM sec)",
    "Current Bid: ~<color=#@RGB>@DOLLAR @PLAYERNAME</color>",
    "Asking Price: ~@DOLLAR",
    "Winning bid: @DOLLAR",
    "Paid @DOLLAR for @NUM year exclusivity",
    "<color=#@RGB>@PLAYERNAME</color> wins @PATENT auction",
    "<color=#@RGB>@PLAYERNAME</color> wins @PLACE auction",
    "Bid +@DOLLAR",
    "Increases the current high bid by @DOLLAR",
    // trains, stations and tracks
    "@TRAIN, @NUM months old",
    "@TRAIN, @NUM years old",
    "En route to @PLACE (@NUM mph)",
    "En route to @PLACE (@NUM km/h)",
    "Unloading at @PLACE",
    "Loading at @PLACE",
    "Profit: @DOLLAR",
    "Maint: @DOLLAR",
    "Waiting: @NUM%",
    "Length: @NUM miles",
    "Length: @NUM kilometers",
    "Length: @FLOAT miles",
    "Length: @FLOAT kilometers",
    "Max Speed: @NUM mph",
    "Max Speed: @NUM km/h",
    "Max speed: @NUM mph",
    "Max speed: @NUM km/h",
    "Fills/Cuts: @DOLLAR",
    "Structures: @DOLLAR",
    "This stop is a @DEPOT.",
    "Upgrade to @DEPOT: ~<i>@DOLLAR</i>",
    "You don't have @DOLLAR to build this depot",
    "Estimated Revenue: @DOLLAR",
    "Click to add a @GOOD car at this stop.",
    "Click to remove @GOOD car from this stop.",
    "<color=#FFFF00>This depot is already the last one in your stop list.</color>",
    "<color=#FF000>A route must have at least 2 stops.</color>",
    "<color=#FF000>No cars attached during the route.</color>",
    "Would you like to pay @DOLLAR to transfer this train to that new route?",
    "There are no tracks that this train can safely use to get to that route.|  |Would you like to pay @DOLLAR to transfer this train to that new route?",
    "There are no tracks that this train can safely use to get to that route.|  |Would you like to transfer this train to that new route?",
    "Rename this train.\n<I>Available only for record-holding 'special' trains</I>",
    // industries
    "@CITY - Build Industry",
    "Buy: @DOLLAR, YRev: @DOLLAR",
    "Profit: @DOLLAR, YRev: @DOLLAR",
    "<color=#FF0000>Can't build @INDUSTRY here</color>\nIndustry already exists.",
    "Build a new @INDUSTRY in this city for @DOLLAR.\n|@INDUSTRY converts |@GOOD|->|@GOOD|\n\nOwning an industry provides additional revenue\nfor each delivery of a good that it accepts,\nincluding goods delivered by other players.",
    "Build a new @INDUSTRY in this city for @DOLLAR.\n|@INDUSTRY demands | |@GOODS|\n\nOwning an industry provides additional revenue\nfor each delivery of a good that it accepts,\nincluding goods delivered by other players.",
    "@PLACE (@INDUSTRYSIZE)",
    "Accepts: @GOOD",
    "Accepts: @GOOD and @GOOD",
    "Produces: @GOOD",
    "Produces: @GOOD and @GOOD",
    "@PLACE is at its maximum size.",
    "This @INDUSTRY is at its maximum size.",
    "Grow this @INDUSTRY by delivering goods to @CITY. The following goods are needed:| |@GOODS|.",
    "@INDUSTRYSIZE Industry",
    "@INDUSTRYSIZE Industry - @NUM%",
    "Gives the owner of this industry @NUM% of any delivery payment for a good accepted by this industry.",
    // reports
    "\n@NUM% of deliveries",
    "@PLAYERNAME @NUM%",
    "(@NUM years remaining)",
    "Complete by @NUM",
    "By @NUM:\n",
    "@MANUFACTURER, @NUM",
    "Public domain (Originally owned by ~<color=#@RGB>@PLAYERNAME</color>)",
    "Public domain in @NUM months",
    "Public domain in @NUM years",
    "Last @NUM Years",
    "<color=#FFFF0F>Purchase 10% of your own stock.</color>\nIf 100% of your stock is owned by another player,\nyou will be bought out and your game will end.",
    "<color=#FFFF0F>Sell 10% of your own stock.</color>\nIf 100% of your stock is owned by another opponent,\nyou will be bought out and your game will end.",
    "<color=#FFFF0F>Purchase 10% of @PLAYERNAME stock.</color>\nIf 100% of a player's stock is owned by another player,\nthey will be bought out and their game will end.",
    "<color=#FFFF0F>Sell 10% of @PLAYERNAME stock.</color>\nIf 100% of a player's stock is owned by another player,\nthey will be bought out and their game will end",
    // goals
    "- @CITY connected\n",
    "- @CITY not yet connected\n",
    "- @DEPOT constructed in @CITY\n",
    "- @CITY needs a @DEPOT\n",
    "- @CITY needs @INDUSTRY\n",
    "- need to own @INDUSTRY in any city.",
    "- Delivered @NUM / @NUM carloads of @GOOD\n",
    "- Delivered @NUM / @NUM carloads of @GOOD to @CITY\n",
    "- Delivered @NUM / @NUM carloads of @GOOD from @CITY to @CITY\n",
    "- Picked up @NUM / @NUM carloads of @GOOD from @CITY\n",
    "- Delivered @NUM carloads of @GOOD (completed)\n",
    "- Delivered @NUM carloads of @GOOD to @CITY (completed)\n",
    "- Delivered @NUM carloads of @GOOD from @CITY to @CITY (completed)\n",
    "- Picked up @NUM carloads of @GOOD from @CITY (completed)\n",
    "Success! You amassed @DOLLAR in net worth.",
    "Failure. You failed to create @DOLLAR in net worth.",
    "Success! You bought @NUM% of your own stock.",
    "Failure. You failed to acquire @NUM% of your own stock.",
    "Success! You bought @NUM% of an opponent's stock.",
    "Failure. You failed to acquire @NUM% of an opponent's stock.",
    "Current net worth: @DOLLAR",
    "Current fastest avg. speed @NUM",
    "You own @NUM% of your own stock",
    "You own @NUM% of the stock of @PLAYERNAME",
    "You have bought out @NUM out of @NUM competitors.",
    // before and after a game
    "Starting cash: @DOLLAR\nStarting shares of stock: @NUM\nTrack Cost: @NUM%\nTrain Cost: @NUM%\nTrain Maintenance: @NUM%\nDelivery Revenue: @NUM%",
    "The file '@FILENAME' already exists.\nPress Ok to proceed, overwriting the file.",
    "Failed to load '@FILENAME'. The file type is incorrect.",
    "Failed to load '@FILENAME'. The file version is invalid.",
    "Failed to load '@FILENAME'. File version may be incorrect.",
    "Failed to save '@FILENAME'. File version may be incorrect.",
    "Upon your retirement you embark\non a new career as a @CAREER",
    "Objectives Score: @NUM",
    "Prestige Score: @NUM",
    "Net Worth Score: @NUM",
    "Total Score: @NUM",
    "@NUM. Empty",
    "@NUM. @PLAYERNAME - |@CAREER|(@NUM)",
    "The following goods are being picked up on your route but are not being delivered: |@GOODS|\n\n|This route may lose money. Are you sure you want to create this route?",
    "Grade: |@GRADE",
    "\"@FILENAME\" |Increase Elevation",
    "\"@FILENAME\" |Decrease Elevation",
    "\"@FILENAME\" |Reset Elevation",
    "Press pause button to resume play| (@FILENAME)",
    "@DOLLAR @PLAYERNAME",
    "Saved Games| (@FILENAME)",
    "Graphics Card Type|: @FILENAME",
    "Driver Version|: @FILENAME",
];

/// Texts remembered at once, twice over.
const MOST: usize = 20_000;

struct Tongue {
    editor: HashMap<&'static str, &'static str>,
    code: &'static str,
    /// The original's texts by the checksum of the English ones.
    texts: HashMap<u32, String>,
    /// Cities, engines and commands of the keyboard by their English names: the name here and its
    /// gender.
    names: HashMap<String, (String, &'static str)>,
    sentences: Vec<Sentence>,
    /// What stands before and after the city's name in those of places: "@CITY Cattle Farm".
    places: Vec<[(String, String); 2]>,
    /// Names by themselves in capitals, for a sentence in them.
    capitals: HashMap<String, String>,
}

struct Sentence {
    parts: Vec<Part>,
    capitals: bool,
}

enum Part {
    /// Letters, as they are and in capitals.
    Plain(String, String),
    /// A sign for how the original writes it, which our text has not.
    Style(&'static str),
    /// The name of a variable.
    Value(String),
    Next,
    Apart,
}

/// A piece of a sentence on its way to a translation.
#[derive(Clone, Default)]
struct Piece {
    /// The English one with marks for numbers and names: its key.
    key: String,
    /// The marks and what stands for them.
    marks: Vec<(String, String)>,
    /// How many of each kind: numbers, texts, names.
    count: [usize; 3],
    /// It has words, so it needs a translation.
    words: bool,
    /// The mark at which it ends for us.
    until: Option<String>,
    /// What stands before this piece.
    done: String,
}

impl Piece {
    fn mark(mut self, kind: usize, name: &str, shown: String) -> Self {
        let mark = format!("@{name}{}", self.count[kind]);
        self.count[kind] += 1;
        self.key += &mark;
        self.marks.push((mark, shown));
        self
    }

    fn word(mut self, s: &str) -> Self {
        self.key += s;
        self.words = true;
        self
    }

    /// "<color=#@RGB>" has a number too.
    fn style(mut self, t: &str) -> Self {
        let (before, after) = t.split_once("@RGB").map_or((t, None), |(a, b)| (a, Some(b)));
        self.key += before;
        let Some(after) = after else { return self };
        self = self.mark(0, "__NUM", String::new());
        self.key += after;
        self
    }
}

/// What was written lately, by its English, with None for what stays as it is; the older half goes
/// when there is too much.
#[derive(Default)]
struct Written([HashMap<String, Option<String>>; 2]);

impl Written {
    fn get(&mut self, s: &str, find: impl FnOnce() -> Option<String>) -> Option<String> {
        if let Some(t) = self.0[0].get(s) {
            return t.clone();
        }
        let t = self.0[1].remove(s).unwrap_or_else(find);
        if self.0[0].len() >= MOST {
            self.0[1] = std::mem::take(&mut self.0[0]);
        }
        // (it may come here once more)
        for (s, t) in t.iter().map(|t| (t.clone(), None)).chain([(s.into(), t.clone())]) {
            self.0[0].insert(s, t);
        }
        t
    }
}

thread_local! {
    /// None = English.
    static TONGUE: Cell<Option<&'static Tongue>> = const { Cell::new(None) };
    static WRITTEN: RefCell<Written> = RefCell::default();
    /// Cities of the map, for those the original has no name for.
    static CITIES: RefCell<HashSet<String>> = RefCell::default();
}

/// The language of this run: English, or with "/lang=DEU" after the program's name that one, when
/// the original has texts for it. (The original goes on to what its installer noted and to the
/// system's own, the original.)
pub fn start(install: &Path) {
    let args: Vec<String> = std::env::args().skip(1).map(|a| a.to_lowercase()).collect();
    let asked = args.iter().enumerate().find_map(|(i, a)| match a.as_str() {
        "--lang" => args.get(i + 1).map(String::as_str),
        a => a.trim_start_matches(['/', '-']).strip_prefix("lang="),
    });
    let code = asked.map(|a| LANGUAGES.iter().find(|l| l.0.eq_ignore_ascii_case(a) || l.1 == a).map_or("ENU", |l| l.0));
    speak(install, code.unwrap_or("ENU"));
}

/// From now on this thread writes in the language of that code.
pub fn speak(install: &Path, code: &str) {
    TONGUE.with(|t| t.set(Tongue::load(install, code).map(|t| &*Box::leak(Box::new(t)))));
    WRITTEN.take();
}

/// While it lives texts stand as they are written. For windows of our own, where words that the
/// original translates would stand among others that it does not know.
pub struct Plain(Option<&'static Tongue>);

pub fn plain() -> Plain {
    Plain(TONGUE.take())
}

impl Drop for Plain {
    fn drop(&mut self) {
        TONGUE.set(self.0);
    }
}

/// The cities of the map that is played.
pub fn cities<'a>(names: impl Iterator<Item = &'a String>) {
    CITIES.set(names.flat_map(|n| [n.clone(), n.to_uppercase()]).collect());
    WRITTEN.take();
}

/// The end of the names of the language's files.
pub fn code() -> &'static str {
    TONGUE.with(Cell::get).map_or("ENU", |t| t.code)
}

/// `s` in the player's language, `s` itself where the original has none for it. A text of several
/// lines may be several of the original's.
pub fn tr(s: &str) -> Cow<'_, str> {
    let Some(t) = TONGUE.with(Cell::get).filter(|_| s.len() > 1) else { return Cow::Borrowed(s) };
    if editor::active()
        && let Some(&label) = t.editor.get(s)
    {
        return Cow::Borrowed(label);
    }
    let lines = || {
        let all: Vec<_> = s.split('\n').map(|l| (l, t.whole(l))).collect();
        all.iter()
            .any(|l| l.1.is_some())
            .then(|| all.into_iter().map(|(l, own)| own.unwrap_or_else(|| l.into())).collect::<Vec<_>>().join("\n"))
    };
    let find = || t.whole(s).or_else(|| s.contains('\n').then(lines).flatten());
    WRITTEN.with(|w| w.borrow_mut().get(s, find)).map_or(Cow::Borrowed(s), Cow::Owned)
}

/// A part of a text that is in the player's language already: [`tr`] leaves it so.
pub fn done(part: &str) {
    if TONGUE.with(Cell::get).is_some() {
        WRITTEN.with(|w| w.borrow_mut().get(part, || None));
    }
}

/// A head and what stands under it, which may be one text of the original.
pub fn both(head: &str, under: &str) -> (String, String) {
    let one = TONGUE.with(Cell::get).and_then(|t| t.whole(&format!("{head}\n{under}")));
    one.and_then(|t| t.split_once('\n').map(|(a, b)| (a.into(), b.into()))).unwrap_or_else(|| (tr(head).into(), tr(under).into()))
}

/// The original's checksum: CRC-32 without the last turning over of its bits, of the text as
/// Windows-1252.
fn key(english: &str) -> u32 {
    let byte = |c: char| HIGH.iter().position(|h| *h == Some(c)).map_or(c as u8, |i| 0x80 + i as u8);
    english
        .chars()
        .fold(u32::MAX, |sum, c| (0..8).fold(sum ^ byte(c) as u32, |s, _| if s & 1 == 1 { s >> 1 ^ 0xEDB8_8320 } else { s >> 1 }))
}

/// A letter of the original's files (Windows-1252).
pub fn letter(b: u8) -> char {
    if (0x80..0xA0).contains(&b) { HIGH[b as usize - 0x80].unwrap_or(' ') } else { b as char }
}

/// A `str_XXX.STR`: "STBL", then at byte 16 how many texts, the length of the longest and the size
/// of the index; the index of checksum and number, and the texts in rooms of the longest one, each
/// after its length.
fn read_texts(raw: &[u8], texts: &mut HashMap<u32, String>) -> Option<()> {
    let n = |at: usize| Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?));
    let (count, longest, index) = (n(16)? as usize, n(20)? as usize, n(24)? as usize);
    for i in 0..count {
        let at = 28 + index + n(32 + 8 * i)? as usize * (longest + 4);
        let text = raw.get(at + 4..at + 4 + n(at)? as usize)?;
        texts.insert(n(28 + 8 * i)?, text.iter().map(|&b| letter(b)).collect());
    }
    Some(())
}

/// Takes a sentence apart at its variables, styles and signs.
fn apart(mut s: &'static str) -> Vec<Part> {
    let mut parts = Vec::new();
    // a new line at either end is only how the original puts texts together
    if let Some(rest) = s.strip_prefix('\n') {
        parts.push(Part::Style("\n"));
        s = rest;
    }
    let (body, end) = s.strip_suffix('\n').map_or((s, false), |b| (b, true));
    s = body;
    while let Some(c) = s.chars().next() {
        let style = c == '<' && !s.starts_with("<I>");
        let n = match c {
            '|' | '~' => 1,
            '<' if style => s.find('>').map_or(s.len(), |n| n + 1),
            '@' => s[1..].find(|c: char| !c.is_ascii_uppercase() && c != '_').map_or(s.len(), |n| n + 1),
            _ => s[1..].find(['@', '|', '~', '<']).map_or(s.len(), |n| n + 1),
        };
        parts.push(match c {
            '|' => Part::Next,
            '~' => Part::Apart,
            '<' if style => Part::Style(&s[..n]),
            '@' => Part::Value(s[1..n].into()),
            _ => Part::Plain(s[..n].into(), s[..n].to_uppercase()),
        });
        s = &s[n..];
    }
    if end {
        parts.push(Part::Style("\n"));
    }
    parts
}

/// Without the signs of the original's styles; "<I>" and "<BR/>" are ours too.
fn bare(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('<') {
        let end = rest[at..].find('>').map_or(rest.len(), |n| at + n + 1);
        out += &rest[..at];
        if matches!(&rest[at..end], "<I>" | "<BR/>") {
            out += &rest[at..end];
        }
        rest = &rest[end..];
    }
    out + rest
}

fn in_capitals(s: &str) -> bool {
    s.chars().any(char::is_uppercase) && !s.chars().any(char::is_lowercase)
}

/// A number, its digits in groups.
fn is_number(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    digits.starts_with(|c: char| c.is_ascii_digit())
        && digits.ends_with(|c: char| c.is_ascii_digit())
        && digits.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.')
}

impl Tongue {
    fn load(install: &Path, code: &str) -> Option<Self> {
        let (language, &(code, _)) = LANGUAGES[1..].iter().enumerate().find(|(_, l)| l.0 == code)?;
        let folder = Folder::new(install, "Assets/Localization");
        let (mut texts, mut names) = (HashMap::new(), HashMap::new());
        // what is laid over the install comes after it
        for dir in folder.all().iter().rev() {
            if let Ok(raw) = std::fs::read(dir.join(format!("str_{code}.STR"))) {
                read_texts(&raw, &mut texts);
            }
            for (file, each, tag, text) in
                [("Names", "TextKey", &["Tag"][..], "Text"), ("KeyMap", "Command", &["szName", "szContext"], "szDescription")]
            {
                let all = |code: &str| {
                    let of = |k: &XmlElement| {
                        let tag: Vec<_> = tag.iter().filter_map(|t| k.value(t)).map(str::to_lowercase).collect();
                        let gender = match k.value("Gender") {
                            Some("F") => "FEMALE",
                            Some("N") => "NEUTER",
                            _ => "MALE",
                        };
                        Some((tag, (k.value(text)?.to_string(), gender)))
                    };
                    listed(&dir.join(format!("{file}_{code}.xml")), each, of)
                };
                let own: HashMap<_, _> = all(code).into_iter().collect();
                names.extend(all("ENU").into_iter().filter_map(|(tag, (english, _))| Some((english, own.get(&tag)?.clone()))));
            }
        }
        // A missing language pack still falls back to English. Mods take precedence over our additions.
        if texts.is_empty() {
            return None;
        }
        setup::add(&mut texts, language);
        let xml = |name: &str| file(install, &format!("Assets/XML/{name}.xml"));
        let own = |k: &XmlElement| Some(k.text.trim().to_string()).filter(|t| !t.is_empty());
        let mut places = listed(&xml("RRT_Industries"), "szDisplayName", own);
        places.extend(listed(&xml("RRT_Depots"), "szStationName", own));
        places.extend(listed(&xml("RRT_Industries"), "RRTIndustry", |k| Some(format!("@CITY {}", k.value("szName")?))));
        // the longest first: a "Sugar Cane Farm" is no farm of "Sugar Cane"
        places.sort_by_key(|p| std::cmp::Reverse(p.len()));
        places.dedup();
        let makers = listed(&xml("RRT_Trains"), "szManufacturerName", own);
        let capitals = names.keys().chain(&makers).map(|n| (n.to_uppercase(), n.clone())).collect();
        let sentences =
            SENTENCES.iter().map(|s| Sentence { capitals: s.starts_with('^'), parts: apart(s.trim_start_matches('^')) }).collect();
        let around = |p: &String| p.split_once("@CITY").map(|(a, b)| [(a.into(), b.into()), (a.to_uppercase(), b.to_uppercase())]);
        let places = places.iter().filter_map(around).collect();
        Some(Self { code, editor: editor::dictionary(language), texts, names, sentences, places, capitals })
    }

    /// What `s` is here, when it is one text of the original.
    fn whole(&self, s: &str) -> Option<String> {
        if let Some(t) = self.number(s).or_else(|| self.of(s)) {
            return Some(t);
        }
        let mut found = None;
        for sentence in &self.sentences {
            if self.fit(&sentence.parts, s, Piece::default(), sentence.capitals, &mut |p| {
                found = self.finish(p).map(|p| p.done);
                found.is_some()
            }) {
                break;
            }
        }
        // a line in capitals stays so
        let line = |(k, t): (usize, &str)| if s.split('\n').nth(k).is_some_and(in_capitals) { t.to_uppercase() } else { t.into() };
        found.map(|t| t.trim_matches('\n').split('\n').enumerate().map(line).collect::<Vec<_>>().join("\n"))
    }

    /// A name, or a text without anything to fill in; also when the original has it only with a
    /// colon, in bold letters or both.
    fn of(&self, s: &str) -> Option<String> {
        if let Some((name, _)) = self.names.get(s) {
            return Some(name.clone());
        }
        let known = |s: &str| self.texts.get(&key(s)).map(|t| bare(t));
        let short = |t: String| t.trim_end_matches([' ', ':']).to_string();
        known(s)
            .or_else(|| known(&format!("<B>{s}</B>")))
            .or_else(|| known(&format!("{s}:")).or_else(|| known(&format!("<B>{s}:</B>"))).map(short))
            .or_else(|| s.strip_prefix("- ").and_then(|s| Some(format!("- {}", self.of(s)?))))
            .or_else(|| s.strip_suffix(':').and_then(|s| Some(self.names.get(s).map(|n| n.0.clone()).or_else(|| known(s))? + ":")))
            // the original forgets about lines in what it reads from files
            .or_else(|| {
                s.contains("<BR/>")
                    .then(|| {
                        self.of(s.replace("<BR/>", "").trim())
                            .or_else(|| self.of(&s.replace("<BR/>", " ").split_whitespace().collect::<Vec<_>>().join(" ")))
                    })
                    .flatten()
            })
            .or_else(|| {
                let core = s.trim_matches(' ');
                (core.len() < s.len()).then(|| Some(s.replacen(core, &self.of(core)?, 1))).flatten()
            })
    }

    /// "1,234.50" and "$1,234" with the signs of this language, an amount as Windows writes it.
    fn number(&self, s: &str) -> Option<String> {
        let own = |s: &str| {
            let thousands = if self.code == "FRA" { '\u{a0}' } else { '.' };
            s.chars()
                .map(|c| {
                    if c == ',' {
                        thousands
                    } else if c == '.' {
                        ','
                    } else {
                        c
                    }
                })
                .collect::<String>()
        };
        if is_number(s) {
            return Some(own(s));
        }
        let (loss, sum) = s.strip_prefix('(').and_then(|s| s.strip_suffix(')')).map_or(("", s), |s| ("-", s));
        let sign = crate::players::currency();
        let digits = sum.strip_prefix(&sign).filter(|d| is_number(d))?;
        Some(if self.code == "NLD" { format!("{sign} {loss}{}", own(digits)) } else { format!("{loss}{} {sign}", own(digits)) })
    }

    /// A name written in capitals as it is by itself.
    fn by_itself<'a>(&'a self, s: &'a str) -> &'a str {
        self.capitals.get(s).map_or(s, String::as_str)
    }

    fn name(&self, piece: Piece, kind: &str, s: &str) -> Piece {
        let known = self.names.get(self.by_itself(s));
        piece.mark(2, &format!("{kind}__{}", known.map_or("MALE", |n| n.1)), known.map_or(s, |n| &n.0).into())
    }

    /// Every way `s` can be the sentence of `parts`, until `then` takes one.
    fn fit(&self, parts: &[Part], s: &str, mut so: Piece, capitals: bool, then: &mut dyn FnMut(Piece) -> bool) -> bool {
        let Some((part, rest)) = parts.split_first() else { return s.is_empty() && then(so) };
        match part {
            Part::Plain(l, big) => {
                let Some(s) = s.strip_prefix(if capitals { big } else { l }) else { return false };
                so.key += l;
                so.words |= l.contains(char::is_alphabetic);
                self.fit(rest, s, so, capitals, then)
            }
            Part::Style(t) => self.fit(rest, s, so.style(t), capitals, then),
            Part::Next => self.finish(so).is_some_and(|so| self.fit(rest, s, so, capitals, then)),
            Part::Apart => {
                if !s.is_empty() {
                    return false;
                }
                let first = so.marks.len();
                for part in rest {
                    so = match part {
                        Part::Style(t) => so.style(t),
                        Part::Plain(t, _) => so.word(t),
                        Part::Value(v) if v == "PLAYERNAME" => so.mark(2, "PLAYERNAME__MALE", String::new()),
                        _ => so.mark(0, "__NUM", String::new()),
                    };
                }
                so.until = so.marks.get(first).map(|m| m.0.clone());
                then(so)
            }
            Part::Value(v) => {
                let follows = rest.iter().find_map(|p| match p {
                    Part::Plain(l, big) => Some(if capitals { big.as_str() } else { l }),
                    _ => None,
                });
                let ends = s.char_indices().map(|c| c.0).chain([s.len()]).filter(|&n| n > 0);
                for end in ends.filter(|&n| follows.map_or(n == s.len(), |f| s[n..].starts_with(f))) {
                    let (value, after) = s.split_at(end);
                    if value.contains('\n') {
                        return false;
                    }
                    if self.fill(v, value, &so, capitals, &mut |so| self.fit(rest, after, so, capitals, then)) {
                        return true;
                    }
                }
                false
            }
        }
    }

    /// Every way `value` can stand for that variable, until `then` takes one.
    fn fill(&self, variable: &str, value: &str, so: &Piece, capitals: bool, then: &mut dyn FnMut(Piece) -> bool) -> bool {
        let so = so.clone();
        match variable {
            "NUM" | "FLOAT" => is_number(value) && then(so.mark(0, "__NUM", self.number(value).unwrap_or_default())),
            "DOLLAR" => self.number(value).filter(|_| !is_number(value)).is_some_and(|own| then(so.mark(0, "__NUM", own))),
            "FILENAME" => then(so.mark(1, "FILENAME__STR", value.into())),
            "PLAYERNAME" => then(so.mark(2, "PLAYERNAME__MALE", value.into())),
            "TRAIN" => then(self.name(so, variable, value)),
            "CITY" => then(self.name(so, variable, value)),
            "GOODS" => {
                let all: Option<Vec<_>> = value.split(", ").map(|g| self.of(g)).collect();
                all.is_some_and(|all| then(Piece { done: so.done.clone() + &all.join(", "), ..so }))
            }
            "PLACE" => {
                let known = |city: &str| self.names.contains_key(self.by_itself(city)) || CITIES.with_borrow(|c| c.contains(city));
                let place = |[(a, b), big]: &[(String, String); 2]| {
                    let (before, after) = if capitals { (&big.0, &big.1) } else { (a, b) };
                    let city = value.strip_prefix(before.as_str())?.strip_suffix(after.as_str()).filter(|c| known(c))?;
                    Some(self.name(so.clone().word(a), "CITY", city).word(b))
                };
                known(value) && then(self.name(so.clone(), "CITY", value))
                    || self.places.iter().filter_map(place).any(&mut *then)
                    || then(so.word(value))
            }
            _ => then(so.clone().word(value)) || self.capitals.get(value).is_some_and(|v| then(so.word(v))),
        }
    }

    /// The piece in this language, ready for the next one; None when it has none.
    fn finish(&self, so: Piece) -> Option<Piece> {
        let mut own = match self.texts.get(&key(&so.key)) {
            Some(t) => t.clone(),
            None if so.words => return None,
            None => so.key,
        };
        if let Some(end) = so.until.and_then(|m| own.find(&m)) {
            own.truncate(end);
            if let Some(style) = own.rfind('<').filter(|&n| !own[n..].contains('>') || own.ends_with('>')) {
                own.truncate(style);
            }
        }
        let own = so.marks.iter().fold(bare(&own), |s, (mark, shown)| s.replacen(mark, shown, 1));
        Some(Piece { done: so.done + &own, ..Default::default() })
    }
}

/// `of` each element of that name in a file.
fn listed<T>(path: &Path, name: &str, of: impl Fn(&XmlElement) -> Option<T>) -> Vec<T> {
    let Ok(x) = read_xml(path) else { return Vec::new() };
    let mut found = Vec::new();
    x.tree.descendants(name, &mut found);
    found.into_iter().filter_map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::install_dir;

    #[test]
    fn the_checksum_is_the_originals() {
        assert_eq!([key("Terminal"), key("Track"), key("OK")], [0x89F2_88E8, 0xE8DD_285D, 0x28C9_26D2]);
    }

    #[test]
    #[ignore = "needs the original game"]
    fn every_sentence_has_its_translation() {
        // what stands for the variables that are words of the game, the longer names first
        const WORDS: [(&str, &str); 16] = [
            ("@INDUSTRYSIZE", "Small"),
            ("@INDUSTRY", "Steel Mill"),
            ("@GOODS", "Steel, Coal"),
            ("@GOOD", "Coal"),
            ("@DEPOT", "Terminal"),
            ("@CITYTYPE", "Town"),
            ("@CITY", "Chicago"),
            ("@TRAIN", "2-2-0 Planet"),
            ("@MANUFACTURER", "Alstom"),
            ("@PATENT", "Baldwin's Sand Box"),
            ("@MONTH", "May"),
            ("@CAREER", "Hobo"),
            ("@PLAYERNAME", "Jay Gould"),
            ("@FILENAME", "a"),
            ("@GRADE", "No Grade"),
            ("@NAMEDTRAINSUFFIX", "Flyer"),
        ];
        for (code, ..) in &LANGUAGES[1..] {
            speak(&install_dir(), code);
            let Some(t) = TONGUE.with(Cell::get) else { continue };
            let without = SENTENCES.iter().filter(|s| {
                let ours = bare(s.trim_matches('\n').split('~').next().unwrap()).replace('|', "");
                let filled = |place: &str| {
                    let s = WORDS.iter().fold(ours.replace("@PLACE", place), |s, (v, w)| s.replace(v, w));
                    let s = s.replace("@NUM", "7").replace("@FLOAT", "1.5").replace("@DOLLAR", "$1,000");
                    if ours.starts_with('^') { s[1..].to_uppercase() } else { s }
                };
                ["Chicago", "Dover Cattle Farm", "Chicago Steel Mill", "Dover Terminal"].iter().all(|p| t.whole(&filled(p)).is_none())
            });
            assert_eq!(without.collect::<Vec<_>>(), Vec::<&&str>::new(), "{code}");
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn our_own_windows_stay_as_they_are_written() {
        speak(&install_dir(), "DEU");
        {
            let _plain = plain();
            let _within = plain();
            assert_eq!(tr("Cancel"), "Cancel");
        }
        assert_eq!(tr("Cancel"), "Abbrechen");
    }

    #[test]
    #[ignore = "needs the original game"]
    fn a_text_is_found_by_what_it_was_made_from() {
        // names with their gender, in capitals; pieces; what we write apart from its end; numbers
        const GERMAN: [(&str, &str); 14] = [
            ("MAYOR OF COLOGNE SOLICITS RAILWAYS", "DER BÜRGERMEISTER VON KÖLN WIRBT EISENBAHNEN AN"),
            (
                "ALSTOM ANNOUNCES NEW ENGINE!\nThe 2-2-0 Planet: New king of the rails?",
                "ALSTOM KÜNDIGT NEUE LOKOMOTIVE AN!\nDie 2-2-0 Planet: Der neue König der Schiene?",
            ),
            ("Chicago now demands the following goods: Steel, Coal.", "Chicago verlangt jetzt die folgenden Güter: Stahl, Kohle."),
            ("Grade: Gentle Uphill", "Steigung:Leicht bergauf"),
            ("Upgrade to Terminal: ", "Upgrade auf Endbahnhof: "),
            ("1. Dover Terminal", "1. Dover Endbhf."),
            ("Dover-Chicago Steel Mill", "Dover-Die Stahlfabrik von Chicago"),
            ("Total Profit:", "Gesamtprofit:"),
            ("February, 1843", "Februar, 1843"),
            ("($5,000)", "-5.000 $"),
            ("1,234.5", "1.234,5"),
            ("Test mode: unlimited money", "Testmodus: unbegrenzt Geld"),
            ("Upperville Steel Mill", "Upperville Steel Mill"),
            ("Dover (Kent) Terminal", "Dover (Kent) Terminal"),
        ];
        const LOSS: &str = "($5,000)";
        for (code, texts) in [
            ("DEU", &GERMAN[..]),
            ("FRA", &[(LOSS, "-5\u{a0}000 $")]),
            ("NLD", &[(LOSS, "$ -5.000")]),
            ("ENU", &[(LOSS, LOSS), ("Dover Terminal", "Dover Terminal")]),
        ] {
            speak(&install_dir(), code);
            for (english, own) in texts {
                assert_eq!(tr(english), *own, "{code}");
            }
        }
        // a city that only this map has
        speak(&install_dir(), "DEU");
        cities([String::from("Upperville")].iter());
        assert_eq!(tr("Upperville Steel Mill"), "Die Stahlfabrik von Upperville");
        assert_eq!(both("Can't build Steel Mill here", "Industry already exists.").0, "Bau einer Stahlfabrik an diesem Ort nicht möglich");
    }
}
