//! The keys by system, and the list the game shows (Cmd+/ on a Mac, Ctrl+/ elsewhere).
//!
//! On a Mac the Command key does what Ctrl does elsewhere, and the F keys (which there need
//! `fn`, and F11 belongs to the system) have Command twins. The F keys keep working.

use macroquad::input::KeyCode;
use std::collections::HashMap;

/// Running on macOS.
pub const MAC: bool = cfg!(target_os = "macos");

/// The key to hold for a shortcut, as written on the keyboard.
pub const MODIFIER: &str = if MAC { "Cmd" } else { "Ctrl" };

/// `(mac, elsewhere)`: whichever this system writes.
pub const fn by_system(mac: &'static str, other: &'static str) -> &'static str {
    if MAC { mac } else { other }
}

/// One line of the list: a heading (empty keys) or keys and what they do.
pub type Line = (&'static str, &'static str);

/// Every control of the game, for a Mac or for the rest.
pub fn list(mac: bool) -> Vec<Line> {
    let k = |m: &'static str, o: &'static str| if mac { m } else { o };
    vec![
        ("", "Camera"),
        ("W / S / A / D", "Move forward / back / left / right"),
        ("Arrows, screen edge", "Scroll the view (Shift: faster)"),
        ("Q / E", "Rotate left / right"),
        ("R / F", "Tilt toward overhead / horizon"),
        ("Z / X", "Zoom out / in"),
        ("N", "Face north"),
        ("Click compass", "Face north with the pointer"),
        ("Home, End, Page Up / Down", "Scroll slantwise"),
        (k("Option + Left / Right", "Ctrl + Left / Right"), "Rotate"),
        (k("Scroll (two fingers), Shift + X / Z", "Mouse wheel, Shift + X / Z"), "Zoom"),
        (k("Two-finger click drag", "Right or middle button drag"), "Rotate with the pointer"),
        (". / ,", "Next train / next station"),
        (k("Option + A", "Alt + A"), "Follow the selected train"),
        (k("Cmd + G", "Ctrl + G"), "List of cities"),
        (k("Cmd + 0", "Scroll Lock"), "Center the view"),
        (k("Cmd + F", "Ctrl + F"), "Toggle Free Camera"),
        ("Arrows, left button drag", "Move / turn in Free Camera"),
        ("", "Building"),
        (k("T / Option + D / B", "T / Alt + D / B"), "Track / double track / station"),
        (k("Option + R", "Alt + R"), "Buy a train"),
        ("1 2 3 4", "Station, track, train, signal"),
        ("+ / -  (Shift: faster)", "Raise or lower the track end"),
        (k("Return", "Enter"), "Put the track end back on the ground"),
        (k("Option + X / Z", "Alt + X / Z"), "Next / previous open end of track"),
        (k("Option + E  (Shift: back)", "Alt + E  (Shift: back)"), "Turn a free-standing station"),
        (k("Delete", "Delete, Backspace"), "Remove the selected train or track"),
        ("Space (hold)", "Hide trees and buildings"),
        ("Tab (hold)", "Show each railroad's track"),
        ("", "Game"),
        ("P", "Pause"),
        ("+ / -", "Increase / decrease game speed"),
        ("G", "Speed"),
        ("C", "Paint the selected train"),
        ("B / H  (train selected)", "Bell / whistle"),
        ("K / L  (auction)", "Raise the bid"),
        (k("Option + Q", "Alt + Q"), "Event log"),
        ("Esc", "Main menu"),
        ("", "Reports"),
        (k("Cmd + 1 ... Cmd + 4", "F1 ... F4"), "Finances, competition, goals, trains"),
        (k("Cmd + 5 ... Cmd + 7", "F5 ... F7"), "Goods, industries, patents"),
        ("", "Saving and settings"),
        (k("Cmd + S / Cmd + L", "Ctrl + S / Ctrl + L"), "Save / load a game"),
        (k("Cmd + Shift + S / L", "F9 / F12"), "Quick save / quick load"),
        (k("Cmd + ,", "Ctrl + O"), "Options"),
        (k("Cmd + Shift + 3", "Print Screen"), k("Picture of the screen (macOS)", "Picture of the screen")),
        (k("Cmd + Shift + A", "F8"), "Sound and music on or off"),
        (k("Cmd + Q", "Alt + F4"), "Quit the game"),
        (k("Cmd + /", "Ctrl + /"), "This list"),
        ("", "Extras: rules, reports and debug"),
        (k("Cmd + R", "Ctrl + R"), "Game rules"),
        (k("Cmd + B", "Ctrl + B"), "Report a bug"),
        (k("Cmd + Shift + K", "F10"), "Track follows the land: on or off"),
        (k("Cmd + D", "F11"), "Debug panel; again: track and routes"),
        (k("Cmd + Shift + M", "Ctrl + M"), "Debug panel open: +$1,000,000"),
        (k("Cmd + Shift + T", "Ctrl + T"), "Debug panel open: skip one minute"),
    ]
}

/// The commands behind the lines of [`list`] that name their keys, by what they do.
const BEHIND: [(&str, &[(KeyCode, bool)]); 44] = {
    use KeyCode::*;
    [
        ("Move forward / back / left / right", &[(F13, true), (F14, true), (F15, true), (F16, true)]),
        ("Rotate left / right", &[(F17, true), (F18, true)]),
        ("Tilt toward overhead / horizon", &[(F19, true), (F20, true)]),
        ("Zoom out / in", &[(F21, true), (F22, true)]),
        ("Face north", &[(N, false)]),
        ("Rotate", &[(F23, true), (F24, true)]),
        ("Scroll the view (Shift: faster)", &[(Left, true), (Right, true), (Up, true), (Down, true)]),
        ("Scroll slantwise", &[(Home, true), (End, true), (PageUp, true), (PageDown, true)]),
        ("Station, track, train, signal", &[(Key1, false), (Key2, false), (Key3, false), (Key4, false)]),
        ("Turn a free-standing station", &[(E, false), (E, true)]),
        ("Next / previous open end of track", &[(X, false), (Z, false)]),
        ("Raise the bid", &[(K, false), (L, false)]),
        ("Sound and music on or off", &[(F8, false)]),
        ("Track follows the land: on or off", &[(F10, false)]),
        ("Debug panel; again: track and routes", &[(F11, false)]),
        ("This list", &[(Slash, true)]),
        ("Report a bug", &[(B, true)]),
        ("Finances, competition, goals, trains", &[(F1, false), (F2, false), (F3, false), (F4, false)]),
        ("Goods, industries, patents", &[(F5, false), (F6, false), (F7, false)]),
        ("Main menu", &[(MENU, false)]),
        ("Put the track end back on the ground", &[(F20, false), (F21, false)]),
        ("Zoom", &[(F18, false), (F19, false)]),
        ("Remove the selected train or track", &[(Delete, false), (REMOVE, false)]),
        ("Next train / next station", &[(Period, false), (Comma, false)]),
        ("Follow the selected train", &[(A, false)]),
        ("List of cities", &[(G, true)]),
        ("Center the view", &[(ScrollLock, false)]),
        ("Toggle Free Camera", &[(F, true)]),
        ("Track / double track / station", &[(T, false), (D, false), (B, false)]),
        ("Buy a train", &[(R, false)]),
        ("Hide trees and buildings", &[(Space, false)]),
        ("Show each railroad's track", &[(Tab, false)]),
        ("Increase / decrease game speed", &[(Equal, true), (Minus, true)]),
        ("Debug panel open: +$1,000,000", &[(M, true)]),
        ("Debug panel open: skip one minute", &[(T, true)]),
        ("Raise or lower the track end", &[(Equal, false), (Minus, false)]),
        ("Pause", &[(P, false), (Pause, false)]),
        ("Speed", &[(G, false)]),
        ("Paint the selected train", &[(C, false)]),
        ("Bell / whistle", &[(BELL, false), (H, false)]),
        ("Event log", &[(Q, false)]),
        ("Save / load a game", &[(S, true), (L, true)]),
        ("Quick save / quick load", &[(F9, false), (F12, false)]),
        ("Options", &[(O, true)]),
    ]
};

