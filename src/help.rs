//! "Keyboard shortcuts…" writes a cheat sheet built from the live keymap
//! (so custom bindings show up) and opens it in the default browser.

use crate::config::Config;
use crate::win::wide;
use std::ptr::null;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "Focus & order",
        &[
            ("focus_next", "Focus next window"),
            ("focus_prev", "Focus previous window"),
            ("swap_next", "Move window down the stack"),
            ("swap_prev", "Move window up the stack"),
            ("set_master", "Make window the master"),
        ],
    ),
    (
        "Master area",
        &[
            ("shrink_master", "Shrink master area"),
            ("grow_master", "Grow master area"),
            ("inc_masters", "More windows in master"),
            ("dec_masters", "Fewer windows in master"),
        ],
    ),
    (
        "Layouts",
        &[
            ("next_layout", "Next layout"),
            ("prev_layout", "Previous layout"),
            ("layout_tile", "Tile"),
            ("layout_monocle", "Monocle"),
            ("layout_three_column", "Three Column"),
            ("layout_spiral", "Spiral"),
            ("layout_spread", "Spread"),
            ("layout_stair", "Stair"),
            ("layout_quarter", "Quarter"),
            ("layout_floating", "Floating"),
        ],
    ),
    (
        "Windows & monitors",
        &[
            ("toggle_float", "Float / tile this window"),
            ("float_all", "Float / tile everything on this monitor"),
            ("move_to_prev_monitor", "Send window to previous monitor"),
            ("move_to_next_monitor", "Send window to next monitor"),
            ("focus_prev_monitor", "Focus previous monitor"),
            ("focus_next_monitor", "Focus next monitor"),
            ("retile", "Re-scan and retile"),
            ("toggle_enabled", "Pause / resume Lattice"),
        ],
    ),
];

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn keys_html(combo: &str) -> String {
    if combo.trim().is_empty() {
        return "<span class=\"none\">not set</span>".into();
    }
    combo
        .split('+')
        .map(|k| {
            let k = k.trim();
            let shown = match k.to_ascii_lowercase().as_str() {
                "backslash" => "\\",
                "enter" | "return" => "Enter ↵",
                other => {
                    if other.len() == 1 { return format!("<kbd>{}</kbd>", esc(&k.to_uppercase())) }
                    k
                }
            };
            format!("<kbd>{}</kbd>", esc(shown))
        })
        .collect::<Vec<_>>()
        .join("<i>+</i>")
}

pub fn render(cfg: &Config) -> String {
    let mut body = String::new();
    for (title, rows) in GROUPS {
        body.push_str(&format!("<section><h2>{}</h2><ul>", esc(title)));
        for (name, what) in *rows {
            body.push_str(&format!(
                "<li><span class=\"what\">{}</span><span class=\"keys\">{}</span></li>",
                esc(what),
                keys_html(&cfg.combo_for(name))
            ));
        }
        body.push_str("</ul></section>");
    }
    TEMPLATE.replace("{{VERSION}}", crate::VERSION).replace("{{BODY}}", &body)
}

pub fn open(cfg: &Config, owner: HWND) {
    let path = crate::config::dir().join("shortcuts.html");
    if std::fs::write(&path, render(cfg)).is_ok() {
        let p = wide(&path.display().to_string());
        unsafe { ShellExecuteW(owner, wide("open").as_ptr(), p.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    }
}

const TEMPLATE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Lattice keyboard shortcuts</title>
<style>
  :root {
    --bg: #f6f6f8; --card: #ffffff; --ink: #18181b; --muted: #6b6b76; --line: #e7e7ec;
    --key-bg: #f3f3f6; --key-line: #d9d9e0; --accent1: #6366f1; --accent2: #a855f7;
  }
  @media (prefers-color-scheme: dark) {
    :root { --bg: #0f0f12; --card: #18181c; --ink: #f2f2f5; --muted: #9a9aa6; --line: #26262c;
            --key-bg: #222228; --key-line: #34343c; }
  }
  * { box-sizing: border-box; }
  body { margin: 0; background: var(--bg); color: var(--ink);
         font: 15px/1.5 "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif;
         -webkit-font-smoothing: antialiased; }
  .wrap { max-width: 1080px; margin: 0 auto; padding: 56px 28px 72px; }
  header { display: flex; align-items: center; gap: 18px; margin-bottom: 40px; }
  .logo { width: 52px; height: 52px; border-radius: 14px; flex: none;
          background: linear-gradient(135deg, var(--accent1), var(--accent2));
          box-shadow: 0 8px 24px -8px rgba(124, 58, 237, .55);
          display: grid; grid-template-columns: 1.2fr 1fr; grid-template-rows: 1fr 1fr; gap: 4px; padding: 11px; }
  .logo span { background: #fff; border-radius: 3px; }
  .logo span:first-child { grid-row: span 2; }
  .logo span:not(:first-child) { opacity: .82; }
  h1 { margin: 0; font: 600 28px/1.15 "Segoe UI Variable Display", "Segoe UI", system-ui, sans-serif; letter-spacing: -.01em; }
  header p { margin: 4px 0 0; color: var(--muted); }
  .grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 20px; }
  section { background: var(--card); border: 1px solid var(--line); border-radius: 16px; padding: 22px 24px 10px; }
  h2 { margin: 0 0 8px; font-size: 12px; font-weight: 600; letter-spacing: .08em; text-transform: uppercase; color: var(--muted); }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; justify-content: space-between; gap: 16px;
       padding: 11px 0; border-top: 1px solid var(--line); }
  li:first-child { border-top: 0; }
  .keys { display: flex; align-items: center; gap: 4px; flex: none; }
  kbd { font: 600 12px/1 "Segoe UI", system-ui, sans-serif; min-width: 26px; text-align: center;
        padding: 6px 8px; border-radius: 7px; background: var(--key-bg);
        border: 1px solid var(--key-line); border-bottom-width: 2px; }
  i { font-style: normal; color: var(--muted); font-size: 12px; }
  .none { color: var(--muted); font-size: 13px; }
  footer { margin-top: 32px; color: var(--muted); font-size: 13px; }
  footer code { background: var(--key-bg); padding: 2px 6px; border-radius: 5px; }
  @media (max-width: 760px) {
    .wrap { padding: 28px 14px 48px; }
    header { margin-bottom: 24px; }
    h1 { font-size: 22px; }
    .grid { grid-template-columns: 1fr; gap: 14px; }
    section { padding: 16px 16px 6px; border-radius: 14px; }
    li { flex-direction: column; align-items: flex-start; gap: 8px; }
  }
</style>
</head>
<body>
<div class="wrap">
  <header>
    <div class="logo"><span></span><span></span><span></span></div>
    <div><h1>Keyboard shortcuts</h1><p>Lattice {{VERSION}} · tiling for Windows</p></div>
  </header>
  <div class="grid">{{BODY}}</div>
  <footer>Change any of these in <code>%APPDATA%\Lattice\config.toml</code>, then choose <b>Reload settings</b> from the tray icon.
  You can also drag a window onto another to swap them, or drag the edge of the master window to resize the split.</footer>
</div>
</body>
</html>
"##;
