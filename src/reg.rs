//! Per-user registry bits: the remembered on/off state, "Run as administrator"
//! and "Start with Windows".

use crate::admin;
use crate::win::wide;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::System::Registry::*;

const APP_KEY: &str = r"Software\Lattice";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Lattice";

pub fn enabled() -> bool {
    let mut v: u32 = 1;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(APP_KEY).as_ptr(),
            wide("Enabled").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut v as *mut u32 as *mut c_void,
            &mut size,
        );
    }
    v != 0
}

pub fn set_enabled(on: bool) {
    let v: u32 = on as u32;
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(APP_KEY).as_ptr(),
            wide("Enabled").as_ptr(),
            REG_DWORD,
            &v as *const u32 as *const c_void,
            4,
        );
    }
}

/// "Run as administrator": relaunch elevated at start-up so admin windows can be tiled.
pub fn run_as_admin() -> bool {
    let mut v: u32 = 0;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(APP_KEY).as_ptr(),
            wide("RunAsAdmin").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut v as *mut u32 as *mut c_void,
            &mut size,
        );
    }
    v != 0
}

pub fn set_run_as_admin(on: bool) {
    let v: u32 = on as u32;
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(APP_KEY).as_ptr(),
            wide("RunAsAdmin").as_ptr(),
            REG_DWORD,
            &v as *const u32 as *const c_void,
            4,
        );
    }
}

fn run_key_set() -> bool {
    let mut size = 0u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(RUN_VALUE).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) == 0
    }
}

fn set_run_key(on: bool) {
    unsafe {
        if on {
            let exe = std::env::current_exe().unwrap_or_default();
            let cmd = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                wide(RUN_VALUE).as_ptr(),
                REG_SZ,
                cmd.as_ptr() as *const c_void,
                (cmd.len() * 2) as u32,
            );
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr());
        }
    }
}

/// Starts with Windows, either through the Run key or the elevated sign-in task.
pub fn autostart() -> bool {
    run_key_set() || admin::task_exists()
}

/// Turn "Start with Windows" on or off, picking the mechanism that fits "Run as administrator".
/// An elevated app can't start from the Run key without a UAC prompt at every sign-in, so
/// it uses a scheduled task instead (creating one needs us to be elevated already).
pub fn set_autostart(on: bool) {
    if !on {
        set_run_key(false);
        if admin::task_exists() {
            admin::delete_task();
        }
        return;
    }
    if run_as_admin() && admin::is_elevated() && admin::create_task() {
        set_run_key(false);
        return;
    }
    set_run_key(true);
    if admin::task_exists() && admin::is_elevated() {
        admin::delete_task();
    }
}
