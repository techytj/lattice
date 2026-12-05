//! Settings live in %APPDATA%\Lattice\config.toml. The Settings window writes it;
//! it can also be edited by hand. Missing keys fall back to defaults.

use crate::layout::{Layout, ALL};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Apps the launch shortcuts open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaunchApp {
    Email,
    Browser,
    Explorer,
    Cmd,
    PowerShell,
}

/// An app shortcut you add yourself in Settings → Apps.
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CustomApp {
    pub name: String,
    /// An exe, shortcut (.lnk), script, folder, file or URL.
    pub path: String,
    pub args: String,
    pub keys: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// true = restart, false = shut down.
    Power(bool),
    Launch(LaunchApp),
    /// Index into `Config::apps`.
    LaunchCustom(u16),
    ToggleEnabled,
    OpenSettings,
    FocusNext,
    FocusPrev,
    Focus(Dir),
    Move(Dir),
    SwapNext,
    SwapPrev,
    SetMaster,
    GrowWidth,
    ShrinkWidth,
    GrowHeight,
    ShrinkHeight,
    IncMasters,
    DecMasters,
    ToggleFloat,
    CloseWindow,
    Minimize,
    ToggleMaximize,
    ToggleFullscreen,
    RestoreWindow,
    KillWindow,
    WindowMenu,
    MouseToFocus,
    MouseToCenter,
    MoveToMonitor(Dir),
    CycleAppWindows(bool),
    TaskView,
    GoToDesktop(u8),
    NextDesktop,
    PrevDesktop,
    FloatAll,
    NextLayout,
    PrevLayout,
    Rotate,
    RotatePart,
    MoveToPrevMonitor,
    MoveToNextMonitor,
    FocusPrevMonitor,
    FocusNextMonitor,
    Retile,
    SetLayout(Layout),
}

pub struct ActionInfo {
    pub name: &'static str,
    pub action: Action,
    pub label: &'static str,
    pub group: &'static str,
    /// Defaults mirror the Krohnkite setup this was modelled on (Meta → Win).
    pub defaults: &'static [&'static str],
}

macro_rules! a {
    ($n:expr, $a:expr, $l:expr, $g:expr, [$($d:expr),*]) => {
        ActionInfo { name: $n, action: $a, label: $l, group: $g, defaults: &[$($d),*] }
    };
}

