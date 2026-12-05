//! Messages between the Settings page and the app. Page → app is JSON with a "cmd";
//! app → page is JSON with a "type", delivered through settings::send.

use crate::config::{self, Config, ACTIONS};
use crate::layout::{self, Layout};
use crate::tiler::Tiler;
use crate::{reg, settings, win, App};
use serde_json::{json, Value};

fn rect_json(r: &crate::layout::Rect) -> Value {
    json!([r.x, r.y, r.w, r.h])
}

pub fn monitors_json(app: &mut App) -> Value {
    let report = app.t.monitor_report();
    Value::Array(
        report
            .into_iter()
            .enumerate()
            .map(|(i, (m, l, n))| {
                json!({
                    "index": i + 1,
                    "key": m.key,
                    "name": m.name,
                    "primary": m.primary,
                    "scale": m.scale,
                    "bounds": rect_json(&m.bounds),
                    "work": rect_json(&m.work),
                    "layout": l.id(),
                    "windows": n,
                })
            })
            .collect(),
    )
}

fn state_json(app: &mut App) -> Value {
    let actions: Vec<Value> = ACTIONS
        .iter()
        .map(|a| json!({ "name": a.name, "label": a.label, "group": a.group, "defaults": a.defaults }))
        .collect();
    let layouts: Vec<Value> = layout::ALL.iter().map(|l| json!({ "id": l.id(), "name": l.name(), "blurb": l.blurb() })).collect();
    // Effective key list per action (defaults filled in) so the page needn't know the rules.
    let keys: serde_json::Map<String, Value> = ACTIONS.iter().map(|a| (a.name.to_string(), json!(app.t.cfg.combos_for(a.name)))).collect();
    json!({
        "type": "state",
        "version": crate::VERSION,
        "config": app.t.cfg,
        "defaults": Config::default(),
        "keys": keys,
        "actions": actions,
        "layouts": layouts,
        "monitors": monitors_json(app),
        "enabled": app.t.enabled,
        "autostart": reg::autostart(),
        "runAsAdmin": reg::run_as_admin(),
        "elevated": crate::admin::is_elevated(),
        "configPath": config::path().display().to_string(),
        "light": settings::light_theme(),
    })
}

pub fn push_state(app: &mut App) {
    settings::send(&state_json(app).to_string());
}

pub fn push_monitors(app: &mut App) {
    settings::send(&json!({ "type": "monitors", "monitors": monitors_json(app) }).to_string());
}

/// A combo captured by the keyboard hook while the page was recording.
pub fn recorded(mods: u8, vk: u32) {
    let combo = config::format_combo(mods, vk);
    let (error, note) = match config::check_combo(mods, vk) {
        Err(e) => (Some(e), None),
        Ok(()) => (None, config::windows_owner(mods, vk).map(|s| format!("Replaces Windows' “{s}” shortcut while Lattice is on."))),
    };
    // A lone Esc cancels recording.
    let cancel = mods == 0 && vk == 0x1B;
    settings::send(&json!({ "type": "recorded", "combo": combo, "error": error, "note": note, "cancel": cancel }).to_string());
}

/// Check a combo typed or pasted in the page (same rules as recording).
fn check(combo: &str) -> Value {
    match config::parse_combo(combo) {
        None => json!({ "ok": false, "error": "Not a key combination Lattice understands." }),
        Some((m, v)) => match config::check_combo(m, v) {
            Err(e) => json!({ "ok": false, "error": e }),
            Ok(()) => json!({ "ok": true, "combo": config::format_combo(m, v), "note": config::windows_owner(m, v) }),
        },
    }
}

