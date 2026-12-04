//! Which virtual desktop a window is on, via the documented IVirtualDesktopManager.
//! windows-sys has no COM wrappers, so this calls the interface's vtable directly.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const CLSID_VDM: GUID = GUID::from_u128(0xaa509086_5ca9_4c25_8f95_589d3c07b48a);
const IID_IVDM: GUID = GUID::from_u128(0xa5cd92ff_29be_454c_8d04_d82879fb3f1b);

#[repr(C)]
struct VTable {
    query_interface: usize,
    add_ref: usize,
    release: usize,
    is_on_current: unsafe extern "system" fn(*mut c_void, HWND, *mut i32) -> i32,
    get_desktop_id: unsafe extern "system" fn(*mut c_void, HWND, *mut GUID) -> i32,
    move_to_desktop: usize,
}

thread_local! {
    static MGR: Cell<*mut c_void> = const { Cell::new(null_mut()) };
}

fn manager() -> *mut c_void {
    MGR.with(|m| {
        if m.get().is_null() {
            let mut p: *mut c_void = null_mut();
            let hr = unsafe { CoCreateInstance(&CLSID_VDM, null_mut(), CLSCTX_ALL, &IID_IVDM, &mut p) };
            if hr == 0 {
                m.set(p);
            }
        }
        m.get()
    })
}

/// The desktop's GUID as text, or None (no virtual desktops, pinned window, or error).
pub fn desktop_of(h: HWND) -> Option<String> {
    let mgr = manager();
    if mgr.is_null() {
        return None;
    }
    unsafe {
        let vt = &**(mgr as *mut *const VTable);
        let mut g: GUID = std::mem::zeroed();
        if (vt.get_desktop_id)(mgr, h, &mut g) != 0 {
            return None;
        }
        if g.data1 == 0 && g.data2 == 0 && g.data3 == 0 && g.data4 == [0; 8] {
            return None;
        }
        Some(format!("{:08x}-{:04x}-{:04x}-{}", g.data1, g.data2, g.data3, g.data4.iter().map(|b| format!("{b:02x}")).collect::<String>()))
    }
}

/// The desktop's GUID as raw bytes (same layout Explorer stores in the registry).
pub fn desktop_guid(h: HWND) -> Option<[u8; 16]> {
    let mgr = manager();
    if mgr.is_null() || h.is_null() {
        return None;
    }
    unsafe {
        let vt = &**(mgr as *mut *const VTable);
        let mut g: GUID = std::mem::zeroed();
        if (vt.get_desktop_id)(mgr, h, &mut g) != 0 {
            return None;
        }
        let b: [u8; 16] = std::mem::transmute(g);
        if b == [0; 16] { None } else { Some(b) }
    }
}