pub const ACTIONS: &[ActionInfo] = &[
    a!("focus_left", Action::Focus(Dir::Left), "Focus left", "Focus", ["Win+Left", "Win+Alt+Left"]),
    a!("focus_right", Action::Focus(Dir::Right), "Focus right", "Focus", ["Win+Right", "Win+Alt+Right"]),
    a!("focus_up", Action::Focus(Dir::Up), "Focus up", "Focus", ["Win+Up", "Win+Alt+Up"]),
    a!("focus_down", Action::Focus(Dir::Down), "Focus down", "Focus", ["Win+Down", "Win+Alt+Down"]),
    a!("focus_next", Action::FocusNext, "Focus next", "Focus", []),
    a!("focus_prev", Action::FocusPrev, "Focus previous", "Focus", []),
    a!("focus_prev_monitor", Action::FocusPrevMonitor, "Focus previous monitor", "Focus", ["Ctrl+Alt+Shift+Tab"]),
    a!("focus_next_monitor", Action::FocusNextMonitor, "Focus next monitor", "Focus", ["Ctrl+Alt+Tab"]),
    a!("move_left", Action::Move(Dir::Left), "Move left", "Move", ["Win+Shift+Left"]),
    a!("move_right", Action::Move(Dir::Right), "Move right", "Move", ["Win+Shift+Right"]),
    a!("move_up", Action::Move(Dir::Up), "Move up / previous", "Move", ["Win+Shift+Up"]),
    a!("move_down", Action::Move(Dir::Down), "Move down / next", "Move", ["Win+Shift+Down"]),
    a!("swap_next", Action::SwapNext, "Swap with next", "Move", []),
    a!("swap_prev", Action::SwapPrev, "Swap with previous", "Move", []),
    a!("set_master", Action::SetMaster, "Make master", "Move", []),
    a!("move_to_prev_monitor", Action::MoveToPrevMonitor, "Send to previous monitor", "Move", []),
    a!("move_to_next_monitor", Action::MoveToNextMonitor, "Send to next monitor", "Move", []),
    a!("monitor_left", Action::MoveToMonitor(Dir::Left), "Send to monitor on the left", "Move", ["Win+Ctrl+Shift+Left"]),
    a!("monitor_right", Action::MoveToMonitor(Dir::Right), "Send to monitor on the right", "Move", ["Win+Ctrl+Shift+Right"]),
    a!("monitor_up", Action::MoveToMonitor(Dir::Up), "Send to monitor above", "Move", ["Win+Ctrl+Shift+Up"]),
    a!("monitor_down", Action::MoveToMonitor(Dir::Down), "Send to monitor below", "Move", ["Win+Ctrl+Shift+Down"]),
    a!("grow_width", Action::GrowWidth, "Grow width", "Resize", ["Win+Equals"]),
    a!("shrink_width", Action::ShrinkWidth, "Shrink width", "Resize", ["Win+Minus"]),
    a!("grow_height", Action::GrowHeight, "Grow height", "Resize", ["Win+Shift+Equals"]),
    a!("shrink_height", Action::ShrinkHeight, "Shrink height", "Resize", ["Win+Shift+Minus"]),
    a!("inc_masters", Action::IncMasters, "More windows in master", "Resize", []),
    a!("dec_masters", Action::DecMasters, "Fewer windows in master", "Resize", []),
    a!("next_layout", Action::NextLayout, "Next layout", "Layout", ["Win+Backslash"]),
    a!("prev_layout", Action::PrevLayout, "Previous layout", "Layout", ["Win+Shift+Backslash"]),
    a!("rotate", Action::Rotate, "Rotate layout", "Layout", []),
    a!("rotate_part", Action::RotatePart, "Rotate part", "Layout", ["Win+J"]),
    a!("toggle_float", Action::ToggleFloat, "Float / tile window", "Layout", ["Win+T"]),
    a!("float_all", Action::FloatAll, "Float / tile all", "Layout", []),
    a!("layout_btree", Action::SetLayout(Layout::BTree), "BTree", "Layout", []),
    a!("layout_columns", Action::SetLayout(Layout::Columns), "Columns", "Layout", []),
    a!("layout_tile", Action::SetLayout(Layout::Tile), "Tile", "Layout", []),
    a!("layout_monocle", Action::SetLayout(Layout::Monocle), "Monocle", "Layout", []),
    a!("layout_three_column", Action::SetLayout(Layout::ThreeColumn), "Three Column", "Layout", []),
    a!("layout_spiral", Action::SetLayout(Layout::Spiral), "Spiral", "Layout", []),
    a!("layout_spread", Action::SetLayout(Layout::Spread), "Spread", "Layout", []),
    a!("layout_stair", Action::SetLayout(Layout::Stair), "Stair", "Layout", []),
    a!("layout_quarter", Action::SetLayout(Layout::Quarter), "Quarter", "Layout", []),
    a!("layout_floating", Action::SetLayout(Layout::Floating), "Floating", "Layout", []),
    a!("close_window", Action::CloseWindow, "Close window", "Window", ["Win+W", "Win+Q"]),
    a!("minimize", Action::Minimize, "Minimise", "Window", ["Win+M"]),
    a!("maximize", Action::ToggleMaximize, "Maximise / restore", "Window", ["Win+Alt+F"]),
    a!("fullscreen", Action::ToggleFullscreen, "Full screen", "Window", ["Win+F"]),
    a!("restore", Action::RestoreWindow, "Restore (un-maximise, or bring back last minimised)", "Window", ["Win+Backspace"]),
    a!("kill_window", Action::KillWindow, "Force-quit app (end task)", "Window", ["Win+Ctrl+Esc"]),
    a!("window_menu", Action::WindowMenu, "Window menu", "Window", ["Alt+F3"]),
    a!("app_next", Action::CycleAppWindows(true), "Next window of this app", "Window", ["Alt+Backtick", "Win+Backtick"]),
    a!("app_prev", Action::CycleAppWindows(false), "Previous window of this app", "Window", ["Alt+Shift+Backtick", "Win+Shift+Backtick"]),
    a!("mouse_to_focus", Action::MouseToFocus, "Pointer to focused window", "Window", ["Win+F5"]),
    a!("mouse_to_center", Action::MouseToCenter, "Pointer to centre of screen", "Window", ["Win+F6"]),
    a!("overview", Action::TaskView, "Overview (Task View)", "Desktops", ["Win+G", "Win+F9", "Win+F10"]),
    a!("next_desktop", Action::NextDesktop, "Next desktop", "Desktops", ["Win+Tab"]),
    a!("prev_desktop", Action::PrevDesktop, "Previous desktop", "Desktops", ["Win+Shift+Tab"]),
    a!("desktop_1", Action::GoToDesktop(1), "Go to desktop 1", "Desktops", ["Win+1"]),
    a!("desktop_2", Action::GoToDesktop(2), "Go to desktop 2", "Desktops", ["Win+2"]),
    a!("desktop_3", Action::GoToDesktop(3), "Go to desktop 3", "Desktops", ["Win+3"]),
    a!("desktop_4", Action::GoToDesktop(4), "Go to desktop 4", "Desktops", ["Win+4"]),
    a!("desktop_5", Action::GoToDesktop(5), "Go to desktop 5", "Desktops", ["Win+5"]),
    a!("desktop_6", Action::GoToDesktop(6), "Go to desktop 6", "Desktops", ["Win+6"]),
    a!("desktop_7", Action::GoToDesktop(7), "Go to desktop 7", "Desktops", ["Win+7"]),
    a!("desktop_8", Action::GoToDesktop(8), "Go to desktop 8", "Desktops", ["Win+8"]),
    a!("desktop_9", Action::GoToDesktop(9), "Go to desktop 9", "Desktops", ["Win+9"]),
    a!("desktop_10", Action::GoToDesktop(10), "Go to desktop 10", "Desktops", ["Win+0"]),
    a!("launch_email", Action::Launch(LaunchApp::Email), "Open email (your default mail app)", "Apps", ["Win+Shift+M"]),
    a!("launch_browser", Action::Launch(LaunchApp::Browser), "Open web browser (your default browser)", "Apps", ["Win+Shift+B"]),
    a!("launch_explorer", Action::Launch(LaunchApp::Explorer), "Open File Explorer", "Apps", ["Win+E"]),
    a!("launch_powershell", Action::Launch(LaunchApp::PowerShell), "Open PowerShell", "Apps", ["Win+Enter"]),
    a!("launch_cmd", Action::Launch(LaunchApp::Cmd), "Open Command Prompt", "Apps", ["Win+Alt+Enter"]),
    a!("shutdown", Action::Power(false), "Shut down the PC", "Power", ["Win+Alt+Delete"]),
    a!("restart", Action::Power(true), "Restart the PC", "Power", ["Win+Alt+Shift+Delete"]),
    a!("toggle_enabled", Action::ToggleEnabled, "Pause / resume Lattice", "Lattice", ["Win+Alt+P"]),
    a!("open_settings", Action::OpenSettings, "Open settings", "Lattice", []),
    a!("retile", Action::Retile, "Re-scan and retile", "Lattice", []),
];

