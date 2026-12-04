//! Settings live in %APPDATA%\Lattice\config.toml. Missing keys fall back to defaults,
//! so a user's file only needs the lines they change.

use crate::layout::{Layout, ALL};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    ToggleEnabled,
    FocusNext,
    FocusPrev,
    SwapNext,
    SwapPrev,
    SetMaster,
    ShrinkMaster,
    GrowMaster,
    IncMasters,
    DecMasters,
    ToggleFloat,
    FloatAll,
    NextLayout,
    PrevLayout,
    MoveToPrevMonitor,
    MoveToNextMonitor,
    FocusPrevMonitor,
    FocusNextMonitor,
    Retile,
    SetLayout(Layout),
}

/// (config name, action, default combo, description for the cheat sheet)
pub const DEFAULT_KEYS: &[(&str, Action, &str)] = &[
    ("toggle_enabled", Action::ToggleEnabled, "Win+Alt+P"),
    ("focus_next", Action::FocusNext, "Win+Alt+J"),
    ("focus_prev", Action::FocusPrev, "Win+Alt+K"),
    ("swap_next", Action::SwapNext, "Win+Alt+Shift+J"),
    ("swap_prev", Action::SwapPrev, "Win+Alt+Shift+K"),
    ("set_master", Action::SetMaster, "Win+Alt+Enter"),
    ("shrink_master", Action::ShrinkMaster, "Win+Alt+H"),
    ("grow_master", Action::GrowMaster, "Win+Alt+L"),
    ("inc_masters", Action::IncMasters, "Win+Alt+I"),
    ("dec_masters", Action::DecMasters, "Win+Alt+D"),
    ("toggle_float", Action::ToggleFloat, "Win+Alt+F"),
    ("float_all", Action::FloatAll, "Win+Alt+Shift+F"),
    ("next_layout", Action::NextLayout, "Win+Alt+Backslash"),
    ("prev_layout", Action::PrevLayout, "Win+Alt+Shift+Backslash"),
    ("move_to_prev_monitor", Action::MoveToPrevMonitor, "Win+Alt+Shift+H"),
    ("move_to_next_monitor", Action::MoveToNextMonitor, "Win+Alt+Shift+L"),
    ("focus_prev_monitor", Action::FocusPrevMonitor, "Win+Alt+Ctrl+H"),
    ("focus_next_monitor", Action::FocusNextMonitor, "Win+Alt+Ctrl+L"),
    ("retile", Action::Retile, "Win+Alt+R"),
    ("layout_tile", Action::SetLayout(Layout::Tile), "Win+Alt+T"),
    ("layout_monocle", Action::SetLayout(Layout::Monocle), "Win+Alt+M"),
    ("layout_three_column", Action::SetLayout(Layout::ThreeColumn), "Win+Alt+C"),
    ("layout_spiral", Action::SetLayout(Layout::Spiral), "Win+Alt+S"),
    ("layout_spread", Action::SetLayout(Layout::Spread), ""),
    ("layout_stair", Action::SetLayout(Layout::Stair), ""),
    ("layout_quarter", Action::SetLayout(Layout::Quarter), "Win+Alt+Q"),
    ("layout_floating", Action::SetLayout(Layout::Floating), "Win+Alt+G"),
];

pub fn action_named(name: &str) -> Option<Action> {
    DEFAULT_KEYS.iter().find(|(n, _, _)| *n == name).map(|x| x.1)
}