/// What to press for a line of the list: as it says while its commands are on the keys an English
/// game starts with, else the keys they are on.
pub fn now(line: Line) -> String {
    let ids = BEHIND.iter().find(|b| b.0 == line.1).map_or(&[][..], |b| b.1);
    if ids.iter().all(|&(id, ctrl)| bound(id, ctrl) == Some(start(id, ctrl))) {
        return line.0.into();
    }
    let keys: Vec<_> = ids.iter().map(|&(id, ctrl)| display(bound(id, ctrl).unwrap_or(UNBOUND))).collect();
    if keys.iter().all(|key| key == "Unbound") { "Unbound".into() } else { keys.join(" / ") }
}

/// Where a key counts: the same one may do another thing elsewhere.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Global,
    /// A train is selected.
    Train,
    /// While laying track.
    Track,
    /// Active even before the start of a track has been chosen.
    Endpoint,
    /// In the hall where the engine is chosen.
    Roundhouse,
    /// Route planner, where Tab and Backspace have their own meanings.
    Route,
    /// Map speed changes yield to construction while adjusting elevation.
    Speed,
}

/// Commands that start on a key which another command or a dialog has too: the code knows them by
/// keys no keyboard sends.
pub const BELL: KeyCode = KeyCode::F13;
/// Raise and lower the track's end three times faster, nearer and farther: all with Shift.
pub const RAISE_FAST: [KeyCode; 2] = [KeyCode::F14, KeyCode::F15];
pub const LOWER_FAST: [KeyCode; 2] = [KeyCode::F16, KeyCode::F17];
pub const ZOOM: [KeyCode; 2] = [KeyCode::F18, KeyCode::F19];
/// The track's end back on the ground.
pub const LEVEL: [KeyCode; 2] = [KeyCode::F20, KeyCode::F21];
/// The second key that removes what is selected.
pub const REMOVE: KeyCode = KeyCode::F22;
/// The game menu, without what Escape does in a dialog.
pub const MENU: KeyCode = KeyCode::F23;
/// Takes the engine shown in the hall.
pub const SELECT: KeyCode = KeyCode::F24;

/// Camera commands use the second ID slot of F13–F24, leaving dialog keys independent.
pub const CAMERA_KEYS: [KeyCode; 12] = {
    use KeyCode::*;
    [W, S, A, D, Q, E, R, F, Z, X, Left, Right]
};
pub const CAMERA_IDS: [KeyCode; 12] = {
    use KeyCode::*;
    [F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24]
};