pub fn action_named(name: &str) -> Option<Action> {
    ACTIONS.iter().find(|a| a.name == name).map(|a| a.action)
}

pub const MOD_SHIFT: u8 = 1;
pub const MOD_CTRL: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_WIN: u8 = 8;

/// A key setting may be one combo or a list of them.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum Combos {
    One(String),
    Many(Vec<String>),
}

impl Combos {
    pub fn list(&self) -> Vec<String> {
        match self {
            Combos::One(s) => vec![s.clone()],
            Combos::Many(v) => v.clone(),
        }
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect()
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Space between neighbouring windows (100%-scale pixels).
    pub gap: i32,
    pub gap_top: i32,
    pub gap_bottom: i32,
    pub gap_left: i32,
    pub gap_right: i32,
    pub sole_window_no_gaps: bool,
    pub master_ratio: f32,
    pub master_count: usize,
    pub default_layout: String,
    /// Layouts the next/previous-layout keys cycle through, in order.
    pub layouts: Vec<String>,
    /// Use a different layout when a monitor holds this many tiled windows ("6" = 6 or more).
    pub count_layouts: BTreeMap<String, String>,
    /// Columns layout: 0 = new windows join the focused column (Krohnkite);
    /// N = open up to N columns, then add to the shortest one.
    pub columns_count: usize,
    /// "last", "first" or "second".
    pub new_window_position: String,
    pub stair_step: i32,
    pub show_osd: bool,
    /// "off", "shortcuts" or "always".
    pub mouse_follows_focus: String,
    pub focus_crosses_monitors: bool,
    pub layout_per_desktop: bool,
    pub float_dialogs: bool,
    /// Ask before the shut down / restart shortcuts act.
    pub confirm_power: bool,
    /// Draw a coloured frame around the focused window.
    pub border: bool,
    /// Its thickness in pixels at 100% scaling.
    pub border_width: i32,
    /// "accent" (the Windows accent colour) or "#rrggbb".
    pub border_color: String,
    pub float_classes: Vec<String>,
    pub float_exes: Vec<String>,
    pub float_titles: Vec<String>,
    pub ignore_classes: Vec<String>,
    pub ignore_exes: Vec<String>,
    pub ignore_titles: Vec<String>,
    pub keys: BTreeMap<String, Combos>,
    /// Your own app shortcuts.
    pub apps: Vec<CustomApp>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            gap: 5,
            gap_top: 5,
            gap_bottom: 5,
            gap_left: 5,
            gap_right: 5,
            sole_window_no_gaps: false,
            master_ratio: 0.55,
            master_count: 1,
            default_layout: "btree".into(),
            layouts: vec!["btree".into(), "columns".into(), "floating".into()],
            count_layouts: BTreeMap::new(),
            columns_count: 0,
            new_window_position: "last".into(),
            stair_step: 32,
            show_osd: true,
            mouse_follows_focus: "shortcuts".into(),
            focus_crosses_monitors: true,
            layout_per_desktop: true,
            float_dialogs: true,
            confirm_power: true,
            border: true,
            border_width: 3,
            border_color: "accent".into(),
            float_classes: vec!["OperationStatusWindow".into()],
            float_exes: vec![],
            float_titles: vec![],
            ignore_classes: vec![],
            ignore_exes: vec![],
            ignore_titles: vec![],
            keys: BTreeMap::new(),
            apps: vec![],
        }
    }
}

