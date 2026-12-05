//! The Settings window: a native window hosting a WebView2 page (ui/settings.html).
//! The page talks to us with window.ipc.postMessage(json); we answer by calling
//! `lattice.recv(json)` in the page. Messages are queued and handled from the main
//! message loop, never inside a WebView2 callback.

use crate::win::wide;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use std::cell::RefCell;
use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_IPC: u32 = WM_APP + 7;
const PAGE: &str = include_str!("../ui/settings.html");

struct Host(HWND);

impl HasWindowHandle for Host {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = Win32WindowHandle::new(NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(h)) })
    }
}

struct Settings {
    hwnd: HWND,
    view: wry::WebView,
    _ctx: wry::WebContext,
}

thread_local! {
    static WIN: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static QUEUE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static PENDING_PAGE: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn light_theme() -> bool {
    let mut v: u32 = 0;
    let mut size = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut v as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    ok == 0 && v != 0
}

fn bounds(hwnd: HWND) -> wry::Rect {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut r) };
    wry::Rect {
        position: wry::dpi::PhysicalPosition::new(0, 0).into(),
        size: wry::dpi::PhysicalSize::new((r.right - r.left) as u32, (r.bottom - r.top) as u32).into(),
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            WIN.with(|w| {
                if let Ok(w) = w.try_borrow() {
                    if let Some(s) = w.as_ref() {
                        let _ = s.view.set_bounds(bounds(h));
                    }
                }
            });
            0
        }
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(h).max(96) as i32;
            let mmi = &mut *(lp as *mut MINMAXINFO);
            mmi.ptMinTrackSize = POINT { x: 380 * dpi / 96, y: 520 * dpi / 96 };
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            0
        }
        WM_CLOSE => {
            close();
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// The Settings window, to own dialogs it opens.
pub fn hwnd() -> HWND {
    WIN.with(|w| w.borrow().as_ref().map_or(null_mut(), |s| s.hwnd))
}

pub fn is_open() -> bool {
    WIN.with(|w| w.borrow().is_some())
}

pub fn close() {
    crate::hook::set_recording(false);
    let s = WIN.with(|w| w.borrow_mut().take());
    if let Some(s) = s {
        let hwnd = s.hwnd;
        drop(s);
        unsafe { DestroyWindow(hwnd) };
    }
}

/// Run JavaScript-side `lattice.recv(json)`.
pub fn send(json: &str) {
    WIN.with(|w| {
        if let Some(s) = w.borrow().as_ref() {
            let _ = s.view.evaluate_script(&format!("window.lattice && lattice.recv({json})"));
        }
    });
}

pub fn take_messages() -> Vec<String> {
    QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

pub const WM_APP_OUTBOX: u32 = WM_APP + 10;
static OUTBOX: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Queue a message for the page from another thread; the main thread delivers it.
pub fn send_from_thread(main: isize, json: String) {
    OUTBOX.lock().unwrap().push(json);
    unsafe { PostMessageW(main as HWND, WM_APP_OUTBOX, 0, 0) };
}

/// Deliver queued messages from other threads (main thread only).
pub fn flush_outbox() {
    let msgs = std::mem::take(&mut *OUTBOX.lock().unwrap());
    for m in msgs {
        send(&m);
    }
}

/// Put messages that couldn't be handled yet back at the front of the queue.
pub fn requeue(mut msgs: Vec<String>) {
    QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        msgs.append(&mut q);
        *q = msgs;
    });
}

/// Page the window should switch to once it's ready (e.g. "shortcuts").
pub fn take_pending_page() -> Option<String> {
    PENDING_PAGE.with(|p| p.borrow_mut().take())
}

/// Show the window (creating it if needed). Err = WebView2 isn't available.
pub fn open(main: HWND, page: Option<&str>) -> Result<(), String> {
    if let Some(p) = page {
        PENDING_PAGE.with(|x| *x.borrow_mut() = Some(p.to_string()));
    }
    let existing = WIN.with(|w| w.borrow().as_ref().map(|s| s.hwnd));
    if let Some(h) = existing {
        unsafe {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            crate::win::focus(h);
        }
        if let Some(p) = take_pending_page() {
            send(&format!("{{\"type\":\"page\",\"page\":{}}}", serde_json_str(&p)));
        }
        return Ok(());
    }
    unsafe {
        let inst = GetModuleHandleW(null());
        let cls = wide("LatticeSettings");
        let light = light_theme();
        let bg = if light { 0x00F3F3F3 } else { 0x00202020 };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hIcon: LoadImageW(inst, 1 as *const u16, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE) as HICON,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(bg),
            lpszClassName: cls.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);

        // Centre on the monitor the user is working on, sized for its scaling.
        let (cx, cy) = crate::win::cursor();
        let mon = MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        windows_sys::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows_sys::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let s = dx as f32 / 96.0;
        let wa = mi.rcWork;
        let (aw, ah) = (wa.right - wa.left, wa.bottom - wa.top);
        let w = ((1120.0 * s) as i32).min(aw - 40);
        let hgt = ((780.0 * s) as i32).min(ah - 40);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            wide("Lattice Settings").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            wa.left + (aw - w) / 2,
            wa.top + (ah - hgt) / 2,
            w,
            hgt,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if hwnd.is_null() {
            return Err("couldn't create the window".into());
        }
        // Dark title bar to match the theme, and Mica behind it (Windows 11).
        let dark: i32 = if light { 0 } else { 1 };
        DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const c_void, 4);
        let mica: i32 = 2;
        DwmSetWindowAttribute(hwnd, 38, &mica as *const i32 as *const c_void, 4);

        let data_dir = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("Lattice")
            .join("WebView2");
        let mut ctx = wry::WebContext::new(Some(data_dir));
        let target = main as isize;
        let bgc = if light { (243, 243, 243, 255) } else { (32, 32, 32, 255) };
        let built = wry::WebViewBuilder::new_with_web_context(&mut ctx)
            .with_html(PAGE)
            .with_background_color(bgc)
            .with_bounds(bounds(hwnd))
            .with_devtools(cfg!(debug_assertions))
            .with_ipc_handler(move |req| {
                QUEUE.with(|q| q.borrow_mut().push(req.body().clone()));
                PostMessageW(target as HWND, WM_APP_IPC, 0, 0);
            })
            .with_navigation_handler(|url| {
                // Only our own page; real links open in the default browser.
                if url.starts_with("http://") || url.starts_with("https://") {
                    let u = wide(&url);
                    ShellExecuteW(null_mut(), wide("open").as_ptr(), u.as_ptr(), null(), null(), SW_SHOWNORMAL);
                    return false;
                }
                true
            })
            .build_as_child(&Host(hwnd));
        let view = match built {
            Ok(v) => v,
            Err(e) => {
                DestroyWindow(hwnd);
                return Err(format!("{e}"));
            }
        };
        WIN.with(|x| *x.borrow_mut() = Some(Settings { hwnd, view, _ctx: ctx }));
        ShowWindow(hwnd, SW_SHOW);
        crate::win::focus(hwnd);
        Ok(())
    }
}

fn serde_json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}
