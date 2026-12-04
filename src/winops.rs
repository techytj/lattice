//! Window-management actions that act on Windows itself rather than on the tiling:
//! virtual desktops, Task View, ending a task, cycling one app's windows.
//! These mirror KDE's KWin shortcuts (Meta+1..9, Meta+Tab, Meta+Ctrl+Esc, Meta+` …).

use crate::win;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------- key injection

fn held(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

fn key(vk: u16, up: bool) -> INPUT {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki.wVk = vk;
    i.Anonymous.ki.dwExtraInfo = win::OUR_KEY_TAG;
    let ext = matches!(vk, 0x25..=0x28 | 0x5B | 0x5C);
    i.Anonymous.ki.dwFlags = if up { KEYEVENTF_KEYUP } else { 0 } | if ext { KEYEVENTF_EXTENDEDKEY } else { 0 };
    i
}

/// Press `keys` together (modifiers first) as Windows' own shortcut. Modifiers the user
/// is still holding from the Lattice shortcut, but that aren't part of `keys`, are let go
/// first so they don't change the meaning (Win+Shift+Tab → Win+Ctrl+Left, not +Shift).
/// A Win key the user is already holding is used as is.
pub fn tap(keys: &[u16]) {
    let mut seq: Vec<INPUT> = vec![];
    for m in [VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU] {
        let generic = match m {
            VK_LSHIFT | VK_RSHIFT => VK_SHIFT,
            VK_LCONTROL | VK_RCONTROL => VK_CONTROL,
            _ => VK_MENU,
        };
        if held(m) && !keys.contains(&generic) {
            seq.push(key(m, true));
        }
    }
    let win_held = held(VK_LWIN) || held(VK_RWIN);
    let press: Vec<u16> = keys.iter().copied().filter(|&k| !(k == VK_LWIN && win_held)).collect();
    for &k in &press {
        seq.push(key(k, false));
    }
    for &k in press.iter().rev() {
        seq.push(key(k, true));
    }
    unsafe { SendInput(seq.len() as u32, seq.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

// ---------------------------------------------------------------- virtual desktops

fn reg_binary(path: &str, value: &str) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let (p, v) = (win::wide(path), win::wide(value));
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, p.as_ptr(), v.as_ptr(), RRF_RT_REG_BINARY, null_mut(), null_mut(), &mut size) != 0 || size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if RegGetValueW(HKEY_CURRENT_USER, p.as_ptr(), v.as_ptr(), RRF_RT_REG_BINARY, null_mut(), buf.as_mut_ptr() as *mut c_void, &mut size) != 0 {
            return None;
        }
        buf.truncate(size as usize);
        Some(buf)
    }
}

const VD: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

/// (number of desktops, index of the current one).
fn desktops() -> (usize, usize) {
    let ids: Vec<[u8; 16]> = reg_binary(VD, "VirtualDesktopIDs")
        .map(|b| b.chunks_exact(16).map(|c| c.try_into().unwrap()).collect())
        .unwrap_or_default();
    if ids.len() < 2 {
        return (ids.len().max(1), 0);
    }
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    let cur = reg_binary(VD, "CurrentVirtualDesktop")
        .or_else(|| reg_binary(&format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo\{session}\VirtualDesktops"), "CurrentVirtualDesktop"))
        .and_then(|b| b.get(..16).map(|s| <[u8; 16]>::try_from(s).unwrap()))
        .or_else(|| crate::vd::desktop_guid(win::foreground()));
    let idx = cur.and_then(|c| ids.iter().position(|i| *i == c)).unwrap_or(0);
    (ids.len(), idx)
}

fn step_desktops(delta: i32) {
    let arrow = if delta > 0 { VK_RIGHT } else { VK_LEFT };
    for _ in 0..delta.unsigned_abs() {
        tap(&[VK_LWIN, VK_CONTROL, arrow]);
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

/// Go to desktop `n` (1-based). Like KDE's dynamic desktops, missing ones are created.
pub fn go_to_desktop(n: usize) {
    let (count, cur) = desktops();
    if n > count {
        step_desktops((count - 1) as i32 - cur as i32);
        for _ in count..n {
            tap(&[VK_LWIN, VK_CONTROL, b'D' as u16]);
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    } else {
        step_desktops(n as i32 - 1 - cur as i32);
    }
}

/// Next / previous desktop, wrapping round like KDE does.
pub fn cycle_desktop(forward: bool) {
    let (count, cur) = desktops();
    if count < 2 {
        return;
    }
    let target = if forward { (cur + 1) % count } else { (cur + count - 1) % count };
    step_desktops(target as i32 - cur as i32);
}

/// Windows' Task View, the nearest thing to KDE's Overview / Present Windows.
pub fn task_view() {
    tap(&[VK_LWIN, VK_TAB]);
}

// ---------------------------------------------------------------- windows

/// Force-quit the app that owns `h` (KDE's Kill Window). Never the shell or Lattice.
pub fn kill(h: HWND) -> Result<String, String> {
    if !win::is_user_window(h) {
        return Err("No window to end".into());
    }
    let exe = win::exe_name(h);
    if ["explorer.exe", "lattice.exe", "dwm.exe", "csrss.exe", "winlogon.exe"].contains(&exe.as_str()) {
        return Err(format!("Won't end {exe}"));
    }
    unsafe {
        let p = OpenProcess(PROCESS_TERMINATE, 0, win::pid(h));
        if p.is_null() {
            return Err(format!("Can't end {exe} (needs admin?)"));
        }
        let ok = TerminateProcess(p, 1);
        CloseHandle(p);
        if ok == 0 {
            return Err(format!("Can't end {exe}"));
        }
    }
    Ok(format!("Ended {exe}"))
}

/// The window menu (move, size, close …), as Alt+Space would open it.
pub fn window_menu(h: HWND) {
    if win::is_user_window(h) {
        unsafe { PostMessageW(h, WM_SYSCOMMAND, SC_KEYMENU as usize, b' ' as isize) };
    }
}

/// Focus the next / previous window of the same app (KDE's Alt+` ).
pub fn cycle_app_windows(fg: HWND, forward: bool) {
    if fg.is_null() {
        return;
    }
    let exe = win::exe_name(fg);
    let mut list: Vec<HWND> = win::top_level_windows().into_iter().filter(|&h| win::is_app_window(h) && win::exe_name(h) == exe).collect();
    if list.len() < 2 {
        return;
    }
    list.sort_by_key(|&h| h as usize);
    let i = list.iter().position(|&h| h == fg).unwrap_or(0);
    let n = list.len();
    let next = list[if forward { (i + 1) % n } else { (i + n - 1) % n }];
    win::focus(next);
}

/// Bring back the most recently minimised window (pairs with Minimize).
pub fn restore_last_minimized() -> bool {
    // top_level_windows is in z-order; the freshest minimised window is nearest the top.
    if let Some(h) = win::top_level_windows().into_iter().find(|&h| win::is_app_window(h) && win::minimized(h)) {
        win::focus(h);
        return true;
    }
    false
}

pub fn minimize(h: HWND) {
    if win::is_user_window(h) {
        unsafe { ShowWindow(h, SW_MINIMIZE) };
    }
}

pub fn toggle_maximize(h: HWND) {
    if win::is_user_window(h) {
        unsafe { ShowWindow(h, if win::maximized(h) { SW_RESTORE } else { SW_MAXIMIZE }) };
    }
}