impl Config {
    pub fn cycle(&self) -> Vec<Layout> {
        let v: Vec<Layout> = self.layouts.iter().filter_map(|s| Layout::from_id(s)).collect();
        if v.is_empty() { ALL.to_vec() } else { v }
    }
    pub fn default_layout(&self) -> Layout {
        Layout::from_id(&self.default_layout).unwrap_or(Layout::BTree)
    }
    pub fn layout_for_count(&self, n: usize) -> Option<Layout> {
        let key = if n >= 6 { "6".to_string() } else { n.to_string() };
        self.count_layouts.get(&key).and_then(|s| Layout::from_id(s))
    }
    /// Combos for an action: the user's if set, else the defaults.
    pub fn combos_for(&self, name: &str) -> Vec<String> {
        match self.keys.get(name) {
            Some(c) => c.list(),
            None => ACTIONS
                .iter()
                .find(|a| a.name == name)
                .map(|a| a.defaults.iter().map(|s| s.to_string()).collect())
                .unwrap_or_default(),
        }
    }
    /// Final keymap plus a list of problems (bad syntax, reserved combos).
    pub fn bindings(&self) -> (BTreeMap<(u8, u32), Action>, Vec<String>) {
        let mut map = BTreeMap::new();
        let mut errors = vec![];
        for info in ACTIONS {
            for combo in self.combos_for(info.name) {
                match parse_combo(&combo) {
                    Some(k) => {
                        if let Err(e) = check_combo(k.0, k.1) {
                            errors.push(format!("{} = \"{combo}\": {e}", info.name));
                        } else {
                            map.insert(k, info.action);
                        }
                    }
                    None => errors.push(format!("{} = \"{combo}\": not understood", info.name)),
                }
            }
        }
        for (i, app) in self.apps.iter().enumerate().take(u16::MAX as usize) {
            let label = if app.name.trim().is_empty() { "app" } else { app.name.trim() };
            for combo in app.keys.iter().filter(|c| !c.trim().is_empty()) {
                match parse_combo(combo) {
                    Some(k) => match check_combo(k.0, k.1) {
                        Err(e) => errors.push(format!("{label} = \"{combo}\": {e}")),
                        Ok(()) => {
                            map.insert(k, Action::LaunchCustom(i as u16));
                        }
                    },
                    None => errors.push(format!("{label} = \"{combo}\": not understood")),
                }
            }
        }
        for k in self.keys.keys() {
            if !ACTIONS.iter().any(|a| a.name == k) {
                errors.push(format!("unknown action \"{k}\""));
            }
        }
        (map, errors)
    }
    /// Keep values in sane ranges whatever the file says.
    pub fn sanitize(&mut self) {
        self.master_ratio = self.master_ratio.clamp(0.1, 0.9);
        for g in [&mut self.gap, &mut self.gap_top, &mut self.gap_bottom, &mut self.gap_left, &mut self.gap_right] {
            *g = (*g).clamp(0, 200);
        }
        self.stair_step = self.stair_step.clamp(4, 200);
        self.columns_count = self.columns_count.min(8);
        if !["last", "first", "second"].contains(&self.new_window_position.as_str()) {
            self.new_window_position = "last".into();
        }
        if !["off", "shortcuts", "always"].contains(&self.mouse_follows_focus.as_str()) {
            self.mouse_follows_focus = "shortcuts".into();
        }
        self.border_width = self.border_width.clamp(1, 12);
        if self.border_color != "accent" && self.border_rgb().is_none() {
            self.border_color = "accent".into();
        }
    }
    /// The border colour, or None for the Windows accent colour.
    pub fn border_rgb(&self) -> Option<(u8, u8, u8)> {
        let hex = self.border_color.strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(hex, 16).ok()?;
        Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
}

// ---------------------------------------------------------------- key names

const KEY_NAMES: &[(u32, &str)] = &[
    (0x0D, "Enter"),
    (0x20, "Space"),
    (0x09, "Tab"),
    (0x1B, "Esc"),
    (0x08, "Backspace"),
    (0xDC, "Backslash"),
    (0xBC, "Comma"),
    (0xBE, "Period"),
    (0xBF, "Slash"),
    (0xBA, "Semicolon"),
    (0xBD, "Minus"),
    (0xBB, "Equals"),
    (0xDB, "LeftBracket"),
    (0xDD, "RightBracket"),
    (0xDE, "Quote"),
    (0xC0, "Backtick"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x24, "Home"),
    (0x23, "End"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x13, "Pause"),
    (0x2C, "PrintScreen"),
    (0x91, "ScrollLock"),
    (0x6A, "NumMultiply"),
    (0x6B, "NumPlus"),
    (0x6D, "NumMinus"),
    (0x6E, "NumDecimal"),
    (0x6F, "NumDivide"),
    (0xAD, "VolumeMute"),
    (0xAE, "VolumeDown"),
    (0xAF, "VolumeUp"),
    (0xB0, "MediaNext"),
    (0xB1, "MediaPrev"),
    (0xB2, "MediaStop"),
    (0xB3, "MediaPlay"),
];

pub fn key_name(vk: u32) -> Option<String> {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => Some((vk as u8 as char).to_string()),
        0x60..=0x69 => Some(format!("Num{}", vk - 0x60)),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        _ => KEY_NAMES.iter().find(|(v, _)| *v == vk).map(|(_, n)| n.to_string()),
    }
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
    if let Some(n) = k.strip_prefix("num").and_then(|n| n.parse::<u32>().ok()) {
        if n <= 9 {
            return Some(0x60 + n);
        }
    }
    let alias = match k {
        "return" => Some(0x0D),
        "escape" => Some(0x1B),
        "\\" => Some(0xDC),
        "," => Some(0xBC),
        "." => Some(0xBE),
        "/" => Some(0xBF),
        ";" => Some(0xBA),
        "-" => Some(0xBD),
        "=" | "plus" => Some(0xBB),
        "[" => Some(0xDB),
        "]" => Some(0xDD),
        "'" => Some(0xDE),
        "`" => Some(0xC0),
        _ => None,
    };
    alias.or_else(|| KEY_NAMES.iter().find(|(_, n)| n.eq_ignore_ascii_case(k)).map(|(v, _)| *v))
}

