#![windows_subsystem = "windows"]
//! Lattice: Krohnkite-style automatic tiling for Windows.

mod config;
mod help;
mod hook;
mod layout;
mod osd;
mod reg;
mod tiler;
mod win;

use config::Action;
use layout::Layout;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use tiler::{Feedback, Tiler};
use win::wide;
use windows_sys::Win32::Foundation::*;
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
const WM_APP_PING: u32 = WM_APP + 4;
const TIMER_RETILE: usize = 1;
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
const CMD_EDIT: usize = 4;
const CMD_RELOAD: usize = 5;
const CMD_HELP: usize = 6;
const CMD_QUIT: usize = 7;
const CMD_LAYOUT0: usize = 100;

static MAIN: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

struct App {
    t: Tiler,
    main: HWND,
    osd: osd::Osd,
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

impl App {
    fn schedule_retile(&self) {
        unsafe { SetTimer(self.main, TIMER_RETILE, 40, None) };
    }

    fn osd(&mut self, text: &str) {
        if !self.t.cfg.show_osd {
            return;
        }
        let key = self.t.active_monitor();
        let mons = win::monitors();
        if let Some(m) = mons.iter().find(|m| m.key == key).or(mons.first()) {
            self.osd.show(text, m);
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

    fn set_enabled(&mut self, on: bool) {
        self.t.enabled = on;
        hook::set_enabled(on);
        reg::set_enabled(on);
        self.tray(NIM_MODIFY);
        self.osd(if on { "Tiling on" } else { "Tiling paused" });
        if on {
            self.t.rescan();
            self.t.retile();
        }
    }

    fn reload(&mut self) -> Option<String> {
        let (cfg, err) = config::load();
        let (binds, bad) = cfg.bindings();
        hook::set_bindings(binds);
        // Layout/ratio per monitor reset to the new defaults.
        self.t.cfg = cfg;
        self.t.mons.clear();
        self.t.wins.clear();
        self.t.rescan();
        self.t.retile();
        let mut msgs = vec![];
        if let Some(e) = err {
            msgs.push(format!("Your settings file has an error, so defaults are in use:\n\n{e}"));
        }
        if !bad.is_empty() {
            msgs.push(format!("These shortcuts weren't understood and were skipped:\n\n{}", bad.join("\n")));
        }
        if msgs.is_empty() { None } else { Some(msgs.join("\n\n")) }
    }

    fn on_event(&mut self, ev: u32, h: HWND) {
        let t = &mut self.t;
        let managed = t.index_of(h).is_some();
        let retile = match ev {
            EV_SHOW | EV_FOREGROUND | EV_NAMECHANGE => t.consider(h),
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

    fn on_action(&mut self, a: Action) {
        if a == Action::ToggleEnabled {
            let on = !self.t.enabled;
            self.set_enabled(on);
            return;
        }
        if let Feedback::Osd(text) = self.t.act(a) {
            self.osd(&text);
        }
    }
}

unsafe extern "system" fn on_win_event(
    _: HWINEVENTHOOK,
    ev: u32,
    h: HWND,
    obj: i32,
    child: i32,
    _: u32,
    _: u32,
) {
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
    let label = |text: &str, key: &str| {
        let c = cfg.combo_for(key);
        if c.is_empty() { text.to_string() } else { format!("{text}\t{c}") }
    };
    unsafe {
        let m = CreatePopupMenu();
        let sub = CreatePopupMenu();
        item(m, 0, &format!("Lattice {VERSION}"), false, true);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, CMD_TOGGLE, &label("Tiling enabled", "toggle_enabled"), enabled, false);
        for (i, l) in layout::ALL.iter().enumerate() {
            item(sub, CMD_LAYOUT0 + i, &label(l.name(), &format!("layout_{}", l.id())), *l == cur, !enabled);
        }
        AppendMenuW(
            m,
            MF_POPUP | if enabled { 0 } else { MF_GRAYED },
            sub as usize,
            wide(&format!("Layout: {}", cur.name())).as_ptr(),
        );
        item(m, CMD_RETILE, &label("Retile now", "retile"), false, !enabled);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, CMD_AUTOSTART, "Start with Windows", autostart, false);
        item(m, CMD_EDIT, "Edit settings…", false, false);
        item(m, CMD_RELOAD, "Reload settings", false, false);
        item(m, CMD_HELP, "Keyboard shortcuts…", false, false);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, CMD_QUIT, "Quit Lattice", false, false);

        let (x, y) = win::cursor();
        SetForegroundWindow(main);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, 0, main, null()) as usize;
        PostMessageW(main, WM_NULL, 0, 0);
        DestroyMenu(m); // also destroys the submenu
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
        CMD_AUTOSTART => reg::set_autostart(!reg::autostart()),
        CMD_EDIT => unsafe {
            let _ = config::load(); // makes sure the file exists
            let file = wide(&format!("\"{}\"", config::path().display()));
            ShellExecuteW(main, wide("open").as_ptr(), wide("notepad.exe").as_ptr(), file.as_ptr(), null(), SW_SHOWNORMAL);
        },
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
        CMD_HELP => {
            if let Some(cfg) = with_app(|a| a.t.cfg.clone()) {
                help::open(&cfg, main);
            }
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
            win::send_mask_key();
            if let Some(a) = hook::action_at(wp) {
                if with_app(|app| app.on_action(a)).is_none() {
                    // Busy (e.g. a menu is open): try again shortly.
                    PostMessageW(h, msg, wp, lp);
                }
            }
            0
        }
        WM_APP_EVENT => {
            if with_app(|a| a.on_event(wp as u32, lp as HWND)).is_none() {
                PostMessageW(h, msg, wp, lp);
            }
            0
        }
        WM_APP_TRAY => {
            match (lp & 0xFFFF) as u32 {
                WM_CONTEXTMENU | WM_RBUTTONUP => show_menu(h),
                NIN_SELECT | 0x401 => {
                    with_app(|a| a.on_action(Action::ToggleEnabled));
                }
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
        WM_APP_PING => {
            with_app(|a| a.osd("Lattice is already running"));
            0
        }
        WM_TIMER if wp == TIMER_RETILE => {
            KillTimer(h, TIMER_RETILE);
            if with_app(|a| a.t.retile()).is_none() {
                SetTimer(h, TIMER_RETILE, 40, None);
            }
            0
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_app(|a| a.schedule_retile());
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
        let cds = COPYDATASTRUCT {
            dwData: COPYDATA_ACTION,
            cbData: name.len() as u32,
            lpData: name.as_ptr() as *mut core::ffi::c_void,
        };
        if SendMessageW(other, WM_COPYDATA, 0, &cds as *const _ as LPARAM) == 1 { 0 } else { 1 }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--quit" {
        // Used by the installer before upgrading or uninstalling.
        unsafe {
            let other = FindWindowW(wide("LatticeMain").as_ptr(), null());
            if !other.is_null() {
                PostMessageW(other, WM_CLOSE, 0, 0);
            }
        }
        return;
    }
    if args.len() >= 3 && args[1] == "--do" {
        std::process::exit(send_action(&args[2]));
    }
    unsafe {
        // One instance per user session; the installer also uses this name.
        CreateMutexW(null(), 1, wide("Lattice.SingleInstance").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(wide("LatticeMain").as_ptr(), null());
            if !other.is_null() {
                PostMessageW(other, WM_APP_PING, 0, 0);
            }
            return;
        }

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
        let main = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            wide("Lattice").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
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
            icon_on: load_small(1),
            icon_off: load_small(2),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        };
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
            message_box(
                &format!("These shortcuts weren't understood and were skipped:\n\n{}", bad_keys.join("\n")),
                true,
            );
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