/// Handle one message from the page. Returns a reply to send after the app is released.
pub fn handle(app: &mut App, raw: &str) -> Option<String> {
    let msg: Value = serde_json::from_str(raw).ok()?;
    let cmd = msg.get("cmd")?.as_str()?;
    match cmd {
        "init" => {
            let mut st = state_json(app);
            if let Some(p) = settings::take_pending_page() {
                st["page"] = json!(p);
            }
            Some(st.to_string())
        }
        "save" => {
            let mut cfg: Config = match serde_json::from_value(msg.get("config")?.clone()) {
                Ok(c) => c,
                Err(e) => return Some(json!({ "type": "saved", "ok": false, "errors": [e.to_string()] }).to_string()),
            };
            cfg.sanitize();
            let save_err = config::save(&cfg).err().map(|e| format!("Couldn't write the settings file: {e}"));
            let mut errors = app.apply_config(cfg);
            errors.extend(save_err);
            Some(json!({ "type": "saved", "ok": errors.is_empty(), "errors": errors }).to_string())
        }
        "preview" => {
            // Uses the page's unsaved settings so sliders update the pictures live.
            let cfg: Config = msg.get("config").and_then(|c| serde_json::from_value(c.clone()).ok()).unwrap_or_else(|| app.t.cfg.clone());
            let layout = Layout::from_id(msg.get("layout")?.as_str()?)?;
            let counts: Vec<usize> = msg.get("counts")?.as_array()?.iter().filter_map(|v| v.as_u64()).map(|v| v.clamp(1, 12) as usize).collect();
            // Default 16:9; the Monitors page asks for the monitor's real shape.
            let pw = 1600;
            let ph = msg.get("aspect").and_then(|v| v.as_f64()).map(|a| (1600.0 / a.clamp(0.3, 4.0)) as i32).unwrap_or(900);
            let sets: Vec<Value> = counts
                .iter()
                .map(|&n| {
                    let rects = Tiler::preview(&cfg, layout, n, cfg.master_ratio, cfg.master_count, pw, ph);
                    Value::Array(rects.iter().map(rect_json).collect())
                })
                .collect();
            Some(json!({ "type": "preview", "id": msg.get("id"), "layout": layout.id(), "counts": counts, "rects": sets, "w": pw, "h": ph }).to_string())
        }
        "check" => {
            let mut r = check(msg.get("combo")?.as_str()?);
            r["type"] = json!("check");
            r["id"] = msg.get("id").cloned().unwrap_or(Value::Null);
            Some(r.to_string())
        }
        "record" => {
            crate::hook::set_recording(msg.get("on").and_then(|v| v.as_bool()).unwrap_or(false));
            None
        }
        "enabled" => {
            let on = msg.get("on")?.as_bool()?;
            if on != app.t.enabled {
                app.set_enabled(on);
            }
            None
        }
        "autostart" => {
            reg::set_autostart(msg.get("on")?.as_bool()?);
            Some(json!({ "type": "autostart", "on": reg::autostart() }).to_string())
        }
        "browse_app" => {
            // The dialog is shown from the message loop, not while we hold the app.
            let id = msg.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(app.main, crate::WM_APP_BROWSE, id, 0) };
            None
        }
        "installed_apps" => {
            let list: Vec<Value> = crate::launch::installed_apps().into_iter().map(|(name, path)| json!({ "name": name, "path": path })).collect();
            Some(json!({ "type": "installed", "list": list }).to_string())
        }
        "test_app" => {
            let app: config::CustomApp = serde_json::from_value(msg.get("app")?.clone()).ok()?;
            let error = crate::launch::launch_custom(&app).err();
            Some(json!({ "type": "tested", "error": error }).to_string())
        }
        "run_as_admin" => {
            let on = msg.get("on")?.as_bool()?;
            let error = match crate::change_run_as_admin(app.main, on, true) {
                crate::AdminChange::Restarting => return None,
                crate::AdminChange::Declined => Some("Windows didn't give permission, so Lattice is still running normally."),
                crate::AdminChange::Done => None,
            };
            Some(
                json!({
                    "type": "admin",
                    "on": reg::run_as_admin(),
                    "elevated": crate::admin::is_elevated(),
                    "autostart": reg::autostart(),
                    "error": error,
                })
                .to_string(),
            )
        }
        "monitor_layout" => {
            let key = msg.get("key")?.as_str()?.to_string();
            let l = Layout::from_id(msg.get("layout")?.as_str()?)?;
            app.t.set_layout(&key, l);
            Some(json!({ "type": "monitors", "monitors": monitors_json(app) }).to_string())
        }
        "monitors" => Some(json!({ "type": "monitors", "monitors": monitors_json(app) }).to_string()),
        "identify" => {
            app.identify_monitors();
            None
        }
        "windows" => {
            // Open app windows, to make float/ignore rules by picking instead of typing.
            let mut seen = std::collections::BTreeSet::new();
            let list: Vec<Value> = win::top_level_windows()
                .into_iter()
                .filter(|&h| win::is_app_window(h))
                .filter_map(|h| {
                    let exe = win::exe_name(h);
                    let cls = win::class_name(h);
                    if exe == "lattice.exe" || !seen.insert((exe.clone(), cls.clone())) {
                        return None;
                    }
                    Some(json!({ "exe": exe, "class": cls, "title": win::title(h) }))
                })
                .collect();
            Some(json!({ "type": "windows", "list": list }).to_string())
        }
        "open_file" => {
            let p = win::wide(&format!("\"{}\"", config::path().display()));
            unsafe {
                windows_sys::Win32::UI::Shell::ShellExecuteW(
                    std::ptr::null_mut(),
                    win::wide("open").as_ptr(),
                    win::wide("notepad.exe").as_ptr(),
                    p.as_ptr(),
                    std::ptr::null(),
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                );
            }
            None
        }
        "close" => {
            settings::close();
            None
        }
        _ => None,
    }
}