pub fn parse_combo(s: &str) -> Option<(u8, u32)> {
    let mut mods = 0u8;
    let mut vk = None;
    for raw in s.split('+') {
        let t = raw.trim();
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

pub fn format_combo(mods: u8, vk: u32) -> String {
    let mut parts = vec![];
    if mods & MOD_WIN != 0 {
        parts.push("Win".to_string());
    }
    if mods & MOD_CTRL != 0 {
        parts.push("Ctrl".to_string());
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt".to_string());
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift".to_string());
    }
    parts.push(key_name(vk).unwrap_or_else(|| format!("0x{vk:02X}")));
    parts.join("+")
}

/// Can Lattice own this combo? Err = Windows won't allow it (or it would break typing).
pub fn check_combo(mods: u8, vk: u32) -> Result<(), String> {
    if key_name(vk).is_none() {
        return Err("That key can't be used in a shortcut.".into());
    }
    if mods & MOD_WIN != 0 && vk == 'L' as u32 {
        return Err("Windows keeps Win+L for locking the PC; no app can take it.".into());
    }
    if mods & MOD_CTRL != 0 && mods & MOD_ALT != 0 && vk == 0x2E {
        return Err("Windows keeps Ctrl+Alt+Delete (with or without other keys) for its security screen; no app can take it.".into());
    }
    let f13_up = (0x7C..=0x87).contains(&vk);
    if mods & (MOD_WIN | MOD_CTRL | MOD_ALT) == 0 && !f13_up {
        return Err("Add Win, Ctrl or Alt — on its own (or with Shift) that key would stop typing.".into());
    }
    Ok(())
}

/// Built-in Windows shortcuts a combo would take over (shown as a heads-up, not an error).
pub fn windows_owner(mods: u8, vk: u32) -> Option<&'static str> {
    const W: u8 = MOD_WIN;
    const WS: u8 = MOD_WIN | MOD_SHIFT;
    const WC: u8 = MOD_WIN | MOD_CTRL;
    const WA: u8 = MOD_WIN | MOD_ALT;
    const A: u8 = MOD_ALT;
    const C: u8 = MOD_CTRL;
    const CS: u8 = MOD_CTRL | MOD_SHIFT;
    let k = |c: char| c as u32;
    let table: &[(u8, u32, &str)] = &[
        (W, 0x25, "Snap window left"),
        (W, 0x27, "Snap window right"),
        (W, 0x26, "Maximize window"),
        (W, 0x28, "Restore / minimize window"),
        (WS, 0x25, "Move window to the left monitor"),
        (WS, 0x27, "Move window to the right monitor"),
        (WS, 0x26, "Stretch window to screen height"),
        (WS, 0x28, "Restore window height"),
        (W, 0xBB, "Magnifier zoom in"),
        (W, 0xBD, "Magnifier zoom out"),
        (W, k('T'), "Cycle taskbar apps"),
        (W, k('D'), "Show desktop"),
        (W, k('E'), "Open File Explorer"),
        (W, k('R'), "Run dialog"),
        (W, k('I'), "Open Settings"),
        (W, k('A'), "Quick Settings"),
        (W, k('N'), "Notifications"),
        (W, k('S'), "Search"),
        (W, k('Q'), "Search"),
        (W, k('X'), "Quick Link menu"),
        (W, k('V'), "Clipboard history"),
        (W, k('P'), "Project / display mode"),
        (W, k('K'), "Cast"),
        (W, k('H'), "Voice typing"),
        (W, k('M'), "Minimize all"),
        (W, k('B'), "Focus the system tray"),
        (W, k('C'), "Copilot"),
        (W, k('W'), "Widgets"),
        (W, k('U'), "Accessibility settings"),
        (W, k('G'), "Game Bar"),
        (W, k('Z'), "Snap layouts"),
        (W, k('O'), "Rotation lock"),
        (W, k('F'), "Feedback Hub"),
        (W, 0x09, "Task View"),
        (W, 0xBE, "Emoji panel"),
        (W, 0xBC, "Peek at desktop"),
        (W, 0x20, "Switch input language"),
        (W, 0x24, "Minimize other windows"),
        (W, 0x13, "System information"),
        (W, 0x2C, "Save a screenshot"),
        (WS, k('S'), "Snipping Tool"),
        (WS, k('M'), "Restore minimized windows"),
        (WC, k('D'), "New virtual desktop"),
        (WC, 0x25, "Previous virtual desktop"),
        (WC, 0x27, "Next virtual desktop"),
        (WC, 0x73, "Close virtual desktop"),
        (WC, 0x0D, "Narrator"),
        (WA, k('R'), "Game Bar recording"),
        (WA, k('G'), "Game Bar: record last moments"),
        (WA, k('B'), "HDR on/off"),
        (WA, k('K'), "Mute microphone in calls"),
        (WA, k('D'), "Date and time"),
        (WA, 0x2C, "Game Bar screenshot"),
        (A, 0x09, "Switch windows"),
        (A, 0x73, "Close window"),
        (A, 0x20, "Window menu"),
        (A, 0x1B, "Cycle windows"),
        (C, 0x1B, "Start menu"),
        (CS, 0x1B, "Task Manager"),
    ];
    if mods == W && (0x30..=0x39).contains(&vk) {
        return Some("Open taskbar app");
    }
    table.iter().find(|(m, v, _)| *m == mods && *v == vk).map(|(_, _, s)| *s)
}

// ---------------------------------------------------------------- files

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Lattice")
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

const HEADER: &str = "# Lattice settings. Easiest to change in the Settings window (tray icon).\n\
# You can also edit this file by hand, then choose \"Reload settings\" from the tray menu.\n\n";

/// Load the config. Returns the config plus a human-readable error if the file didn't parse.
pub fn load() -> (Config, Option<String>) {
    let p = path();
    if !p.exists() {
        let c = Config::default();
        let _ = save(&c);
        return (c, None);
    }
    match std::fs::read_to_string(&p) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(mut c) => {
                c.sanitize();
                (c, None)
            }
            Err(e) => (Config::default(), Some(format!("{}: {}", p.display(), e.message()))),
        },
        Err(_) => (Config::default(), None),
    }
}