/// Stable XML name, display label, command ID, second ID slot and context.
pub const COMMANDS: [(&str, &str, KeyCode, bool, Place); 93] = {
    use KeyCode::*;
    use Place::*;
    [
        ("CameraForward", "Camera / Forward", F13, true, Global),
        ("CameraBackward", "Camera / Backward", F14, true, Global),
        ("CameraLeft", "Camera / Left", F15, true, Global),
        ("CameraRight", "Camera / Right", F16, true, Global),
        ("CameraRotateLeft", "Camera / Rotate Left", F17, true, Global),
        ("CameraRotateRight", "Camera / Rotate Right", F18, true, Global),
        ("CameraTiltUp", "Camera / Tilt Up", F19, true, Global),
        ("CameraTiltDown", "Camera / Tilt Down", F20, true, Global),
        ("CameraZoomOut", "Camera / Zoom Out", F21, true, Global),
        ("CameraZoomIn", "Camera / Zoom In", F22, true, Global),
        ("CameraNorth", "Camera / Face North", N, false, Global),
        ("PanLeft", "Pan / Left", Left, true, Global),
        ("PanRight", "Pan / Right", Right, true, Global),
        ("PanUp", "Pan / Forward", Up, true, Global),
        ("PanDown", "Pan / Backward", Down, true, Global),
        ("PanHome", "Pan / Forward Left", Home, true, Global),
        ("PanPageUp", "Pan / Forward Right", PageUp, true, Global),
        ("PanEnd", "Pan / Back Left", End, true, Global),
        ("PanPageDown", "Pan / Back Right", PageDown, true, Global),
        ("TurnLeft", "Rotate Left (Alternate)", F23, true, Global),
        ("TurnRight", "Rotate Right (Alternate)", F24, true, Global),
        ("ToolStation", "Station Tool", Key1, false, Global),
        ("ToolTrack", "Track Tool", Key2, false, Global),
        ("ToolTrain", "Train Tool", Key3, false, Global),
        ("ToolSignal", "Signal Tool", Key4, false, Global),
        ("TurnStation", "Turn Station", E, false, Global),
        ("TurnStationBack", "Turn Station Back", E, true, Global),
        ("NextEnd", "Next Track End", X, false, Endpoint),
        ("PreviousEnd", "Previous Track End", Z, false, Endpoint),
        ("BidSmall", "Bid +10,000", K, false, Global),
        ("BidLarge", "Bid +50,000", L, false, Global),
        ("ToggleSound", "Toggle Sound", F8, false, Global),
        ("ToggleRules", "Toggle Track Rules", F10, false, Global),
        ("ToggleDebug", "Toggle Debug Panel", F11, false, Global),
        ("ShowKeys", "Show Keyboard Help", Slash, true, Global),
        ("ReportBug", "Report a Bug", B, true, Global),
        ("RouteRemove", "Route / Remove Last Stop", Backspace, true, Route),
        ("RouteNext", "Route / Next Stop", Tab, true, Route),
        ("RouteFull", "Route / Wait Until Full", F, false, Route),
        ("Faster", "Increase Game Speed", Equal, true, Speed),
        ("Slower", "Decrease Game Speed", Minus, true, Speed),
        ("FasterPad", "Increase Speed (Keypad)", KpAdd, true, Speed),
        ("SlowerPad", "Decrease Speed (Keypad)", KpSubtract, true, Speed),
        ("DebugMoney", "Debug / Add Cash", M, true, Global),
        ("DebugMinute", "Debug / Skip One Minute", T, true, Global),
        ("ActivateBell", "Activate Train Bell", BELL, false, Train),
        ("ActivateHornOrWhistle", "Activate Train Horn/Whistle", H, false, Train),
        ("BuildDepot", "Build Depot", B, false, Global),
        ("BuyTrain", "Buy Train", R, false, Global),
        ("CustomizeSelectedTrain", "Customize Selected Train", C, false, Train),
        ("CycleGameSpeed", "Cycle Game Speed", G, false, Global),
        ("DecreaseTrackElevation", "Decrease Track Elevation", KpSubtract, false, Track),
        ("DecreaseTrackElevationAlternate", "Decrease Track Elevation (Alternate)", Minus, false, Track),
        ("DecreaseTrackElevationAlternateFast", "Decrease Track Elevation (Fast Mode Alternate)", LOWER_FAST[1], false, Track),
        ("DecreaseTrackElevationFast", "Decrease Track Elevation (Fast Mode)", LOWER_FAST[0], false, Track),
        ("DeleteSelectedObject", "Delete Selected Object", Delete, false, Global),
        ("DeleteSelectedObjectAlternate", "Delete Selected Object (Alternate)", REMOVE, false, Global),
        ("DoubleTrack", "Double Track", D, false, Global),
        ("ForceTrackColorCoding", "Force Track Color Coding", Tab, false, Global),
        ("HideClutter", "Hide Clutter", Space, false, Global),
        ("IncreaseTrackElevation", "Increase Track Elevation", KpAdd, false, Track),
        ("IncreaseTrackElevationAlternate", "Increase Track Elevation (Alternate)", Equal, false, Track),
        ("IncreaseTrackElevationAlternateFast", "Increase Track Elevation (Fast Mode Alternate)", RAISE_FAST[1], false, Track),
        ("IncreaseTrackElevationFast", "Increase Track Elevation (Fast Mode)", RAISE_FAST[0], false, Track),
        ("JumpToCity", "Jump To City", G, true, Global),
        ("LoadGame", "Load Game", L, true, Global),
        ("LockCameraToTrain", "Lock Camera To Train", A, false, Train),
        ("Pause", "Pause", P, false, Global),
        ("PauseAlternate", "Pause (Alternate)", KeyCode::Pause, false, Global),
        ("QuickLoad", "Quick Load", F12, false, Global),
        ("QuickSave", "Quick Save", F9, false, Global),
        ("ResetCameraPosition", "Reset Camera Position", ScrollLock, false, Global),
        ("ResetTrackElevation", "Reset Track Elevation", LEVEL[0], false, Track),
        ("ResetTrackElevationAlternate", "Reset Track Elevation (Alternate)", LEVEL[1], false, Track),
        ("SaveGame", "Save Game", S, true, Global),
        ("SelectCurrentRoundhouseTrain", "Select Current Roundhouse Train", SELECT, false, Roundhouse),
        ("SelectNextDepot", "Select Next Depot", Comma, false, Global),
        ("SelectNextTrain", "Select Next Train", Period, false, Global),
        ("ShowEventLog", "Show Event and Chat Log", Q, false, Global),
        ("TakeScreenShot", "Take Screenshot", PrintScreen, false, Global),
        ("ToggleBuildTrackScreen", "Toggle Build Track Screen", T, false, Global),
        ("ToggleCompetitionReport", "Toggle Competition Report", F2, false, Global),
        ("ToggleFinancialReport", "Toggle Financial Report", F1, false, Global),
        ("ToggleFlyingCamera", "Toggle Free Camera", F, true, Global),
        ("ToggleGameMenu", "Toggle Game Menu", MENU, false, Global),
        ("ToggleGoodsReport", "Toggle Goods Report", F5, false, Global),
        ("ToggleIndustriesReport", "Toggle Industries Report", F6, false, Global),
        ("ToggleOptionsScreen", "Toggle Options Screen", O, true, Global),
        ("TogglePatentsReport", "Toggle Patents Report", F7, false, Global),
        ("ToggleTrainsReport", "Toggle Trains Report", F4, false, Global),
        ("ToggleVictoryReport", "Toggle Victory Report", F3, false, Global),
        ("ZoomIn", "Zoom In", ZOOM[0], false, Global),
        ("ZoomOut", "Zoom Out", ZOOM[1], false, Global),
    ]
};

/// A key and what is held with it, all of it exactly.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chord {
    /// `Unknown`: none.
    pub key: KeyCode,
    /// Ctrl (Command on a Mac), Shift, Alt.
    pub held: [bool; 3],
}

/// Names of the keys in KeyMap.xml that are not just the letter, digit or F key; the first of a
/// key's names is the one written.
const NAMES: [(&str, KeyCode); 56] = {
    use KeyCode::*;
    [
        ("SystemRequest", PrintScreen),
        ("Print", PrintScreen),
        ("Left", Left),
        ("Right", Right),
        ("Up", Up),
        ("Down", Down),
        ("Space", Space),
        ("Tab", Tab),
        ("Return", Enter),
        ("Escape", Escape),
        ("Backspace", Backspace),
        ("Delete", Delete),
        ("Insert", Insert),
        ("Home", Home),
        ("End", End),
        ("PageUp", PageUp),
        ("Prior", PageUp),
        ("PageDown", PageDown),
        ("Next", PageDown),
        ("ScrollLock", ScrollLock),
        ("Pause", Pause),
        ("Greater", Period),
        ("Period", Period),
        ("Comma", Comma),
        ("Less", Comma),
        ("AsciiTilde", GraveAccent),
        ("Grave", GraveAccent),
        ("Question", Slash),
        ("Slash", Slash),
        ("Semicolon", Semicolon),
        ("Colon", Semicolon),
        ("QuoteDbl", Apostrophe),
        ("Apostrophe", Apostrophe),
        ("BracketLeft", LeftBracket),
        ("BracketRight", RightBracket),
        ("Bar", Backslash),
        ("BackSlash", Backslash),
        ("Backslash", Backslash),
        ("Plus", KpAdd),
        ("Equal", Equal),
        ("Minus", KpSubtract),
        ("Underscore", Minus),
        ("Multiply", KpMultiply),
        ("KP_Divide", KpDivide),
        ("KP_Decimal", KpDecimal),
        ("KP_0", Kp0),
        ("KP_1", Kp1),
        ("KP_2", Kp2),
        ("KP_3", Kp3),
        ("KP_4", Kp4),
        ("KP_5", Kp5),
        ("KP_6", Kp6),
        ("KP_7", Kp7),
        ("KP_8", Kp8),
        ("KP_9", Kp9),
        ("", KeyCode::Unknown),
    ]
};

