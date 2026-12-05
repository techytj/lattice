#![windows_subsystem = "windows"]
//! Lattice: Krohnkite-style automatic tiling for Windows.

mod admin;
mod border;
mod columns;
mod config;
mod dwindle;
mod hook;
mod icons;
mod ipc;
mod launch;
mod layout;
mod osd;
mod power;
mod reg;
mod settings;
mod tiler;
mod veil;
mod vd;
mod winops;
mod win;

use config::Action;
use layout::Layout;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use tiler::{Feedback, Tiler};
use win::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const WM_APP_EVENT: u32 = WM_APP + 2;
const WM_APP_TRAY: u32 = WM_APP + 3;
const WM_APP_SHOW_SETTINGS: u32 = WM_APP + 4;
/// Show the "choose an app" dialog; wparam is the page's request id.
pub const WM_APP_BROWSE: u32 = WM_APP + 9;
/// Shut down (wparam 0) or restart (1), asking first if set to.
const WM_APP_POWER: u32 = WM_APP + 11;
const TIMER_RETILE: usize = 1;
const TIMER_RETRY: usize = 2;
const TIMER_REVEAL: usize = 3;

thread_local! {
    /// Messages that arrived while the app was busy (inside a dialog or a COM call).
    static RETRY: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
}

const WM_APP_LAUNCH: u32 = WM_APP + 12;
const WM_APP_LAUNCH_FAILED: u32 = WM_APP + 13;
static LAUNCH_ERRORS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub enum Launch {
    Builtin(config::LaunchApp),
    Custom(config::CustomApp),
}

thread_local! {
    static LAUNCHES: RefCell<Vec<Launch>> = const { RefCell::new(Vec::new()) };
}

pub fn queue_launch(main: HWND, l: Launch) {
    LAUNCHES.with(|q| q.borrow_mut().push(l));
    unsafe { PostMessageW(main, WM_APP_LAUNCH, 0, 0) };
}

/// Handle `msg` again shortly. Re-posting it straight away would flood the queue
/// while a modal dialog runs, starving its input and paint so it looks frozen.
fn retry_later(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    RETRY.with(|r| r.borrow_mut().push((msg, wp, lp)));
    unsafe { SetTimer(h, TIMER_RETRY, 10, None) };
}
const COPYDATA_ACTION: usize = 0x4C41;

// Window events we care about (winuser.h values).
const EV_FOREGROUND: u32 = 0x0003;
const EV_MOVESIZESTART: u32 = 0x000A;
const EV_MOVESIZEEND: u32 = 0x000B;
const EV_MINIMIZESTART: u32 = 0x0016;
const EV_MINIMIZEEND: u32 = 0x0017;
const EV_CREATE: u32 = 0x8000;
const EV_DESTROY: u32 = 0x8001;
const EV_SHOW: u32 = 0x8002;
const EV_HIDE: u32 = 0x8003;
const EV_LOCATIONCHANGE: u32 = 0x800B;
const EV_NAMECHANGE: u32 = 0x800C;
const EV_CLOAKED: u32 = 0x8017;
const EV_UNCLOAKED: u32 = 0x8018;

// Tray menu command ids.
const CMD_TOGGLE: usize = 1;
const CMD_RETILE: usize = 2;
const CMD_AUTOSTART: usize = 3;
const CMD_SETTINGS: usize = 4;
const CMD_RELOAD: usize = 5;
const CMD_SHORTCUTS: usize = 6;
const CMD_QUIT: usize = 7;
const CMD_ADMIN: usize = 8;
const CMD_LAYOUT0: usize = 100;

static MAIN: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

pub struct App {
    pub t: Tiler,
    pub main: HWND,
    osd: osd::Osd,
    /// Extra badges for "Identify monitors".
    pub osds: Vec<osd::Osd>,
    icon_on: HICON,
    icon_off: HICON,
    taskbar_created: u32,
    /// New windows kept invisible until they reach their tile, then faded in.
    revealing: Vec<Reveal>,
    /// The frame around the focused window.
    border: border::Border,
}

struct Reveal {
    hwnd: HWND,
    since: std::time::Instant,
    /// When Lattice took it on; a window still cloaked after CLOAKED_MAX_MS is let go.
    born: std::time::Instant,
    /// 0 while waiting to arrive; then rising to 255 as it fades in.
    alpha: u16,
}

thread_local! {
    /// Windows hidden when they were created, waiting to be shown.
    static PREHIDDEN: RefCell<std::collections::HashMap<isize, std::time::Instant>> = RefCell::new(std::collections::HashMap::new());
    /// Hidden new windows already moved to the tile they'll get: where the app put
    /// them (to go back to if they aren't tiled after all), where we put them, and
    /// how many times we've had to put them there.
    static PREPLACED: RefCell<std::collections::HashMap<isize, (layout::Rect, layout::Rect, u8)>> = RefCell::new(std::collections::HashMap::new());
}
/// Mirrors whether tiling is on, for the window-event callback.
static TILING_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// A window hidden at creation but not shown by then is given back.
const PREHIDE_MAX_MS: u128 = 2500;

