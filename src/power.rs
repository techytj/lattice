//! Shut down / restart shortcuts. Uses the same request as Start's power menu, so apps
//! with unsaved work still get the chance to ask you to save.

use crate::win::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Shutdown::*;
use windows_sys::Win32::System::Threading::*;

/// Every process holds the shutdown right but has it switched off until it asks.
pub fn enable_shutdown_privilege() -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut tp: TOKEN_PRIVILEGES = std::mem::zeroed();
        tp.PrivilegeCount = 1;
        tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        let ok = LookupPrivilegeValueW(null(), wide("SeShutdownPrivilege").as_ptr(), &mut tp.Privileges[0].Luid) != 0
            && AdjustTokenPrivileges(token, 0, &tp, 0, null_mut(), null_mut()) != 0
            && GetLastError() == ERROR_SUCCESS;
        CloseHandle(token);
        ok
    }
}

/// Shut down (with Fast Startup, like Start does) or restart.
pub fn power(restart: bool) -> Result<(), String> {
    if !enable_shutdown_privilege() {
        return Err("Windows didn't let Lattice shut down the PC.".into());
    }
    let flags = if restart { EWX_REBOOT } else { EWX_SHUTDOWN | EWX_POWEROFF | EWX_HYBRID_SHUTDOWN };
    let reason = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    if unsafe { ExitWindowsEx(flags, reason) } == 0 {
        return Err(format!("Windows couldn't {} (error {}).", if restart { "restart" } else { "shut down" }, unsafe { GetLastError() }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn can_enable_shutdown_privilege() {
        // Only switches the right on for this test process; doesn't shut anything down.
        assert!(super::enable_shutdown_privilege());
    }
}