const AZ: [KeyCode; 26] = {
    use KeyCode::*;
    [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z]
};
const DIGITS: [KeyCode; 10] = {
    use KeyCode::*;
    [Key0, Key1, Key2, Key3, Key4, Key5, Key6, Key7, Key8, Key9]
};
const FN: [KeyCode; 12] = {
    use KeyCode::*;
    [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12]
};

/// A key by its name in KeyMap.xml; no name = no key.
fn named(name: &str) -> Option<KeyCode> {
    if let [c] = name.as_bytes() {
        return match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => Some(AZ[(c - b'A') as usize]),
            c @ b'0'..=b'9' => Some(DIGITS[(c - b'0') as usize]),
            _ => None,
        };
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<usize>().ok()) {
        return FN.get(n.checked_sub(1)?).copied();
    }
    NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// The name of a key a command can be put on.
pub fn name(k: KeyCode) -> Option<String> {
    let at = |list: &[KeyCode]| list.iter().position(|&x| x == k);
    at(&AZ)
        .map(|i| ((b'A' + i as u8) as char).to_string())
        .or(at(&DIGITS).map(|i| i.to_string()))
        .or(at(&FN).map(|i| format!("F{}", i + 1)))
        .or(NAMES.iter().find(|n| n.1 == k).map(|n| n.0.to_string()))
}

/// A key with what is held, as the original writes it: a sign by itself, others by
/// name; with no key yet, what is held.
pub fn shown(c: Chord) -> String {
    let mut out = String::new();
    for (on, name) in c.held.into_iter().zip([MODIFIER, "Shift_Left", "Alt_Left"]) {
        if on {
            out += name;
            out.push('+');
        }
    }
    match c.key {
        KeyCode::Enter => out + "Enter",
        KeyCode::KpAdd => out + "+",
        KeyCode::KpSubtract => out + "-",
        KeyCode::KpMultiply => out + "*",
        KeyCode::Slash | KeyCode::KpDivide => out + "/",
        KeyCode::KpDecimal => out + ".",
        k => out + &name(k).unwrap_or_default(),
    }
}

pub fn display(c: Chord) -> String {
    if c == UNBOUND {
        return "Unbound".into();
    }
    let mut label = shown(c).replace("Shift_Left", "Shift").replace("Alt_Left", by_system("Option", "Alt"));
    if c.key == KeyCode::Unknown {
        label.push('…');
    }
    label
}

/// Commands moved from where they start, by the code's key and Ctrl.
type Bindings = HashMap<(KeyCode, bool), Chord>;

/// What the command the code knows by `id` and `ctrl` starts on.
fn start(id: KeyCode, ctrl: bool) -> Chord {
    use KeyCode::*;
    if ctrl {
        if let Some(i) = CAMERA_IDS.iter().position(|&k| k == id) {
            let rotate = i >= 10;
            return Chord { key: CAMERA_KEYS[i], held: [rotate && !MAC, false, rotate && MAC] };
        }
        if matches!(id, Left | Right | Up | Down | Home | PageUp | End | PageDown | Equal | Minus | KpAdd | KpSubtract | Backspace | Tab) {
            return Chord { key: id, held: [false; 3] };
        }
    }
    if id == E || matches!(id, X | Z) && !ctrl {
        return Chord { key: id, held: [false, ctrl, true] };
    }
    let key = match id {
        BELL => B,
        F14 => KpAdd,
        F15 => Equal,
        F16 => KpSubtract,
        F17 => Minus,
        F18 => X,
        F19 => Z,
        F20 => Enter,
        F21 | REMOVE => Backspace,
        MENU => Escape,
        SELECT => Enter,
        k => k,
    };
    let shift = MAC && ctrl && matches!(id, M | T) || RAISE_FAST.contains(&id) || LOWER_FAST.contains(&id) || ZOOM.contains(&id);
    Chord { key, held: [ctrl, shift, matches!(id, A | D | Q | R)] }
}

/// Keep the existing camera layout as the internal baseline for saved editor maps.
/// The original layout leaves the ten new movement commands available to bind.
fn original() -> Bindings {
    use KeyCode::*;
    let mut bindings = Bindings::new();
    for &id in &CAMERA_IDS[..10] {
        bindings.insert((id, true), UNBOUND);
    }
    for key in [A, D, Q, R, E, X, Z] {
        bindings.insert((key, false), Chord { key, held: [false; 3] });
    }
    bindings.insert((E, true), Chord { key: E, held: [false, true, false] });
    bindings
}

#[derive(Clone, PartialEq, Debug)]
struct Profile {
    left_hand: bool,
    bindings: Bindings,
}

impl Profile {
    fn load(xml: &str) -> Self {
        let left_hand = xml.contains("<LeftHandCamera>true</LeftHandCamera>");
        Self { left_hand, bindings: read_layout(xml, left_hand) }
    }

    fn xml(&self) -> String {
        write_layout(&self.bindings, self.left_hand)
    }
}

#[cfg(test)]
fn read(xml: &str) -> Bindings {
    read_layout(xml, true)
}

