//! Keeps new windows invisible until they're in their tile, so they don't flash at
//! the app's default spot first.
//!
//! Making another app's window transparent means changing its style, which Windows
//! delivers to that app's own thread. A busy app (any app that's just opening a window)
//! can take a long time to get to it, so all of that happens on this module's own
//! thread and Lattice's main thread never waits.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

enum Cmd {
    Hide(isize),
    Alpha(isize, u8),
    Unhide(isize),
}

static TX: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

pub fn start() {
    let (tx, rx) = channel::<Cmd>();
    let _ = TX.set(Mutex::new(tx));
    std::thread::spawn(move || {
        // Windows we made layered, and the alpha we last gave them.
        let mut ours: HashMap<isize, u8> = HashMap::new();
        for cmd in rx {
            unsafe {
                match cmd {
                    Cmd::Hide(h) => {
                        let w = h as HWND;
                        let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
                        if IsWindow(w) == 0 || ex & WS_EX_LAYERED != 0 {
                            continue; // gone, or the app does its own transparency
                        }
                        SetWindowLongW(w, GWL_EXSTYLE, (ex | WS_EX_LAYERED) as i32);
                        if SetLayeredWindowAttributes(w, 0, 0, LWA_ALPHA) != 0 {
                            ours.insert(h, 0);
                        } else {
                            SetWindowLongW(w, GWL_EXSTYLE, ex as i32);
                        }
                    }
                    Cmd::Alpha(h, a) => {
                        if let Some(cur) = ours.get_mut(&h) {
                            if still_ours(h as HWND, *cur) && SetLayeredWindowAttributes(h as HWND, 0, a, LWA_ALPHA) != 0 {
                                *cur = a;
                            }
                        }
                    }
                    Cmd::Unhide(h) => {
                        let Some(cur) = ours.remove(&h) else { continue };
                        let w = h as HWND;
                        // If the app has since made itself layered on purpose, leave it be.
                        if IsWindow(w) == 0 || !still_ours(w, cur) {
                            continue;
                        }
                        let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
                        SetWindowLongW(w, GWL_EXSTYLE, (ex & !WS_EX_LAYERED) as i32);
                        // GPU-drawn apps especially need a nudge to repaint without the layer.
                        RedrawWindow(w, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN | RDW_ERASE);
                    }
                }
            }
        }
    });
}

/// Is the window still layered with exactly the alpha we gave it?
unsafe fn still_ours(w: HWND, alpha: u8) -> bool {
    let (mut key, mut a, mut flags) = (0u32, 0u8, 0u32);
    GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0
        && GetLayeredWindowAttributes(w, &mut key, &mut a, &mut flags) != 0
        && flags & LWA_ALPHA != 0
        && a == alpha
}

fn send(c: Cmd) {
    if let Some(tx) = TX.get() {
        let _ = tx.lock().unwrap().send(c);
    }
}

pub fn hide(h: HWND) {
    send(Cmd::Hide(h as isize));
}
pub fn set_alpha(h: HWND, a: u8) {
    send(Cmd::Alpha(h as isize, a));
}
pub fn unhide(h: HWND) {
    send(Cmd::Unhide(h as isize));
}

/// Worth hiding the moment it's created? A top-level, unowned window with a title bar
/// or resizable frame: what an app's main window looks like before it's shown.
pub fn candidate_at_create(h: HWND) -> bool {
    unsafe {
        if GetAncestor(h, GA_ROOT) != h || !GetWindow(h, GW_OWNER).is_null() {
            return false;
        }
    }
    let st = crate::win::style(h);
    let ex = crate::win::ex_style(h);
    if st & WS_CHILD != 0 || ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST) != 0 {
        return false;
    }
    if st & WS_CAPTION != WS_CAPTION && st & WS_THICKFRAME == 0 {
        return false;
    }
    // Apps create plenty of windows they never show (message and helper windows), many
    // with a bare caption only. Real app windows have a system menu and can be resized,
    // minimised or maximised. Hiding the others would only give a busy app more to do.
    if st & WS_SYSMENU == 0 || st & (WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX) == 0 {
        return false;
    }
    let cls = crate::win::class_name(h);
    if cls == "#32770" || crate::win::is_shell_class(&cls) {
        return false;
    }
    let lower = cls.to_ascii_lowercase();
    !HELPER_WORDS.iter().any(|w| lower.contains(w))
}

/// Window classes with these in their name are background helpers, never shown.
const HELPER_WORDS: &[&str] = &[
    "message", "notification", "hidden", "helper", "invisible", "adapter", "listener", "watcher", "observer", "moniker",
    "broker", "service", "uiainvoke", "socket", "session",
];

#[cfg(test)]
mod tests {
    #[test]
    fn helper_words_spare_real_apps() {
        for cls in ["CabinetWClass", "Notepad", "ApplicationFrameWindow", "Chrome_WidgetWin_1", "CASCADIA_HOSTING_WINDOW_CLASS", "MozillaWindowClass", "Qt5152QWindowIcon", "SunAwtFrame"] {
            let l = cls.to_ascii_lowercase();
            assert!(!super::HELPER_WORDS.iter().any(|w| l.contains(w)), "{cls}");
        }
    }
}