pub const MOD_SHIFT: u8 = 1;
pub const MOD_CTRL: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_WIN: u8 = 8;

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub gap: i32,
    pub outer_gap: i32,
    pub master_ratio: f32,
    pub master_count: usize,
    pub default_layout: String,
    pub layouts: Vec<String>,
    pub new_window_as_master: bool,
    pub stair_step: i32,
    pub show_osd: bool,
    pub float_classes: Vec<String>,
    pub float_exes: Vec<String>,
    pub float_titles: Vec<String>,
    pub ignore_classes: Vec<String>,
    pub ignore_exes: Vec<String>,
    pub ignore_titles: Vec<String>,
    pub keys: HashMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            gap: 8,
            outer_gap: 8,
            master_ratio: 0.55,
            master_count: 1,
            default_layout: "tile".into(),
            layouts: ALL.iter().map(|l| l.id().to_string()).collect(),
            new_window_as_master: false,
            stair_step: 32,
            show_osd: true,
            float_classes: vec!["#32770".into(), "OperationStatusWindow".into()],
            float_exes: vec![],
            float_titles: vec![],
            ignore_classes: vec![],
            ignore_exes: vec![],
            ignore_titles: vec![],
            keys: HashMap::new(),
        }
    }
}

impl Config {
    pub fn cycle(&self) -> Vec<Layout> {
        let v: Vec<Layout> = self.layouts.iter().filter_map(|s| Layout::from_id(s)).collect();
        if v.is_empty() { ALL.to_vec() } else { v }
    }
    pub fn default_layout(&self) -> Layout {
        Layout::from_id(&self.default_layout).unwrap_or(Layout::Tile)
    }
    /// Final keymap: defaults, overridden by [keys]. An empty string unbinds.
    pub fn bindings(&self) -> (HashMap<(u8, u32), Action>, Vec<String>) {
        let mut map = HashMap::new();
        let mut errors = vec![];
        for (name, action, default) in DEFAULT_KEYS {
            let combo = self.keys.get(*name).map(|s| s.as_str()).unwrap_or(default);
            if combo.trim().is_empty() {
                continue;
            }
            match parse_combo(combo) {
                Some(k) => {
                    map.insert(k, *action);
                }
                None => errors.push(format!("{name} = \"{combo}\"")),
            }
        }
        for k in self.keys.keys() {
            if !DEFAULT_KEYS.iter().any(|(n, _, _)| n == k) {
                errors.push(format!("unknown action \"{k}\""));
            }
        }
        (map, errors)
    }
    pub fn combo_for(&self, name: &str) -> String {
        let d = DEFAULT_KEYS.iter().find(|(n, _, _)| *n == name).map(|x| x.2).unwrap_or("");
        self.keys.get(name).cloned().unwrap_or_else(|| d.to_string())
    }
}

pub fn parse_combo(s: &str) -> Option<(u8, u32)> {
    let mut mods = 0u8;
    let mut vk = None;
    for raw in s.split('+') {
        let t = raw.trim();
        // "Win+Alt++" style: a literal plus key.
        let t = if t.is_empty() { "plus" } else { t };
        match t.to_ascii_lowercase().as_str() {
            "shift" => mods |= MOD_SHIFT,
            "ctrl" | "control" => mods |= MOD_CTRL,
            "alt" => mods |= MOD_ALT,
            "win" | "meta" | "super" => mods |= MOD_WIN,
            key => {
                if vk.is_some() {
                    return None;
                }
                vk = Some(key_vk(key)?);
            }
        }
    }
    Some((mods, vk?))
}

fn key_vk(k: &str) -> Option<u32> {
    if k.len() == 1 {
        let c = k.as_bytes()[0].to_ascii_uppercase();
        if c.is_ascii_alphanumeric() {
            return Some(c as u32);
        }
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x6F + n);
        }
    }
    Some(match k {
        "enter" | "return" => 0x0D,
        "space" => 0x20,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "backslash" | "\\" => 0xDC,
        "comma" | "," => 0xBC,
        "period" | "." => 0xBE,
        "slash" | "/" => 0xBF,
        "semicolon" | ";" => 0xBA,
        "minus" | "-" => 0xBD,
        "equals" | "=" | "plus" => 0xBB,
        "leftbracket" | "[" => 0xDB,
        "rightbracket" | "]" => 0xDD,
        "quote" | "'" => 0xDE,
        "backtick" | "`" => 0xC0,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "insert" => 0x2D,
        "delete" => 0x2E,
        _ => return None,
    })
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Lattice")
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