fn read_layout(xml: &str, left_hand: bool) -> Bindings {
    let field = |b: &str, tag: &str| Some(b.split_once(&format!("<{tag}>"))?.1.split_once("</")?.0.trim().to_string());
    let mut out = if left_hand { Bindings::new() } else { original() };
    let mut present = std::collections::HashSet::new();
    let legacy = left_hand && !xml.contains("<LeftHandCamera>true</LeftHandCamera>");
    for b in xml.split("<Command>").skip(1) {
        let (Some(name), Some(key)) = (field(b, "szName"), field(b, "szKey")) else { continue };
        let Some(&(_, _, id, ctrl, _)) = COMMANDS.iter().find(|c| c.0 == name) else { continue };
        present.insert((id, ctrl));
        let held = |tag| field(b, tag).is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let new = named(&key).map(|key| Chord { key, held: ["bCtrl", "bShift", "bAlt"].map(held) });
        if let Some(c) = new {
            if c == start(id, ctrl) {
                out.remove(&(id, ctrl));
            } else {
                out.insert((id, ctrl), c);
            }
        }
    }
    // Resolve old defaults only after reading all custom shortcuts, regardless of XML order.
    if legacy {
        for id in [KeyCode::A, KeyCode::D, KeyCode::Q, KeyCode::R] {
            let old = Chord { key: id, held: [false; 3] };
            let new = start(id, false);
            if out.get(&(id, false)).is_some_and(|&c| c != old) {
                continue;
            }
            out.remove(&(id, false));
            // Roundhouse commands never run on the map.
            let taken = |chord| {
                COMMANDS
                    .iter()
                    .any(|&(_, _, key, ctrl, place)| overlaps(Place::Global, place, chord) && out.get(&(key, ctrl)) == Some(&chord))
            };
            if taken(new) {
                let fallback = if taken(old) { KeyCode::Unknown } else { id };
                out.insert((id, false), Chord { key: fallback, ..old });
            }
        }
    }
    // An older file may already use a new shortcut. Keep the user's assignment.
    for &(_, _, id, ctrl, context) in &COMMANDS {
        let default = out.get(&(id, ctrl)).copied().unwrap_or_else(|| start(id, ctrl));
        if !present.contains(&(id, ctrl))
            && default != UNBOUND
            && COMMANDS.iter().any(|&(_, _, k, c, other)| {
                (k, c) != (id, ctrl) && commands_overlap((id, ctrl, context), (k, c, other), default) && out.get(&(k, c)) == Some(&default)
            })
        {
            out.insert((id, ctrl), UNBOUND);
        }
    }
    // Older editors wrote every binding, including defaults. Resolve a route shortcut
    // that could steal Delete even when both commands were present in the file.
    for route in [(KeyCode::Tab, true), (KeyCode::F, false)] {
        for delete in [(KeyCode::Delete, false), (REMOVE, false)] {
            let binding = |(key, ctrl)| out.get(&(key, ctrl)).copied().unwrap_or_else(|| start(key, ctrl));
            let chord = binding(route);
            if chord != UNBOUND && chord == binding(delete) {
                let clear = if out.contains_key(&delete) { route } else { delete };
                if out.contains_key(&route) && out.contains_key(&delete) {
                    eprintln!("Keyboard conflict on {}. Keeping Delete Selected Object.", display(chord));
                }
                out.insert(clear, UNBOUND);
            }
        }
    }
    out
}

#[cfg(test)]
fn write(map: &Bindings) -> String {
    write_layout(map, true)
}

fn write_layout(map: &Bindings, left_hand: bool) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\"?>\n<KeyMap>\n\t<KeyMapVersion>2</KeyMapVersion>\n\t<LeftHandCamera>{left_hand}</LeftHandCamera>\n\t<Commands>\n"
    );
    for (command, about, id, ctrl, place) in COMMANDS {
        let c = map.get(&(id, ctrl)).copied().unwrap_or(start(id, ctrl));
        let (key, [ctrl, shift, alt]) = (name(c.key).unwrap_or_default(), c.held);
        out += &format!(
            "\t\t<Command>\n\t\t\t<szName>{command}</szName>\n\t\t\t<szDescription>{about}</szDescription>\n\t\t\t<szContext>{place:?}</szContext>\n\t\t\t<KeySequence>\n\t\t\t\t<szKey>{key}</szKey>\n\t\t\t\t<bShift>{shift}</bShift>\n\t\t\t\t<bCtrl>{ctrl}</bCtrl>\n\t\t\t\t<bAlt>{alt}</bAlt>\n\t\t\t</KeySequence>\n\t\t</Command>\n"
        );
    }
    out + "\t</Commands>\n</KeyMap>\n"
}

fn dir() -> std::path::PathBuf {
    crate::health::reports_dir().parent().map(|d| d.to_path_buf()).unwrap_or_default()
}

/// KeyMap.xml in our folder, else the original's own one.
fn stored() -> Profile {
    let theirs = dir().parent().map(|d| d.join("My Games/Sid Meier's Railroads!"));
    [Some(dir()), theirs]
        .into_iter()
        .flatten()
        .find_map(|d| std::fs::read_to_string(d.join("KeyMap.xml")).ok())
        .map_or_else(|| first(false), |x| Profile::load(&x))
}

/// The keys the original begins with in the player's language; [`COMMANDS`] has the English ones.
/// Those of the Mac version move F9, F12 and Delete to where ours are not.
fn first(left_hand: bool) -> Profile {
    let install = crate::world::install_dir();
    let name = format!("Assets/Localization/KeyMap_{}.xml", crate::lang::code());
    let xml = if crate::locate::mac_version(&install) {
        Vec::new()
    } else {
        std::fs::read(crate::files::file(&install, &name)).unwrap_or_default()
    };
    Profile { left_hand, bindings: read_layout(&String::from_utf8_lossy(&xml), left_hand) }
}

fn map() -> std::sync::MutexGuard<'static, Profile> {
    static MAP: std::sync::LazyLock<std::sync::Mutex<Profile>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(stored()));
    MAP.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn left_hand() -> bool {
    map().left_hand
}

pub fn choose_layout(left_hand: bool) {
    *map() = first(left_hand);
}

/// The key a command is on, by the one the code knows it by; None when no command goes by it.
pub fn bound(id: KeyCode, ctrl: bool) -> Option<Chord> {
    let known = COMMANDS.iter().any(|c| (c.2, c.3) == (id, ctrl));
    known.then(|| map().bindings.get(&(id, ctrl)).copied().unwrap_or(start(id, ctrl)))
}