/// How long a new window may stay invisible at most, whatever happens.
const REVEAL_MAX_MS: u128 = 450;
/// Give the app a moment to repaint at its new size before showing it.
const REVEAL_MIN_MS: u128 = 45;
/// How long a new window may stay cloaked (a Store app loading) before we stop waiting.
const CLOAKED_MAX_MS: u128 = 3000;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` with the app, or return None if it's busy (re-entrant message) or gone.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| {
        let mut g = a.try_borrow_mut().ok()?;
        g.as_mut().map(f)
    })
}

fn message_box(text: &str, warn: bool) {
    let t = wide(text);
    let c = wide("Lattice");
    let flags = if warn { MB_ICONWARNING } else { MB_ICONINFORMATION };
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), flags | MB_OK | MB_SETFOREGROUND) };
}

pub enum AdminChange {
    /// An elevated copy is starting and this one is quitting.
    Restarting,
    /// Saved. Turning it off takes effect the next time Lattice starts.
    Done,
    /// The UAC prompt was declined, so nothing changed.
    Declined,
}

/// Turn "Run as administrator" on or off. Turning it on from a normal process restarts
/// Lattice elevated (one UAC prompt); `reopen_settings` brings Settings back afterwards.
pub fn change_run_as_admin(main: HWND, on: bool, reopen_settings: bool) -> AdminChange {
    reg::set_run_as_admin(on);
    if on && !admin::is_elevated() {
        let args: &[&str] = if reopen_settings { &["--restart", "--settings"] } else { &["--restart"] };
        return match admin::relaunch_elevated(args) {
            Ok(()) => {
                unsafe { PostMessageW(main, WM_CLOSE, 0, 0) };
                AdminChange::Restarting
            }
            Err(_) => {
                reg::set_run_as_admin(false);
                AdminChange::Declined
            }
        };
    }
    // Swap "Start with Windows" between the Run key and the elevated sign-in task.
    if reg::autostart() {
        reg::set_autostart(true);
    }
    AdminChange::Done
}

/// Open the Settings window (optionally on a given page), explaining if WebView2 is missing.
fn open_settings(main: HWND, page: Option<&str>) {
    if let Err(e) = settings::open(main, page) {
        message_box(
            &format!(
                "The Settings window needs the Microsoft Edge WebView2 Runtime, which couldn't be started:\n\n{e}\n\n\
                 It comes with Windows 11 and can be installed for Windows 10 from Microsoft's website. \
                 Meanwhile you can edit %APPDATA%\\Lattice\\config.toml by hand."
            ),
            true,
        );
    }
}

impl App {
    pub fn schedule_retile(&self) {
        unsafe { SetTimer(self.main, TIMER_RETILE, 40, None) };
    }

    pub fn osd(&mut self, text: &str) {
        if !self.t.cfg.show_osd {
            return;
        }
        let key = self.t.active_monitor();
        let mons = win::monitors();
        if let Some(m) = mons.iter().find(|m| m.key == key).or(mons.first()) {
            self.osd.show(text, m);
        }
    }

    /// Big number on every monitor, matching the Monitors page.
    pub fn identify_monitors(&mut self) {
        let mons = win::monitors();
        while self.osds.len() < mons.len() {
            self.osds.push(osd::Osd::new());
        }
        for (i, m) in mons.iter().enumerate() {
            self.osds[i].show(&format!("{}  ·  {}", i + 1, m.name), m);
        }
    }

    fn tray(&self, msg: u32) {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.main;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = if self.t.enabled { self.icon_on } else { self.icon_off };
        let tip = if self.t.enabled { "Lattice — tiling on" } else { "Lattice — paused" };
        for (i, c) in tip.encode_utf16().take(127).enumerate() {
            nid.szTip[i] = c;
        }
        unsafe {
            Shell_NotifyIconW(msg, &nid);
            if msg == NIM_ADD {
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &nid);
            }
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.t.enabled = on;
        TILING_ON.store(on, Ordering::Relaxed);
        if !on {
            self.reveal_all();
        }
        hook::set_enabled(on);
        reg::set_enabled(on);
        self.tray(NIM_MODIFY);
        self.osd(if on { "Tiling on" } else { "Tiling paused" });
        if on {
            self.t.rescan();
            self.t.retile();
        }
        self.update_border();
        if settings::is_open() {
            ipc::push_state(self);
        }
    }

    /// Switch to a new configuration without forgetting window state.
    pub fn apply_config(&mut self, cfg: config::Config) -> Vec<String> {
        let (binds, bad) = cfg.bindings();
        hook::set_bindings(binds);
        let cycle = cfg.cycle();
        let default = cfg.default_layout();
        for s in self.t.surfaces.values_mut() {
            if !cycle.contains(&s.layout) {
                s.layout = default;
            }
        }
        let rules_changed = {
            let o = &self.t.cfg;
            o.float_classes != cfg.float_classes
                || o.float_exes != cfg.float_exes
                || o.float_titles != cfg.float_titles
                || o.ignore_classes != cfg.ignore_classes
                || o.ignore_exes != cfg.ignore_exes
                || o.ignore_titles != cfg.ignore_titles
                || o.float_dialogs != cfg.float_dialogs
        };
        self.t.cfg = cfg;
        if rules_changed {
            // Re-judge every window against the new float/ignore rules.
            self.t.wins.clear();
            self.t.rescan();
        }
        self.t.retile();
        self.update_border();
        bad
    }

    /// Frame the focused window if it's one Lattice looks after; otherwise hide the frame.
    pub fn update_border(&mut self) {
        let fg = win::foreground();
        let show = self.t.cfg.border
            && self.t.enabled
            && self.t.index_of(fg).is_some()
            && win::visible(fg)
            && !win::minimized(fg)
            && !win::maximized(fg)
            && !win::cloaked(fg)
            && !win::fullscreen(fg)
            // Still invisible while it settles into its tile: framed once it fades in.
            && !self.revealing.iter().any(|r| r.hwnd == fg)
            && !PREHIDDEN.with(|p| p.borrow().contains_key(&(fg as isize)));
        if show {
            let (w, rgb) = (self.t.cfg.border_width, self.t.cfg.border_rgb());
            self.border.show(fg, win::visual_rect(fg), win::scale_of(fg), w, rgb);
        } else {
            self.border.hide();
        }
    }

    fn reload(&mut self) -> Option<String> {
        let (cfg, err) = config::load();
        let bad = self.apply_config(cfg);
        if settings::is_open() {
            ipc::push_state(self);
        }
        let mut msgs = vec![];
        if let Some(e) = err {
            msgs.push(format!("Your settings file has an error, so defaults are in use:\n\n{e}"));
        }
        if !bad.is_empty() {
            msgs.push(format!("These shortcuts were skipped:\n\n{}", bad.join("\n")));
        }
        if msgs.is_empty() { None } else { Some(msgs.join("\n\n")) }
    }

    /// A window Lattice just took on: tile it now rather than on the retile timer, hidden
    /// until it gets there, so it doesn't flash at the app's default spot first.
    fn new_window(&mut self, h: HWND) {
        let Some(i) = self.t.index_of(h) else { return };
        let veiled = PREHIDDEN.with(|p| p.borrow_mut().remove(&(h as isize)).is_some());
        let pre = PREPLACED.with(|p| p.borrow_mut().remove(&(h as isize)));
        if self.t.wins[i].floating || !self.t.enabled {
            if veiled {
                veil::unhide(h);
            }
            if let Some((orig, _, _)) = pre {
                self.t.wins[i].original = orig;
                win::place(h, orig);
            }
            self.schedule_retile();
            return;
        }
        // Hidden since it was created (usual), or hide it now. Store apps open cloaked
        // and often move themselves back to their saved spot before uncloaking, so they
        // are hidden too and only revealed once uncloaked and in their tile.
        if !veiled {
            veil::hide(h);
        }
        let now = std::time::Instant::now();
        // Moved into place while hidden: it has already drawn itself at that size.
        let since = if pre.is_some() { now.checked_sub(std::time::Duration::from_millis(REVEAL_MIN_MS as u64)).unwrap_or(now) } else { now };
        self.revealing.push(Reveal { hwnd: h, since, born: now, alpha: 0 });
        unsafe { SetTimer(self.main, TIMER_REVEAL, 15, None) };
        self.t.retile();
    }

    /// A window was just created and hidden: move it to the tile it will get, so that
    /// when the app shows it, it's already in place and can appear straight away.
    fn preplace(&mut self, h: HWND) {
        if win::visible(h) || !PREHIDDEN.with(|p| p.borrow().contains_key(&(h as isize))) {
            return;
        }
        let Some(at) = self.t.predict(h) else { return };
        let orig = win::visual_rect(h);
        PREPLACED.with(|p| p.borrow_mut().insert(h as isize, (orig, at, 1)));
        win::place(h, at);
    }

    /// Fade in windows that have reached their tile (or waited long enough).
    fn reveal_tick(&mut self) {
        let t = &self.t;
        let mut faded_in = false;
        self.revealing.retain_mut(|r| {
            if !win::alive(r.hwnd) {
                return false;
            }
            if r.alpha == 0 && win::cloaked(r.hwnd) {
                // Still loading (or on another desktop): the wait starts once it uncloaks.
                if r.born.elapsed().as_millis() < CLOAKED_MAX_MS {
                    r.since = std::time::Instant::now();
                    return true;
                }
                veil::unhide(r.hwnd);
                return false;
            }
            let ms = r.since.elapsed().as_millis();
            if r.alpha == 0 {
                // Position only: many apps have a minimum size bigger than a small tile.
                let arrived = t
                    .index_of(r.hwnd)
                    .and_then(|i| t.wins[i].tile)
                    .map_or(true, |tile| {
                        let v = win::visual_rect(r.hwnd);
                        (v.x - tile.x).abs() <= 3 && (v.y - tile.y).abs() <= 3
                    });
                if !(ms >= REVEAL_MIN_MS && arrived) && ms < REVEAL_MAX_MS {
                    return true;
                }
            }
            r.alpha += 128;
            if r.alpha >= 255 {
                // Fully opaque at once; dropping the layer can take the app a while.
                veil::set_alpha(r.hwnd, 255);
                veil::unhide(r.hwnd);
                faded_in = true;
                return false;
            }
            veil::set_alpha(r.hwnd, r.alpha as u8);
            true
        });
        if faded_in {
            self.update_border();
        }
        // Hidden at creation but never shown (or not one we tile): give them back.
        let expired: Vec<isize> = PREHIDDEN.with(|p| {
            let mut p = p.borrow_mut();
            let gone: Vec<isize> = p.iter().filter(|(_, t)| t.elapsed().as_millis() > PREHIDE_MAX_MS).map(|(h, _)| *h).collect();
            for h in &gone {
                p.remove(h);
                PREPLACED.with(|q| q.borrow_mut().remove(h));
            }
            gone
        });
        for h in expired {
            veil::unhide(h as HWND);
        }
        if self.revealing.is_empty() && PREHIDDEN.with(|p| p.borrow().is_empty()) {
            unsafe { KillTimer(self.main, TIMER_REVEAL) };
        }
    }

    /// Never leave a window invisible (quitting, pausing).
    fn reveal_all(&mut self) {
        for r in self.revealing.drain(..) {
            veil::unhide(r.hwnd);
        }
        for (h, _) in PREHIDDEN.with(|p| std::mem::take(&mut *p.borrow_mut())) {
            veil::unhide(h as HWND);
        }
        unsafe { KillTimer(self.main, TIMER_REVEAL) };
    }

    fn on_event(&mut self, ev: u32, h: HWND) {
        if ev == EV_CREATE {
            self.preplace(h);
            return;
        }
        if ev == EV_LOCATIONCHANGE && !win::visible(h) {
            // The app placed its hidden window itself, over ours: put it back.
            let again = PREPLACED.with(|p| match p.borrow_mut().get_mut(&(h as isize)) {
                Some((_, at, tries)) if *tries < 4 => {
                    let v = win::visual_rect(h);
                    if (v.x - at.x).abs() > 3 || (v.y - at.y).abs() > 3 || (v.w - at.w).abs() > 3 || (v.h - at.h).abs() > 3 {
                        *tries += 1;
                        Some(*at)
                    } else {
                        None
                    }
                }
                _ => None,
            });
            if let Some(at) = again {
                win::place(h, at);
            }
            return;
        }
        let was_managed = self.t.index_of(h).is_some();
        self.on_event_inner(ev, h);
        if !was_managed && self.t.index_of(h).is_some() {
            self.new_window(h);
        } else if ev == EV_UNCLOAKED && self.revealing.iter().any(|r| r.hwnd == h) {
            // A Store app that just finished loading may have moved itself: place it now.
            self.t.retile();
        } else if ev == EV_SHOW || ev == EV_DESTROY {
            // Shown but not one we tile (or closed): stop hiding it.
            if PREHIDDEN.with(|p| p.borrow_mut().remove(&(h as isize)).is_some()) && ev == EV_SHOW {
                veil::unhide(h);
            }
            // We moved it ahead of time but it isn't one we tile: back where the app wanted it.
            if let Some((orig, _, _)) = PREPLACED.with(|p| p.borrow_mut().remove(&(h as isize))) {
                if ev == EV_SHOW {
                    win::place(h, orig);
                }
            }
        } else if ev == EV_LOCATIONCHANGE && self.revealing.iter().any(|r| r.hwnd == h) {
            // Reached its tile? Show it now rather than on the next tick.
            self.reveal_tick();
        }
        // Focus moved, or the framed window moved, resized, minimised or closed.
        if ev == EV_FOREGROUND || h == self.border.target || h == win::foreground() {
            self.update_border();
        }
    }

    fn on_event_inner(&mut self, ev: u32, h: HWND) {
        let t = &mut self.t;
        let managed = t.index_of(h).is_some();
        let retile = match ev {
            EV_FOREGROUND => {
                let added = t.consider(h);
                t.focused(h);
                if t.cfg.mouse_follows_focus == "always" && t.index_of(h).is_some() {
                    let r = win::visual_rect(h);
                    let (x, y) = win::cursor();
                    if !r.contains(x, y) {
                        win::set_cursor(r.cx(), r.cy());
                    }
                }
                added
            }
            EV_SHOW | EV_NAMECHANGE => t.consider(h),
            EV_UNCLOAKED | EV_MINIMIZEEND => t.consider(h) || managed,
            EV_CLOAKED | EV_MINIMIZESTART => managed,
            EV_HIDE => managed && !win::visible(h) && t.forget(h),
            EV_DESTROY => t.forget(h),
            EV_MOVESIZESTART => {
                t.drag_start(h);
                false
            }
            EV_MOVESIZEEND => t.drag_end(h),
            EV_LOCATIONCHANGE => t.location_changed(h),
            _ => false,
        };
        if retile {
            self.schedule_retile();
        }
    }

    pub fn on_action(&mut self, a: Action) {
        match a {
            Action::ToggleEnabled => {
                let on = !self.t.enabled;
                self.set_enabled(on);
            }
            Action::OpenSettings => {
                unsafe { PostMessageW(self.main, WM_APP_SHOW_SETTINGS, 0, 0) };
            }
            Action::Power(restart) => {
                // The question box runs its own message loop, so show it from the main loop.
                unsafe { PostMessageW(self.main, WM_APP_POWER, restart as usize, 0) };
            }
            // Launching waits on Explorer, which would hold up the "new window" notice
            // and let the window show at its default spot first; so do it from the loop.
            Action::Launch(l) => queue_launch(self.main, Launch::Builtin(l)),
            Action::LaunchCustom(i) => {
                if let Some(app) = self.t.cfg.apps.get(i as usize).cloned() {
                    queue_launch(self.main, Launch::Custom(app));
                }
            }
            _ => {
                if let Feedback::Osd(text) = self.t.act(a) {
                    self.osd(&text);
                }
                if settings::is_open() && matches!(a, Action::SetLayout(_) | Action::NextLayout | Action::PrevLayout) {
                    ipc::push_monitors(self);
                }
            }
        }
    }
}

unsafe extern "system" fn on_win_event(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
    if obj != OBJID_WINDOW || child != 0 || h.is_null() {
        return;
    }
    if ev == EV_CREATE {
        // Hide likely app windows the moment they're created, long before they're shown,
        // so the app has time to apply it. Shown and tiled: faded in once placed.
        // Anything else is given back on show, or after PREHIDE_MAX_MS.
        if TILING_ON.load(Ordering::Relaxed) && veil::candidate_at_create(h) {
            PREHIDDEN.with(|p| p.borrow_mut().insert(h as isize, std::time::Instant::now()));
            veil::hide(h);
            SetTimer(MAIN.load(Ordering::Relaxed), TIMER_REVEAL, 15, None);
            // Move it to its tile while it's still hidden (on the loop, with the tiler).
            PostMessageW(MAIN.load(Ordering::Relaxed), WM_APP_EVENT, ev as usize, h as isize);
        }
        return;
    }
    // Defer to the message loop so we never touch state re-entrantly.
    PostMessageW(MAIN.load(Ordering::Relaxed), WM_APP_EVENT, ev as usize, h as isize);
}

fn show_menu(main: HWND) {
    let Some((enabled, cur, cfg)) = with_app(|a| {
        let key = a.t.active_monitor();
        (a.t.enabled, a.t.layout_of(&key), a.t.cfg.clone())
    }) else {
        return;
    };
    let autostart = reg::autostart();
    let item = |m: HMENU, id: usize, text: &str, checked: bool, grayed: bool| unsafe {
        let mut f = MF_STRING;
        if checked {
            f |= MF_CHECKED;
        }
        if grayed {
            f |= MF_GRAYED;
        }
        AppendMenuW(m, f, id, wide(text).as_ptr());
    };
    let label = |text: &str, key: &str| match cfg.combos_for(key).first() {
        Some(c) => format!("{text}\t{c}"),
        None => text.to_string(),
    };
    unsafe {
        let m = CreatePopupMenu();
        let sub = CreatePopupMenu();
        item(m, CMD_SETTINGS, "Settings…", false, false);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, CMD_TOGGLE, &label("Tiling enabled", "toggle_enabled"), enabled, false);
        for (i, l) in layout::ALL.iter().enumerate() {
            item(sub, CMD_LAYOUT0 + i, &label(l.name(), &format!("layout_{}", l.id())), *l == cur, !enabled);
        }
        AppendMenuW(m, MF_POPUP | if enabled { 0 } else { MF_GRAYED }, sub as usize, wide(&format!("Layout: {}", cur.name())).as_ptr());
        item(m, CMD_RETILE, &label("Retile now", "retile"), false, !enabled);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, CMD_SHORTCUTS, "Keyboard shortcuts…", false, false);
        item(m, CMD_AUTOSTART, "Start with Windows", autostart, false);
        item(m, CMD_ADMIN, "Run as administrator", reg::run_as_admin(), false);
        item(m, CMD_RELOAD, "Reload settings file", false, false);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, CMD_QUIT, &format!("Quit Lattice {VERSION}"), false, false);

        let (x, y) = win::cursor();
        SetForegroundWindow(main);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, 0, main, null()) as usize;
        PostMessageW(main, WM_NULL, 0, 0);
        DestroyMenu(m);
        run_command(main, cmd);
    }
}

fn run_command(main: HWND, cmd: usize) {
    let mut popup: Option<String> = None;
    match cmd {
        CMD_TOGGLE => {
            with_app(|a| a.on_action(Action::ToggleEnabled));
        }
        CMD_RETILE => {
            with_app(|a| a.on_action(Action::Retile));
        }
        CMD_AUTOSTART => {
            reg::set_autostart(!reg::autostart());
            with_app(|a| {
                if settings::is_open() {
                    ipc::push_state(a)
                }
            });
        }
        CMD_ADMIN => match change_run_as_admin(main, !reg::run_as_admin(), false) {
            AdminChange::Restarting => {}
            AdminChange::Declined => popup = Some("Lattice needs Windows' permission to run as administrator, so the setting wasn't changed.".into()),
            AdminChange::Done => {
                if !reg::run_as_admin() && admin::is_elevated() {
                    popup = Some("Lattice will run normally from the next time it starts.".into());
                }
                with_app(|a| {
                    if settings::is_open() {
                        ipc::push_state(a)
                    }
                });
            }
        },
        CMD_SETTINGS => open_settings(main, None),
        CMD_SHORTCUTS => open_settings(main, Some("shortcuts")),
        CMD_RELOAD => {
            popup = with_app(|a| {
                let e = a.reload();
                if e.is_none() {
                    a.osd("Settings reloaded");
                }
                e
            })
            .flatten();
        }
        CMD_QUIT => unsafe {
            DestroyWindow(main);
        },
        c if (CMD_LAYOUT0..CMD_LAYOUT0 + layout::ALL.len()).contains(&c) => {
            let l: Layout = layout::ALL[c - CMD_LAYOUT0];
            with_app(|a| a.on_action(Action::SetLayout(l)));
        }
        _ => {}
    }
    if let Some(p) = popup {
        message_box(&p, true);
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let taskbar_created = with_app(|a| a.taskbar_created).unwrap_or(u32::MAX);
    match msg {
        hook::WM_APP_ACTION => {
            if let Some(a) = hook::action_at(wp) {
                if with_app(|app| app.on_action(a)).is_none() {
                    retry_later(h, msg, wp, lp); // busy (e.g. a menu is open)
                }
            }
            0
        }
        hook::WM_APP_RECORDED => {
            ipc::recorded(((wp >> 16) & 0xFF) as u8, (wp & 0xFFFF) as u32);
            0
        }
        settings::WM_APP_IPC => {
            let mut msgs = settings::take_messages().into_iter();
            while let Some(m) = msgs.next() {
                match with_app(|a| ipc::handle(a, &m)) {
                    Some(Some(reply)) => settings::send(&reply),
                    Some(None) => {}
                    None => {
                        // Busy: keep this one and the rest, in order, for later.
                        settings::requeue(std::iter::once(m).chain(msgs).collect());
                        retry_later(h, msg, wp, lp);
                        break;
                    }
                }
            }
            0
        }
        WM_APP_BROWSE => {
            // Outside with_app: the dialog runs its own message loop for as long as it's open.
            static OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if OPEN.swap(true, Ordering::Relaxed) {
                return 0; // one picker at a time
            }
            let path = launch::browse(settings::hwnd() as isize);
            OPEN.store(false, Ordering::Relaxed);
            settings::send(&serde_json::json!({ "type": "browsed", "id": wp as u64, "path": path }).to_string());
            0
        }
        WM_APP_LAUNCH => {
            // On a worker thread: starting an app waits on Explorer, and this thread must
            // stay free to hear about the new window the moment it appears.
            let main = h as isize;
            AllowSetForegroundWindow(u32::MAX); // the keypress's right to focus, passed on
            for l in LAUNCHES.with(|q| std::mem::take(&mut *q.borrow_mut())) {
                std::thread::spawn(move || unsafe {
                    CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
                    let r = match &l {
                        Launch::Builtin(b) => launch::launch(*b),
                        Launch::Custom(c) => launch::launch_custom(c),
                    };
                    if let Err(e) = r {
                        LAUNCH_ERRORS.lock().unwrap().push(e);
                        PostMessageW(main as HWND, WM_APP_LAUNCH_FAILED, 0, 0);
                    }
                    windows_sys::Win32::System::Com::CoUninitialize();
                });
            }
            0
        }
        WM_APP_LAUNCH_FAILED => {
            for e in std::mem::take(&mut *LAUNCH_ERRORS.lock().unwrap()) {
                with_app(|a| a.osd(&e));
                if settings::is_open() {
                    settings::send(&serde_json::json!({ "type": "tested", "error": e }).to_string());
                }
            }
            0
        }
        WM_APP_POWER => {
            static ASKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if ASKING.swap(true, Ordering::Relaxed) {
                return 0; // already asking
            }
            let restart = wp != 0;
            let ask = with_app(|a| a.t.cfg.confirm_power).unwrap_or(true);
            let go = !ask || {
                let (what, verb) = if restart { ("Restart", "restart") } else { ("Shut down", "shut down") };
                let text = wide(&format!("{what} your PC now?\n\nApps with unsaved work will ask you to save first.\n\n(You pressed Lattice's {verb} shortcut. You can change it or turn this question off in Settings.)"));
                let title = wide("Lattice");
                // No is the default, so a stray Enter doesn't switch the PC off.
                MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND) == IDYES
            };
            ASKING.store(false, Ordering::Relaxed);
            if go {
                if let Err(e) = power::power(restart) {
                    message_box(&e, true);
                }
            }
            0
        }
        settings::WM_APP_OUTBOX => {
            settings::flush_outbox();
            0
        }
        WM_TIMER if wp == TIMER_REVEAL => {
            with_app(|a| a.reveal_tick()); // busy: the next tick tries again
            0
        }
        WM_TIMER if wp == TIMER_RETRY => {
            KillTimer(h, TIMER_RETRY);
            for (m, w, l) in RETRY.with(|r| std::mem::take(&mut *r.borrow_mut())) {
                PostMessageW(h, m, w, l);
            }
            0
        }
        WM_APP_SHOW_SETTINGS => {
            open_settings(h, None);
            0
        }
        WM_APP_EVENT => {
            if with_app(|a| a.on_event(wp as u32, lp as HWND)).is_none() {
                retry_later(h, msg, wp, lp);
            }
            0
        }
        WM_APP_TRAY => {
            match (lp & 0xFFFF) as u32 {
                WM_CONTEXTMENU | WM_RBUTTONUP => show_menu(h),
                NIN_SELECT | 0x401 => open_settings(h, None),
                _ => {}
            }
            0
        }
        WM_COPYDATA => {
            // `lattice.exe --do <action>` from another process.
            let cds = &*(lp as *const COPYDATASTRUCT);
            if cds.dwData != COPYDATA_ACTION || cds.lpData.is_null() {
                return 0;
            }
            let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
            let name = String::from_utf8_lossy(bytes);
            match config::action_named(name.trim()) {
                Some(a) => {
                    with_app(|app| app.on_action(a));
                    1
                }
                None => 0,
            }
        }
        WM_TIMER if wp == TIMER_RETILE => {
            KillTimer(h, TIMER_RETILE);
            if with_app(|a| a.t.retile()).is_none() {
                SetTimer(h, TIMER_RETILE, 40, None);
            }
            0
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_app(|a| {
                a.schedule_retile();
                if settings::is_open() {
                    ipc::push_monitors(a);
                }
            });
            0
        }
        WM_SETTINGCHANGE => {
            if wp as u32 == SPI_SETWORKAREA {
                with_app(|a| a.schedule_retile());
            }
            // The accent colour may have changed.
            with_app(|a| a.update_border());
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wp != 0 {
                DestroyWindow(h);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            settings::close();
            PostQuitMessage(0);
            0
        }
        m if m == taskbar_created => {
            with_app(|a| a.tray(NIM_ADD));
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// Opt the process into dark context menus when Windows is in dark mode.
fn allow_dark_menus() {
    unsafe {
        let ux = LoadLibraryW(wide("uxtheme.dll").as_ptr());
        if ux.is_null() {
            return;
        }
        // Undocumented but stable since 1903: SetPreferredAppMode (#135), FlushMenuThemes (#136).
        if let Some(f) = GetProcAddress(ux, 135 as *const u8) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set_mode(1); // AllowDark
        }
        if let Some(f) = GetProcAddress(ux, 136 as *const u8) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

/// `lattice.exe --do <action>`: run one action in the running instance and exit.
/// Action names are the ones in config.toml's [keys] table, e.g. `next_layout`.
fn send_action(name: &str) -> i32 {
    unsafe {
        let other = FindWindowW(wide("LatticeMain").as_ptr(), null());
        if other.is_null() {
            return 2;
        }
        let cds = COPYDATASTRUCT { dwData: COPYDATA_ACTION, cbData: name.len() as u32, lpData: name.as_ptr() as *mut core::ffi::c_void };
        if SendMessageW(other, WM_COPYDATA, 0, &cds as *const _ as LPARAM) == 1 { 0 } else { 1 }
    }
}

/// Take the single-instance mutex, or None if another copy holds it. With `wait`, keep
/// trying for a few seconds while a quitting copy lets go.
fn single_instance(wait: bool) -> Option<HANDLE> {
    let name = wide("Lattice.SingleInstance");
    for _ in 0..if wait { 60 } else { 1 } {
        unsafe {
            let m = CreateMutexW(null(), 1, name.as_ptr());
            let err = GetLastError();
            // An elevated copy's mutex can't be opened by a normal one: that's "exists" too.
            if !m.is_null() && err != ERROR_ALREADY_EXISTS {
                return Some(m);
            }
            if !m.is_null() {
                CloseHandle(m);
            }
        }
        if wait {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = args.get(1).map(|s| s.as_str());
    if arg == Some("--quit") {
        // Used by the installer before upgrading or uninstalling.
        unsafe {
            let other = FindWindowW(wide("LatticeMain").as_ptr(), null());
            if !other.is_null() {
                PostMessageW(other, WM_CLOSE, 0, 0);
            }
        }
        return;
    }
    if arg == Some("--do") {
        std::process::exit(send_action(args.get(2).map(|s| s.as_str()).unwrap_or("")));
    }
    unsafe {
        // One instance per user session; launching again opens Settings in the running one.
        // `--restart` is a copy taking over from one that's quitting, so it waits its turn.
        let restart = args.iter().any(|a| a == "--restart");
        let Some(mut mutex) = single_instance(restart) else {
            let other = FindWindowW(wide("LatticeMain").as_ptr(), null());
            if !other.is_null() {
                // Let the running copy bring its window to the front.
                AllowSetForegroundWindow(u32::MAX);
                PostMessageW(other, WM_APP_SHOW_SETTINGS, 0, 0);
            }
            return;
        };

        admin::refresh_task();
        if reg::run_as_admin() && !admin::is_elevated() {
            // Hand over to an elevated copy. If the UAC prompt is declined, carry on as we are.
            CloseHandle(mutex);
            let mut fwd: Vec<&str> = args.iter().skip(1).map(|s| s.as_str()).filter(|a| *a != "--restart").collect();
            fwd.push("--restart");
            if admin::relaunch_elevated(&fwd).is_ok() {
                return;
            }
            match single_instance(true) {
                Some(m) => mutex = m,
                None => return,
            }
        }
        let _mutex = mutex; // held for the life of the process
        if reg::run_as_admin() && admin::is_elevated() && reg::autostart() && !admin::task_exists() {
            // Started from the Run key (or just switched on): move to the sign-in task.
            reg::set_autostart(true);
        }

        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        // Physical pixels everywhere, per monitor (gaps and placement depend on it).
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        allow_dark_menus();
        let inst = GetModuleHandleW(null());
        let cls = wide("LatticeMain");
        let icon_on = LoadImageW(inst, 1 as *const u16, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE) as HICON;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hIcon: icon_on,
            lpszClassName: cls.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
        // A real (hidden) top-level window, so we receive display and session broadcasts.
        let main = CreateWindowExW(WS_EX_TOOLWINDOW, cls.as_ptr(), wide("Lattice").as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
        MAIN.store(main, Ordering::Relaxed);

        let small = GetSystemMetrics(SM_CXSMICON);
        let load_small = |id: usize| LoadImageW(inst, id as *const u16, IMAGE_ICON, small, small, 0) as HICON;

        let (cfg, cfg_err) = config::load();
        let (binds, bad_keys) = cfg.bindings();
        let enabled = reg::enabled();
        TILING_ON.store(enabled, Ordering::Relaxed);
        veil::start();
        hook::set_bindings(binds);
        hook::set_enabled(enabled);

        let mut app = App {
            t: Tiler::new(cfg, enabled),
            main,
            osd: osd::Osd::new(),
            osds: vec![],
            icon_on: load_small(1),
            icon_off: load_small(2),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            revealing: vec![],
            border: border::Border::new(),
        };
        if admin::is_elevated() {
            // Windows drops messages from normal processes to elevated ones unless they're
            // allowed: the tray icon's clicks, Explorer restarting, and our own command line.
            for m in [WM_APP_TRAY, WM_APP_SHOW_SETTINGS, WM_COPYDATA, WM_CLOSE, WM_SETTINGCHANGE, app.taskbar_created] {
                ChangeWindowMessageFilterEx(main, m, MSGFLT_ALLOW, null_mut());
            }
        }
        app.t.rescan();
        app.t.retile();
        app.update_border();
        app.tray(NIM_ADD);
        APP.with(|a| *a.borrow_mut() = Some(app));

        if !hook::install(main) {
            message_box("Lattice couldn't install its keyboard hook, so shortcuts won't work.", true);
        }
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let hooks = [
            SetWinEventHook(EV_FOREGROUND, EV_MINIMIZEEND, null_mut(), Some(on_win_event), 0, 0, flags),
            SetWinEventHook(EV_CREATE, EV_UNCLOAKED, null_mut(), Some(on_win_event), 0, 0, flags),
        ];

        if let Some(e) = cfg_err {
            message_box(&format!("Your settings file has an error, so defaults are in use:\n\n{e}"), true);
        }
        if !bad_keys.is_empty() {
            message_box(&format!("These shortcuts were skipped:\n\n{}", bad_keys.join("\n")), true);
        }
        if args.iter().any(|a| a == "--settings") {
            open_settings(main, None);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        for h in hooks {
            UnhookWinEvent(h);
        }
        hook::uninstall();
        APP.with(|a| {
            if let Some(mut app) = a.borrow_mut().take() {
                app.reveal_all();
                app.tray(NIM_DELETE);
            }
        });
    }
}
