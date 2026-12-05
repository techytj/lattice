//! Thin, safe-ish wrappers over the Win32 calls Lattice needs.

use crate::layout::Rect;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn rect_from(r: &RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

pub fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    from_wide(&buf[..n.max(0) as usize])
}

pub fn title(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    from_wide(&buf[..n.max(0) as usize])
}

pub fn pid(h: HWND) -> u32 {
    let mut p = 0u32;
    unsafe { GetWindowThreadProcessId(h, &mut p) };
    p
}

/// Lower-cased file name of the window's process, e.g. "notepad.exe".
pub fn exe_name(h: HWND) -> String {
    unsafe {
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid(h));
        if proc.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(proc);
        if ok == 0 {
            return String::new();
        }
        let full = from_wide(&buf[..len as usize]);
        full.rsplit('\\').next().unwrap_or("").to_ascii_lowercase()
    }
}

pub fn style(h: HWND) -> u32 {
    unsafe { GetWindowLongW(h, GWL_STYLE) as u32 }
}

pub fn ex_style(h: HWND) -> u32 {
    unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 }
}

pub fn alive(h: HWND) -> bool {
    unsafe { IsWindow(h) != 0 }
}

pub fn visible(h: HWND) -> bool {
    unsafe { IsWindowVisible(h) != 0 }
}

pub fn minimized(h: HWND) -> bool {
    unsafe { IsIconic(h) != 0 }
}

pub fn maximized(h: HWND) -> bool {
    unsafe { IsZoomed(h) != 0 }
}

/// Cloaked windows are on another virtual desktop, or suspended UWP apps.
pub fn cloaked(h: HWND) -> bool {
    let mut v: u32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(h, DWMWA_CLOAKED as _, &mut v as *mut u32 as *mut c_void, 4)
    };
    hr == 0 && v != 0
}

pub fn resizable(h: HWND) -> bool {
    style(h) & WS_THICKFRAME != 0
}

/// Classes that are part of the shell and must never be touched.
const SHELL_CLASSES: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Progman",
    "WorkerW",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "Xaml_WindowedPopupClass",
    "MultitaskingViewFrame",
    "ForegroundStaging",
    "NotifyIconOverflowWindow",
    "TaskListThumbnailWnd",
    "SysShadow",
    "tooltips_class32",
    "#32768",
    "LatticeMain",
    "LatticeOSD",
    "LatticeSettings",
];

pub fn is_shell_class(cls: &str) -> bool {
    SHELL_CLASSES.contains(&cls)
}

/// Is this an ordinary top-level app window that a tiler could manage?
pub fn is_app_window(h: HWND) -> bool {
    unsafe {
        if h.is_null() || IsWindowVisible(h) == 0 {
            return false;
        }
        if GetAncestor(h, GA_ROOT) != h || !GetWindow(h, GW_OWNER).is_null() {
            return false;
        }
    }
    let st = style(h);
    let ex = ex_style(h);
    if st & WS_CHILD != 0 || ex & WS_EX_TOOLWINDOW != 0 || ex & WS_EX_NOACTIVATE != 0 {
        return false;
    }
    if st & WS_CAPTION != WS_CAPTION && st & WS_THICKFRAME == 0 {
        return false;
    }
    if title(h).is_empty() {
        return false;
    }
    let cls = class_name(h);
    !SHELL_CLASSES.contains(&cls.as_str())
}

/// Looser than is_app_window: any visible top-level window that isn't part of the shell.
/// Used for close / minimise / full screen, which must also work on frameless windows.
pub fn is_user_window(h: HWND) -> bool {
    unsafe {
        if h.is_null() || IsWindowVisible(h) == 0 || GetAncestor(h, GA_ROOT) != h {
            return false;
        }
    }
    !SHELL_CLASSES.contains(&class_name(h).as_str())
}

pub fn window_rect(h: HWND) -> Rect {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(h, &mut r) };
    rect_from(&r)
}

/// The rectangle you actually see (no invisible resize borders).
pub fn visual_rect(h: HWND) -> Rect {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    let hr = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS as _,
            &mut r as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if hr == 0 { rect_from(&r) } else { window_rect(h) }
}

/// Display scale of the monitor a window is on (1.0 = 100%).
pub fn scale_of(h: HWND) -> f32 {
    let (mut dx, mut dy) = (96u32, 96u32);
    unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    dx.max(48) as f32 / 96.0
}