/// How a command's key is shown.
pub fn label(id: KeyCode, ctrl: bool) -> String {
    bound(id, ctrl).map(shown).unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrackStage {
    Off,
    ChoosingStart,
    Laying,
}

impl TrackStage {
    pub fn allows_speed(self, ctrl: bool) -> bool {
        self != Self::Laying || ctrl
    }
}

/// Does a command that counts everywhere have this key?
pub fn in_use(c: Chord) -> bool {
    occupied(c, false, TrackStage::Off)
}

pub fn occupied(c: Chord, train: bool, track: TrackStage) -> bool {
    occupied_in(&map().bindings, c, train, track)
}

fn occupied_in(map: &Bindings, c: Chord, train: bool, track: TrackStage) -> bool {
    COMMANDS.iter().any(|&(_, _, id, ctrl, place)| {
        (place == Place::Global
            || place == Place::Speed && track.allows_speed(c.held[0])
            || train && place == Place::Train
            || track == TrackStage::Laying && place == Place::Track
            || track != TrackStage::Off && place == Place::Endpoint)
            && map.get(&(id, ctrl)).copied().unwrap_or_else(|| start(id, ctrl)) == c
    })
}

/// Main-keyboard + is Shift+Equal. A custom binding takes priority over this
/// alias and over the original Ctrl shortcuts for changing speed while building.
pub fn speed_alias(c: Chord, train: bool, track: TrackStage) -> bool {
    speed_alias_in(&map().bindings, c, train, track)
}

fn speed_alias_in(map: &Bindings, c: Chord, train: bool, track: TrackStage) -> bool {
    let ctrl = c.held[0];
    let plus = c.key == KeyCode::Equal && c.held == [false, true, false];
    let default = start(c.key, true);
    (ctrl || plus)
        && track.allows_speed(ctrl)
        && map.get(&(c.key, true)).copied().unwrap_or(default) == default
        && !occupied_in(map, c, train, track)
}

/// These shortcuts are handled outside the editable command table. They must
/// keep the chord for the whole hold, even after the initial press.
pub fn camera_alias(c: Chord, cmd: bool, on_map: bool, reports: bool) -> bool {
    use KeyCode::*;
    let [ctrl, shift, _] = c.held;
    on_map && ctrl && c.key == R
        || cmd
            && match c.key {
                Key0 => on_map && !shift,
                Key1 | Key2 | Key3 | Key4 | Key5 | Key6 | Key7 => reports && !shift,
                Comma => on_map,
                D => !shift,
                S | L => on_map && shift,
                A | K => shift,
                _ => false,
            }
}

/// Shift accelerates camera movement. The original pan keys also accept Ctrl or Cmd.
/// Give explicit shortcuts (including alternate rotation) priority over acceleration.
pub fn camera_modifiers(id: KeyCode, binding: Chord, mods: [bool; 3], claimed: impl FnOnce(Chord) -> bool) -> bool {
    use KeyCode::*;
    let pan = matches!(id, Up | Down | Left | Right | Home | End | PageUp | PageDown);
    let accelerate = pan && (mods[0] || mods[1]) && !mods[2] || matches!(id, F13 | F14 | F15 | F16) && mods == [false, true, false];
    mods == binding.held || binding.held == [false; 3] && accelerate && !claimed(Chord { held: mods, ..binding })
}

pub fn help_footer(binding: Option<Chord>) -> String {
    let action = match binding.filter(|c| c.key != KeyCode::Unknown) {
        Some(c) => format!("Esc, a click or {}", display(c)),
        None => "Esc or a click".into(),
    };
    format!("{action} closes. On a Mac the F keys work with fn too.")
}

/// The route planner also uses both map deletion commands when a stop is selected.
/// Remove Last Stop deliberately shares Backspace with Delete Selected Object.
fn commands_overlap(a: (KeyCode, bool, Place), b: (KeyCode, bool, Place), chord: Chord) -> bool {
    let selected = |command| matches!(command, (KeyCode::Delete | REMOVE, false, Place::Global));
    let route = |(id, _, place)| place == Place::Route && id != KeyCode::Backspace;
    overlaps(a.2, b.2, chord) || selected(a) && route(b) || selected(b) && route(a)
}

/// Map actions overlap with selected trains and track tools. Roundhouse input is separate.
fn overlaps(a: Place, b: Place, chord: Chord) -> bool {
    use Place::*;
    match (a, b) {
        (Roundhouse | Route, _) | (_, Roundhouse | Route) => a == b,
        (Speed, Track) | (Track, Speed) => chord.held[0],
        _ => true,
    }
}

pub fn default_for(i: usize) -> Chord {
    let (_, _, id, ctrl, _) = COMMANDS[i];
    first(left_hand()).bindings.get(&(id, ctrl)).copied().unwrap_or_else(|| start(id, ctrl))
}

fn conflicts(map: &Bindings, i: usize, new: Chord) -> Vec<usize> {
    let (_, _, id, ctrl, place) = COMMANDS[i];
    let binding = |k, c| map.get(&(k, c)).copied().unwrap_or_else(|| start(k, c));
    if new.key == KeyCode::Unknown || binding(id, ctrl) == new {
        return Vec::new();
    }
    COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(j, &(_, _, k, c, context))| {
            // The bell and depot intentionally share B when using their defaults.
            let shared = !ctrl && !c && matches!((id, k), (BELL, KeyCode::B) | (KeyCode::B, BELL)) && new == start(BELL, false);
            (i != j && !shared && commands_overlap((id, ctrl, place), (k, c, context), new) && binding(k, c) == new).then_some(j)
        })
        .collect()
}

pub fn taken(i: usize, new: Chord) -> Vec<usize> {
    conflicts(&map().bindings, i, new)
}

fn replace(map: &mut Bindings, i: usize, new: Chord) {
    for j in conflicts(map, i, new) {
        map.insert((COMMANDS[j].2, COMMANDS[j].3), UNBOUND);
    }
    map.insert((COMMANDS[i].2, COMMANDS[i].3), new);
}

pub const UNBOUND: Chord = Chord { key: KeyCode::Unknown, held: [false; 3] };

pub fn assign(i: usize, new: Chord) {
    replace(&mut map().bindings, i, new);
}

/// Every command back on its first key.
pub fn reset() {
    choose_layout(left_hand());
}

/// Forget changes that were not kept.
pub fn restore() {
    *map() = stored();
}