pub fn save(c: &Config) -> std::io::Result<()> {
    std::fs::create_dir_all(dir())?;
    let body = toml::to_string_pretty(c).map_err(std::io::Error::other)?;
    let tmp = path().with_extension("toml.tmp");
    std::fs::write(&tmp, format!("{HEADER}{body}"))?;
    std::fs::rename(tmp, path())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_bind_cleanly() {
        let c = Config::default();
        let (m, e) = c.bindings();
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(m.get(&(MOD_WIN, 0x25)), Some(&Action::Focus(Dir::Left)));
        assert_eq!(m.get(&(MOD_WIN | MOD_SHIFT, 0xBB)), Some(&Action::GrowHeight));
        assert_eq!(m.get(&(MOD_WIN, 'J' as u32)), Some(&Action::RotatePart));
        assert_eq!(m.get(&(MOD_WIN, 'W' as u32)), Some(&Action::CloseWindow));
        assert_eq!(m.get(&(MOD_WIN | MOD_ALT, 0x27)), Some(&Action::Focus(Dir::Right)));
        assert_eq!(m.get(&(MOD_CTRL | MOD_ALT, 0x09)), Some(&Action::FocusNextMonitor));
        assert_eq!(m.get(&(MOD_ALT | MOD_SHIFT, 0xC0)), Some(&Action::CycleAppWindows(false)));
        assert_eq!(m.get(&(MOD_WIN, '3' as u32)), Some(&Action::GoToDesktop(3)));
    }
    #[test]
    fn round_trip_toml() {
        let mut c = Config::default();
        c.keys.insert("focus_left".into(), Combos::Many(vec!["Win+H".into(), "Win+Left".into()]));
        c.count_layouts.insert("1".into(), "monocle".into());
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.combos_for("focus_left"), vec!["Win+H", "Win+Left"]);
        assert_eq!(back.layout_for_count(1), Some(Layout::Monocle));
        assert_eq!(back.layout_for_count(9), None);
    }
    #[test]
    fn combo_rules() {
        assert!(check_combo(MOD_WIN, 'L' as u32).is_err());
        assert!(check_combo(MOD_WIN | MOD_ALT, 'L' as u32).is_err());
        assert!(check_combo(MOD_SHIFT, 'A' as u32).is_err());
        assert!(check_combo(0, 0x7C).is_ok()); // F13
        assert!(check_combo(MOD_WIN, 'J' as u32).is_ok());
        assert_eq!(format_combo(MOD_WIN | MOD_SHIFT, 0xBB), "Win+Shift+Equals");
        for a in ACTIONS {
            for d in a.defaults {
                let (m, v) = parse_combo(d).unwrap();
                assert_eq!(&format_combo(m, v), d, "default not canonical");
            }
        }
        assert_eq!(windows_owner(MOD_WIN, 0x25), Some("Snap window left"));
    }
}