/// Does the window cover its whole monitor (a full-screen game or video)?
pub fn fullscreen(h: HWND) -> bool {
    unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut mi) == 0 {
            return false;
        }
        let r = window_rect(h);
        let b = rect_from(&mi.rcMonitor);
        r.x <= b.x && r.y <= b.y && r.x + r.w >= b.x + b.w && r.y + r.h >= b.y + b.h
    }
}

/// Place a window so its *visible* frame lands exactly on `target`.
pub fn place(h: HWND, target: Rect) {
    unsafe {
        if IsZoomed(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
    }
    let wr = window_rect(h);
    let vr = visual_rect(h);
    // Invisible border thickness on each side (usually 7px left/right/bottom, 0 top).
    let l = vr.x - wr.x;
    let t = vr.y - wr.y;
    let r = wr.right() - vr.right();
    let b = wr.bottom() - vr.bottom();
    let (x, y, w, hgt) = (target.x - l, target.y - t, target.w + l + r, target.h + t + b);
    if wr == Rect::new(x, y, w, hgt) {
        return;
    }
    let crosses_monitor = monitor_of_window(h) != monitor_of_point(target.x + target.w / 2, target.y + target.h / 2);
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
    unsafe {
        SetWindowPos(h, null_mut(), x, y, w, hgt, flags);
        // Moving between monitors with different scaling makes the app resize itself
        // once it gets WM_DPICHANGED; a second pass pins it to the right size.
        if crosses_monitor {
            SetWindowPos(h, null_mut(), x, y, w, hgt, flags);
        }
    }
}

pub fn close(h: HWND) {
    unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
}

pub fn restore(h: HWND) {
    unsafe { ShowWindow(h, SW_RESTORE) };
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Bring a window to the front and give it keyboard focus, working around
/// Windows' foreground-lock rules.
pub fn focus(h: HWND) {
    unsafe {
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, null_mut());
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, 1) != 0;
        // An empty mouse input makes us "the process that received the last input",
        // which Windows requires before it lets SetForegroundWindow through.
        let mut nudge: INPUT = std::mem::zeroed();
        nudge.r#type = INPUT_MOUSE;
        nudge.Anonymous.mi.dwExtraInfo = OUR_KEY_TAG;
        SendInput(1, &nudge, std::mem::size_of::<INPUT>() as i32);
        SetForegroundWindow(h);
        BringWindowToTop(h);
        if attached {
            AttachThreadInput(me, fg_thread, 0);
        }
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn set_cursor(x: i32, y: i32) {
    unsafe { SetCursorPos(x, y) };
}

pub const OUR_KEY_TAG: usize = 0x4C41_5454; // "LATT"

/// Tap an unassigned virtual key. After we swallow Win+Alt+<key>, this stops the
/// lone Win release from opening Start and the lone Alt release from focusing menus.
pub fn send_mask_key() {
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        for (i, inp) in inputs.iter_mut().enumerate() {
            inp.r#type = INPUT_KEYBOARD;
            inp.Anonymous.ki.wVk = 0xE8;
            inp.Anonymous.ki.dwExtraInfo = OUR_KEY_TAG;
            inp.Anonymous.ki.dwFlags = if i == 1 { KEYEVENTF_KEYUP } else { 0 };
        }
        SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

// ---------------------------------------------------------------- monitors

#[derive(Clone, Debug)]
pub struct Monitor {
    pub key: String,
    pub work: Rect,
    pub scale: f32,
    /// Friendly name, e.g. "DELL U2720Q" (falls back to the device name).
    pub name: String,
    pub primary: bool,
    /// Whole monitor, including the taskbar.
    pub bounds: Rect,
}

/// Brand for the three-letter maker code a monitor reports about itself (its EDID).
fn monitor_brand(code: &str) -> Option<&'static str> {
    Some(match code {
        "DEL" => "Dell",
        "GSM" | "LGD" => "LG",
        "SAM" | "SEC" | "SDC" => "Samsung",
        "ACI" | "AUS" => "ASUS",
        "ACR" => "Acer",
        "BNQ" => "BenQ",
        "AOC" => "AOC",
        "HWP" | "HPN" | "HPQ" => "HP",
        "LEN" => "Lenovo",
        "MSI" => "MSI",
        "VSC" => "ViewSonic",
        "PHL" => "Philips",
        "GBT" => "Gigabyte",
        "SNY" => "Sony",
        "NEC" => "NEC",
        "EIZ" | "ENC" => "EIZO",
        "IVM" => "iiyama",
        "APP" => "Apple",
        "MEI" => "Panasonic",
        "TCL" => "TCL",
        "HSD" => "HannStar",
        "XMI" => "Xiaomi",
        "HKC" => "HKC",
        "KOS" => "KOORUI",
        "INN" => "INNOCN",
        "MZI" => "MSI",
        "CMN" | "BOE" | "AUO" | "IVO" | "CSO" | "SHP" | "LGP" => return None, // laptop panel makers
        _ => return None,
    })
}

/// "LG 27GL850" for the monitor attached to GDI device `gdi` (e.g. \\.\DISPLAY1), from
/// what the monitor reports about itself. "Built-in display" for a laptop screen.
fn monitor_model(gdi: &str) -> Option<String> {
    use windows_sys::Win32::Devices::Display::*;
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 {
            return None;
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); np as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), null_mut()) != 0 {
            return None;
        }
        for p in paths.iter().take(np as usize) {
            let mut src: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut src.header) != 0 || from_wide(&src.viewGdiDeviceName) != gdi {
                continue;
            }
            let mut tgt: DISPLAYCONFIG_TARGET_DEVICE_NAME = std::mem::zeroed();
            tgt.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tgt.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            tgt.header.adapterId = p.targetInfo.adapterId;
            tgt.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut tgt.header) != 0 {
                return None;
            }
            let tech = tgt.outputTechnology;
            if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
            {
                return Some("Built-in display".into());
            }
            // EDID maker code: three 5-bit letters, big-endian.
            let id = tgt.edidManufactureId.swap_bytes();
            let code: String = [(id >> 10) & 31, (id >> 5) & 31, id & 31].iter().map(|&c| (b'A' + c as u8 - 1) as char).collect();
            let model = from_wide(&tgt.monitorFriendlyDeviceName).trim().to_string();
            let brand = monitor_brand(&code);
            return match (brand, model.is_empty()) {
                (Some(b), true) => Some(format!("{b} monitor")),
                (Some(b), false) if !model.to_lowercase().starts_with(&b.to_lowercase()) => Some(format!("{b} {model}")),
                (_, false) => Some(model),
                (None, true) => None,
            };
        }
        None
    }
}