/// Keep the changes, in our own KeyMap.xml.
pub fn save() -> std::io::Result<()> {
    let map = map().clone();
    if map != stored() {
        std::fs::create_dir_all(dir())?;
        let path = dir().join("KeyMap.xml");
        let tmp = path.with_extension("xml.tmp");
        std::fs::write(&tmp, map.xml())?;
        std::fs::rename(tmp, path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the original game"]
    fn a_key_map_moves_only_what_it_changes() {
        let command = |name: &str, key: &str, ctrl: bool| {
            format!(
                "<Command><szName>{name}</szName><KeySequence><szKey>{key}</szKey><bShift>false</bShift><bCtrl>{ctrl}</bCtrl></KeySequence></Command>"
            )
        };
        let mut map = read(
            &[
                command("BuyTrain", "Y", false),
                command("CycleGameSpeed", "G", false),
                command("JumpToCity", "J", true),
                command("Pause", "K", true),
            ]
            .concat(),
        );
        assert_eq!(map.len(), 3);
        let on = |key, held| Chord { key, held };
        let ctrl = [true, false, false];
        assert_eq!((map[&(KeyCode::R, false)], map[&(KeyCode::G, true)]), (on(KeyCode::Y, [false; 3]), on(KeyCode::J, ctrl)));
        assert_eq!(map[&(KeyCode::P, false)], on(KeyCode::K, ctrl), "Ctrl where there was none");
        map.insert((KeyCode::S, true), on(KeyCode::Period, [false, true, true]));
        map.insert((KeyCode::T, false), on(KeyCode::Unknown, [false; 3]));
        assert_eq!(read(&write(&map)), map, "written and read back");
        for (command, _, id, ctrl, _) in COMMANDS {
            assert!(name(start(id, ctrl).key).is_some(), "{command}");
        }
        let install = crate::world::install_dir();
        let theirs = std::fs::read_to_string(install.join("Assets/Localization/KeyMap_ENU.xml"));
        if let Some(xml) = theirs.ok().filter(|_| !crate::locate::mac_version(&install)) {
            assert!(read(&xml).is_empty(), "the original's own map is our default: {:?}", read(&xml));
        }
    }

    #[test]
    fn layouts_keep_their_commands_and_customizations_after_reload() {
        use KeyCode::*;
        let classic = Profile::load("");
        assert!(!classic.left_hand);
        for key in [A, D, Q, R, E, X, Z] {
            assert_eq!(classic.bindings[&(key, false)], Chord { key, held: [false; 3] });
        }
        assert_eq!(classic.bindings[&(E, true)].held, [false, true, false]);
        for &id in &CAMERA_IDS[..10] {
            assert_eq!(classic.bindings[&(id, true)], UNBOUND);
        }
        assert_eq!(Profile::load(&classic.xml()), classic);
        let old = Profile::load("<Command><szName>Pause</szName><szKey>Q</szKey></Command>");
        assert_eq!(old.bindings[&(Q, false)], UNBOUND);
        assert_eq!(old.bindings[&(P, false)].key, Q);
        let mut left = Profile::load(&write(&Bindings::new()));
        assert!(left.left_hand && left.bindings.is_empty());
        left.bindings.insert((F13, true), UNBOUND);
        assert_eq!(Profile::load(&left.xml()), left);
        let mut custom = classic;
        custom.bindings.remove(&(F13, true));
        assert_eq!(Profile::load(&custom.xml()), custom);
    }

    #[test]
    fn custom_alt_shortcuts_take_priority() {
        let pause = "<Command><szName>Pause</szName><szKey>Q</szKey><bAlt>true</bAlt></Command>";
        let log = "<Command><szName>ShowEventLog</szName><szKey>Q</szKey></Command>";
        let alt = |key| Chord { key, held: [false, false, true] };
        for xml in [format!("{pause}{log}"), format!("{log}{pause}")] {
            let map = read(&xml);
            assert_eq!(map[&(KeyCode::P, false)], alt(KeyCode::Q));
            assert_eq!(map[&(KeyCode::Q, false)], Chord { key: KeyCode::Q, held: [false; 3] });
            assert_eq!(read(&write(&map)), map);
        }
        let hall = "<Command><szName>SelectCurrentRoundhouseTrain</szName><szKey>Q</szKey><bAlt>true</bAlt></Command>";
        let map = read(&format!("{hall}{log}"));
        assert_eq!(map[&(SELECT, false)], alt(KeyCode::Q));
        assert!(!map.contains_key(&(KeyCode::Q, false)));
        assert!(!map.contains_key(&(KeyCode::F17, true)));

        let map = read("<Command><szName>LockCameraToTrain</szName><szKey>E</szKey><bAlt>true</bAlt></Command>");
        assert_eq!(map[&(KeyCode::E, false)], UNBOUND);
        assert!(!map.contains_key(&(KeyCode::E, true)), "reverse rotation stays bound");
        assert_eq!(map[&(KeyCode::A, false)], alt(KeyCode::E));

        let map = read("<Command><szName>IncreaseTrackElevation</szName><szKey>X</szKey><bAlt>true</bAlt></Command>");
        assert_eq!(map[&(KeyCode::X, false)], UNBOUND);
        assert!(!map.contains_key(&(KeyCode::Z, false)));
        assert_eq!(map[&(KeyCode::KpAdd, false)], alt(KeyCode::X));
    }

    #[test]
    fn editing_reassigns_only_conflicting_chords_and_persists_clears() {
        let index = |name| COMMANDS.iter().position(|c| c.0 == name).unwrap();
        let mut map = Bindings::new();
        let q = Chord { key: KeyCode::Q, held: [false; 3] };
        let north = index("CameraNorth");
        assert_eq!(conflicts(&map, north, q), [index("CameraRotateLeft")]);
        replace(&mut map, north, q);
        assert_eq!(map[&(KeyCode::F17, true)], UNBOUND);
        assert_eq!(read(&write(&map)), map);
        replace(&mut map, north, UNBOUND);
        assert_eq!(read(&write(&map)), map);
        let legacy = read("<Command><szName>Pause</szName><szKey>W</szKey></Command>");
        assert_eq!(legacy[&(KeyCode::F13, true)], UNBOUND);
        assert_eq!(legacy[&(KeyCode::P, false)].key, KeyCode::W);
    }

    #[test]
    fn camera_acceleration_yields_to_active_shortcuts() {
        use KeyCode::*;
        use TrackStage::*;
        let mut map = Bindings::new();
        let ctrl = [true, false, false];
        let shift = [false, true, false];
        let active = |map: &Bindings, id, mods, stage| camera_modifiers(id, start(id, true), mods, |c| occupied_in(map, c, false, stage));
        assert!(active(&map, Up, ctrl, Off));
        assert!(active(&map, Down, ctrl, Off));
        for id in [F21, F22] {
            // Clearing the alternate zoom chord must not leave Shift+X/Z active.
            assert!(!camera_modifiers(id, start(id, true), shift, |_| false));
        }
        map.insert((P, false), Chord { key: Up, held: ctrl });
        assert!(!active(&map, Up, ctrl, Off));
        let turn = start(F23, true).held;
        assert!(active(&map, F23, turn, Off));
        assert!(!active(&map, Left, turn, Off));
        map.insert((Equal, true), Chord { key: W, held: shift });
        assert!(!active(&map, F13, shift, ChoosingStart));
        assert!(active(&map, F13, shift, Laying));
        assert!(occupied_in(&map, start(X, false), false, ChoosingStart));
    }

    #[test]
    fn main_keyboard_plus_respects_track_elevation_and_remapping() {
        use KeyCode::*;
        use TrackStage::*;
        let plus = Chord { key: Equal, held: [false, true, false] };
        let mut map = Bindings::new();
        assert!(speed_alias_in(&map, plus, false, Off));
        assert!(speed_alias_in(&map, plus, false, ChoosingStart));
        assert!(!speed_alias_in(&map, plus, false, Laying));
        assert_eq!(start(RAISE_FAST[1], false), plus);
        assert!(speed_alias_in(&map, Chord { held: [true, false, false], ..plus }, false, Laying));
        map.insert((P, false), plus);
        assert!(!speed_alias_in(&map, plus, false, Off));
        map.clear();
        for binding in [UNBOUND, start(J, false)] {
            map.insert((Equal, true), binding);
            assert!(!speed_alias_in(&map, plus, false, Off));
        }
    }

    #[test]
    fn route_keys_cannot_mask_selected_stop_deletion() {
        let index = |name| COMMANDS.iter().position(|c| c.0 == name).unwrap();
        for action in ["RouteNext", "RouteFull"] {
            for delete in ["DeleteSelectedObject", "DeleteSelectedObjectAlternate"] {
                let mut map = Bindings::new();
                let (_, _, key, ctrl, _) = COMMANDS[index(delete)];
                let chord = start(key, ctrl);
                assert!(conflicts(&map, index(action), chord).contains(&index(delete)));
                replace(&mut map, index(action), chord);
                assert_eq!(map[&(key, ctrl)], UNBOUND);
                assert!(conflicts(&map, index(delete), chord).contains(&index(action)));
                assert_eq!(read(&write(&map)), map);
            }
        }
        let mut map = Bindings::new();
        replace(&mut map, index("RouteRemove"), start(KeyCode::Delete, false));
        assert!(!map.contains_key(&(KeyCode::Delete, false)));
    }

    #[test]
    fn saved_route_conflicts_keep_custom_keys_and_shared_backspace() {
        use KeyCode::*;
        for route in [(Tab, true), (F, false)] {
            let delete = (Delete, false);
            let mut map = Bindings::from([(route, start(Delete, false))]);
            let loaded = read(&write(&map));
            assert_eq!(loaded[&delete], UNBOUND);
            assert_eq!(loaded[&route], start(Delete, false));
            map = Bindings::from([(delete, start(route.0, route.1))]);
            let loaded = read(&write(&map));
            assert_eq!(loaded[&route], UNBOUND);
            assert_eq!(loaded[&delete], map[&delete]);
            map = Bindings::from([(delete, start(J, false)), (route, start(J, false))]);
            let loaded = read(&write(&map));
            assert_eq!(loaded[&route], UNBOUND);
            assert_eq!(loaded[&delete], start(J, false));
            assert!(!loaded.contains_key(&(Backspace, true)));
            assert!(!loaded.contains_key(&(REMOVE, false)));
        }
    }

    #[test]
    fn held_pan_yields_to_command_aliases() {
        use KeyCode::*;
        let pan = |key, cmd| camera_modifiers(Up, start(key, false), [true, false, false], |c| camera_alias(c, cmd, true, true));
        for _ in 0..3 {
            assert!(!pan(Key0, true));
            assert!(!pan(Key5, true));
            assert!(pan(Key0, false));
            assert!(pan(Up, true));
        }
    }

    #[test]
    fn help_footer_uses_the_current_shortcut() {
        assert!(help_footer(Some(start(KeyCode::Slash, true))).contains("+/ closes"));
        assert!(help_footer(Some(start(KeyCode::J, false))).starts_with("Esc, a click or J closes"));
        assert!(help_footer(Some(UNBOUND)).starts_with("Esc or a click closes"));
    }

    #[test]
    fn endpoint_and_report_shortcuts_cannot_shadow_other_actions() {
        let index = |name| COMMANDS.iter().position(|c| c.0 == name).unwrap();
        let mut map = Bindings::new();
        let speed = index("Faster");
        let equal = start(KeyCode::Equal, true);
        assert!(conflicts(&map, index("NextEnd"), equal).contains(&speed));
        assert!(!overlaps(Place::Speed, Place::Track, equal));
        let modified = Chord { held: [true, false, false], ..equal };
        replace(&mut map, speed, modified);
        assert!(conflicts(&map, index("NextEnd"), modified).contains(&speed));
        assert!(conflicts(&map, index("IncreaseTrackElevation"), modified).contains(&speed));
        let b = start(BELL, false);
        let report = index("ReportBug");
        assert_eq!(conflicts(&map, report, b), [index("ActivateBell"), index("BuildDepot")]);
        replace(&mut map, report, b);
        assert_eq!(map[&(BELL, false)], UNBOUND);
        assert_eq!(map[&(KeyCode::B, false)], UNBOUND);
        replace(&mut map, index("BuildDepot"), b);
        assert!(conflicts(&map, index("ActivateBell"), b).is_empty());
    }

    #[test]
    fn command_ids_are_unique_and_defaults_round_trip() {
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for (name, _, id, ctrl, _) in COMMANDS {
            assert!(ids.insert((id, ctrl)) && names.insert(name), "{name}");
            let key = start(id, ctrl).key;
            assert_eq!(named(&super::name(key).unwrap()), Some(key));
        }
        assert!(read(&write(&Bindings::new())).is_empty());
    }

    #[test]
    fn legacy_defaults_move_but_new_assignments_survive() {
        for id in [KeyCode::A, KeyCode::D, KeyCode::Q, KeyCode::R] {
            assert_eq!(start(id, false).held, [false, false, true]);
            let map = Bindings::from([((id, false), Chord { key: id, held: [false; 3] })]);
            let saved = write(&map);
            assert_eq!(read(&saved), map);
            assert!(read(&saved.replace("<LeftHandCamera>true</LeftHandCamera>", "")).is_empty());
        }
    }

    #[test]
    fn free_camera_keeps_its_saved_command_name() {
        let xml = "<Command><szName>ToggleFlyingCamera</szName><szKey>J</szKey><bCtrl>true</bCtrl></Command>";
        let map = read(xml);
        assert_eq!(map[&(KeyCode::F, true)], Chord { key: KeyCode::J, held: [true, false, false] });
        let xml = write(&map);
        assert!(xml.contains("<szName>ToggleFlyingCamera</szName>"));
        assert!(xml.contains("<szDescription>Toggle Free Camera</szDescription>"));
        assert_eq!(read(&xml), map);
        assert!(list(false).contains(&("Ctrl + F", "Toggle Free Camera")));
        assert!(list(true).contains(&("Cmd + F", "Toggle Free Camera")));
    }

    #[test]
    fn keys_are_shown_as_the_original_does() {
        let of = |key, held| shown(Chord { key, held });
        assert_eq!(of(KeyCode::G, [true, false, false]).replace(MODIFIER, "Ctrl"), "Ctrl+G");
        assert_eq!(of(KeyCode::X, [false, true, false]), "Shift_Left+X");
        assert_eq!(of(KeyCode::Enter, [false, true, true]), "Shift_Left+Alt_Left+Enter");
        assert_eq!((of(KeyCode::KpAdd, [false; 3]), of(KeyCode::Equal, [false; 3])), ("+".into(), "Equal".into()));
    }

    #[test]
    fn mac_list_has_no_keys_of_other_systems() {
        assert_eq!(list(true).len(), list(false).len());
        assert!(BEHIND.iter().all(|b| list(false).iter().any(|l| l.1 == b.0)));
        for (keys, _) in list(true) {
            assert!(!keys.contains("Ctrl") && !keys.starts_with('F') && !keys.contains("Scroll Lock"), "{keys}");
        }
    }
}
