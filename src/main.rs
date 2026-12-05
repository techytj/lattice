#![windows_subsystem = "windows"]
//! Lattice: Krohnkite-style automatic tiling for Windows.

mod admin;
mod columns;
mod config;
mod dwindle;
mod hook;
mod ipc;
mod launch;
mod layout;
mod osd;
mod reg;
mod settings;
mod tiler;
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
const TIMER_RETILE: usize = 1;
const TIMER_RETRY: usize = 2;

thread_local! {
    /// Messages that arrived while the app was busy (inside a dialog or a COM call).
    static RETRY: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
}

/// Handle `msg` again shortly. Re-posting it straight away would flood the queue
/// while a modal dialog runs, starving its input and paint so it looks frozen.
fn retry_later(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    RETRY.with(|r| r.borrow_mut().push((msg, wp, lp)));
    unsafe { SetTimer(h, TIMER_RETRY, 50, None) };
}
const COPYDATA_ACTION: usize = 0x4C41;

// Window events we care about (winuser.h values).
const EV_FOREGROUND: u32 = 0x0003;
const EV_MOVESIZESTART: u32 = 0x000A;
const EV_MOVESIZEEND: u32 = 0x000B;
const EV_MINIMIZESTART: u32 = 0x0016;
const EV_MINIMIZEEND: u32 = 0x0017;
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
}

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
        hook::set_enabled(on);
        reg::set_enabled(on);
        self.tray(NIM_MODIFY);
        self.osd(if on { "Tiling on" } else { "Tiling paused" });
        if on {
            self.t.rescan();
            self.t.retile();
        }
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
        bad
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

    fn on_event(&mut self, ev: u32, h: HWND) {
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
            Action::Launch(l) => {
                if let Err(e) = launch::launch(l) {
                    self.osd(&e);
                }
            }
            Action::LaunchCustom(i) => {
                if let Some(app) = self.t.cfg.apps.get(i as usize).cloned() {
                    if let Err(e) = launch::launch_custom(&app) {
                        self.osd(&e);
                    }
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
        app.tray(NIM_ADD);
        APP.with(|a| *a.borrow_mut() = Some(app));

        if !hook::install(main) {
            message_box("Lattice couldn't install its keyboard hook, so shortcuts won't work.", true);
        }
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let hooks = [
            SetWinEventHook(EV_FOREGROUND, EV_MINIMIZEEND, null_mut(), Some(on_win_event), 0, 0, flags),
            SetWinEventHook(EV_DESTROY, EV_UNCLOAKED, null_mut(), Some(on_win_event), 0, 0, flags),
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
            if let Some(app) = a.borrow_mut().take() {
                app.tray(NIM_DELETE);
            }
        });
    }
}