fn monitor_info(m: HMONITOR) -> Option<Monitor> {
    unsafe {
        let mut mi: MONITORINFOEXW = std::mem::zeroed();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(m, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) == 0 {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let key = from_wide(&mi.szDevice);
        let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
        dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        let name = match monitor_model(&key) {
            Some(n) => n,
            None if EnumDisplayDevicesW(mi.szDevice.as_ptr(), 0, &mut dd, 0) != 0 => from_wide(&dd.DeviceString),
            None => String::new(),
        };
        let name = if name.is_empty() || name.starts_with("Generic") {
            let n: String = key.chars().filter(|c| c.is_ascii_digit()).collect();
            format!("Display {n}")
        } else {
            name
        };
        Some(Monitor {
            key,
            work: rect_from(&mi.monitorInfo.rcWork),
            scale: dx as f32 / 96.0,
            name,
            primary: mi.monitorInfo.dwFlags & 1 != 0,
            bounds: rect_from(&mi.monitorInfo.rcMonitor),
        })
    }
}

unsafe extern "system" fn enum_mon(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let v = &mut *(data as *mut Vec<Monitor>);
    if let Some(mi) = monitor_info(m) {
        v.push(mi);
    }
    1
}

/// All monitors, left to right (then top to bottom).
pub fn monitors() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = vec![];
    unsafe {
        EnumDisplayMonitors(null_mut(), std::ptr::null(), Some(enum_mon), &mut v as *mut _ as LPARAM);
    }
    v.sort_by_key(|m| (m.work.x, m.work.y));
    v
}

pub fn monitor_of_window(h: HWND) -> String {
    unsafe { monitor_info(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)) }
        .map(|m| m.key)
        .unwrap_or_default()
}

pub fn monitor_of_point(x: i32, y: i32) -> String {
    unsafe { monitor_info(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST)) }
        .map(|m| m.key)
        .unwrap_or_default()
}

unsafe extern "system" fn enum_win(h: HWND, data: LPARAM) -> BOOL {
    (*(data as *mut Vec<HWND>)).push(h);
    1
}

/// Top-level windows, topmost first.
pub fn top_level_windows() -> Vec<HWND> {
    let mut v: Vec<HWND> = vec![];
    unsafe { EnumWindows(Some(enum_win), &mut v as *mut _ as LPARAM) };
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn monitors_have_names() {
        for m in super::monitors() {
            println!("{} -> {} (primary: {})", m.key, m.name, m.primary);
            assert!(!m.name.is_empty());
        }
    }
}