/// Load the config, writing a commented template on first run.
/// Returns the config plus a human-readable error if the file didn't parse.
pub fn load() -> (Config, Option<String>) {
    let p = path();
    if !p.exists() {
        let _ = std::fs::create_dir_all(dir());
        let _ = std::fs::write(&p, TEMPLATE);
    }
    match std::fs::read_to_string(&p) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(format!("{}: {}", p.display(), e.message()))),
        },
        Err(_) => (Config::default(), None),
    }
}

const TEMPLATE: &str = r##"# Lattice settings. Save, then choose "Reload settings" from the tray menu.
# Anything you leave out uses the default shown here.

# Space between windows, and between windows and the screen edge (in 100%-scale pixels).
gap = 8
outer_gap = 8

# Share of the screen the master area takes (0.1 - 0.9), and how many windows it holds.
master_ratio = 0.55
master_count = 1

# Layout a monitor starts in, and the order Win+Alt+\ cycles through.
# Remove any you don't use.
default_layout = "tile"
layouts = ["tile", "monocle", "three_column", "spiral", "spread", "stair", "quarter", "floating"]

# Put new windows in the master slot instead of at the end of the stack.
new_window_as_master = false

# Offset between windows in the Stair layout.
stair_step = 32

# Show the layout name on screen when it changes.
show_osd = true

# Windows that should float (stay where you put them) instead of tiling.
# Classes are exact window class names; exes are file names like "calc.exe";
# titles match any part of the window title. Case doesn't matter for exes and titles.
float_classes = ["#32770", "OperationStatusWindow"]
float_exes = []
float_titles = []

# Windows Lattice should leave completely alone.
ignore_classes = []
ignore_exes = []
ignore_titles = []

# Keyboard shortcuts. Uncomment to change; set to "" to turn one off.
# Modifiers: Win, Alt, Ctrl, Shift. Keys: A-Z, 0-9, F1-F24, Enter, Space, Tab, Esc,
# Backspace, Backslash, Comma, Period, Slash, Semicolon, Minus, Equals,
# LeftBracket, RightBracket, Quote, Backtick, Left, Right, Up, Down, Home, End,
# PageUp, PageDown, Insert, Delete.
[keys]
# toggle_enabled = "Win+Alt+P"
# focus_next = "Win+Alt+J"
# focus_prev = "Win+Alt+K"
# swap_next = "Win+Alt+Shift+J"
# swap_prev = "Win+Alt+Shift+K"
# set_master = "Win+Alt+Enter"
# shrink_master = "Win+Alt+H"
# grow_master = "Win+Alt+L"
# inc_masters = "Win+Alt+I"
# dec_masters = "Win+Alt+D"
# toggle_float = "Win+Alt+F"
# float_all = "Win+Alt+Shift+F"
# next_layout = "Win+Alt+Backslash"
# prev_layout = "Win+Alt+Shift+Backslash"
# move_to_prev_monitor = "Win+Alt+Shift+H"
# move_to_next_monitor = "Win+Alt+Shift+L"
# focus_prev_monitor = "Win+Alt+Ctrl+H"
# focus_next_monitor = "Win+Alt+Ctrl+L"
# retile = "Win+Alt+R"
# layout_tile = "Win+Alt+T"
# layout_monocle = "Win+Alt+M"
# layout_three_column = "Win+Alt+C"
# layout_spiral = "Win+Alt+S"
# layout_spread = ""
# layout_stair = ""
# layout_quarter = "Win+Alt+Q"
# layout_floating = "Win+Alt+G"
"##;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn template_parses_and_binds() {
        let c: Config = toml::from_str(TEMPLATE).unwrap();
        let (m, e) = c.bindings();
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(m.get(&(MOD_WIN | MOD_ALT, 'J' as u32)), Some(&Action::FocusNext));
        assert_eq!(m.get(&(MOD_WIN | MOD_ALT | MOD_SHIFT, 0xDC)), Some(&Action::PrevLayout));
    }
}
