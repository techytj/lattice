//! Low-level keyboard hook. A hook (rather than RegisterHotKey) lets Lattice claim
//! Win+Alt combos that Windows has already reserved, the same way Krohnkite owns Meta.
//!
//! The hook must return fast, so it only matches the key and posts the action to the
//! main window; all real work happens in the message loop.

use crate::config::{Action, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_ACTION: u32 = WM_APP + 1;
/// Sent while recording a shortcut: wparam = mods << 16 | vk.
pub const WM_APP_RECORDED: u32 = WM_APP + 6;

struct State {
    target: HWND,
    binds: HashMap<(u8, u32), Action>,
    actions: Vec<Action>,
    enabled: bool,
    recording: bool,
    swallowed: HashSet<u32>,
    hook: HHOOK,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        target: null_mut(),
        binds: HashMap::new(),
        actions: vec![],
        enabled: true,
        recording: false,
        swallowed: HashSet::new(),
        hook: null_mut(),
    });
}

pub fn install(target: HWND) -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.target = target;
        let h = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc_), null_mut(), 0) };
        s.hook = h;
        !h.is_null()
    })
}

pub fn uninstall() {
    STATE.with(|s| {
        let s = s.borrow();
        if !s.hook.is_null() {
            unsafe { UnhookWindowsHookEx(s.hook) };
        }
    });
}

pub fn set_bindings(binds: std::collections::BTreeMap<(u8, u32), Action>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.actions = binds.values().copied().collect();
        s.binds = binds.into_iter().collect();
    });
}

/// Look up the action posted with WM_APP_ACTION (wparam is an index into `actions`).
pub fn action_at(i: usize) -> Option<Action> {
    STATE.with(|s| s.borrow().actions.get(i).copied())
}

/// While recording, the next key combo is captured for the Settings window
/// instead of running an action (and doesn't reach any app).
pub fn set_recording(on: bool) {
    STATE.with(|s| s.borrow_mut().recording = on);
}

pub fn set_enabled(on: bool) {
    STATE.with(|s| s.borrow_mut().enabled = on);
}

fn down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

fn current_mods() -> u8 {
    let mut m = 0;
    if down(0x10) {
        m |= MOD_SHIFT;
    }
    if down(0x11) {
        m |= MOD_CTRL;
    }
    if down(0x12) {
        m |= MOD_ALT;
    }
    if down(0x5B) || down(0x5C) {
        m |= MOD_WIN;
    }
    m
}

fn is_modifier(vk: u32) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

unsafe extern "system" fn proc_(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(lp as *const KBDLLHOOKSTRUCT);
        // Skip only our own synthetic keys (the Start-menu mask), so remappers
        // and automation tools can still trigger Lattice shortcuts.
        let ours = k.flags & LLKHF_INJECTED != 0 && k.dwExtraInfo == crate::win::OUR_KEY_TAG;
        if !ours && !is_modifier(k.vkCode) {
            let msg = wp as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let eat = STATE.with(|s| {
                let Ok(mut s) = s.try_borrow_mut() else { return false };
                if is_down && s.recording {
                    s.recording = false;
                    s.swallowed.insert(k.vkCode);
                    crate::win::send_mask_key();
                    let packed = ((current_mods() as usize) << 16) | k.vkCode as usize;
                    PostMessageW(s.target, WM_APP_RECORDED, packed, 0);
                    return true;
                }
                if is_down {
                    let Some(&action) = s.binds.get(&(current_mods(), k.vkCode)) else { return false };
                    if !s.enabled && action != Action::ToggleEnabled {
                        return false;
                    }
                    let idx = s.actions.iter().position(|a| *a == action).unwrap_or(0);
                    s.swallowed.insert(k.vkCode);
                    // Mask right now, while Win/Alt are still held. Doing it later from
                    // the message loop can lose the race with the Win key-up when the
                    // app is busy, and then Windows opens Start / Search.
                    crate::win::send_mask_key();
                    PostMessageW(s.target, WM_APP_ACTION, idx, 0);
                    true
                } else {
                    s.swallowed.remove(&k.vkCode)
                }
            });
            if eat {
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}
