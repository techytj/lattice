//! "Run as administrator": elevation checks, relaunching elevated, and the scheduled
//! task that starts Lattice elevated at sign-in without a UAC prompt.
//!
//! Windows won't let a normal process move windows that belong to an elevated one
//! (Task Manager, admin terminals, installers), and a normal keyboard hook goes deaf
//! while one of those has focus. Running Lattice elevated fixes both.

use crate::win::wide;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const TASK_NAME: &str = "Lattice";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Whether the sign-in task exists, cached so the tray menu doesn't spawn schtasks.
static TASK: AtomicBool = AtomicBool::new(false);

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut e as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}

/// Start this exe again elevated, with `args`. Err(ERROR_CANCELLED) if the UAC prompt was declined.
pub fn relaunch_elevated(args: &[&str]) -> Result<(), u32> {
    let exe = std::env::current_exe().map_err(|_| ERROR_FILE_NOT_FOUND)?;
    let params = args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ");
    let (verb, file, params) = (wide("runas"), wide(&exe.display().to_string()), wide(&params));
    unsafe {
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOASYNC;
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = file.as_ptr();
        sei.lpParameters = params.as_ptr();
        sei.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut sei) != 0 { Ok(()) } else { Err(GetLastError()) }
    }
}

fn schtasks(args: &[&str]) -> bool {
    let exe = std::env::var("SystemRoot").map(|r| format!(r"{r}\System32\schtasks.exe")).unwrap_or("schtasks.exe".into());
    Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Re-read whether the sign-in task exists. Call once at startup.
pub fn refresh_task() {
    TASK.store(schtasks(&["/Query", "/TN", TASK_NAME]), Ordering::Relaxed);
}

pub fn task_exists() -> bool {
    TASK.load(Ordering::Relaxed)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Create (or replace) the sign-in task that starts Lattice elevated. Needs elevation.
pub fn create_task() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(d), Ok(u)) => format!("{d}\\{u}"),
        (_, Ok(u)) => u,
        _ => return false,
    };
    let (user, exe) = (xml_escape(&user), xml_escape(&exe.display().to_string()));
    // schtasks' own flags would give the task a 72-hour run limit and stop it on battery,
    // which would kill Lattice, so it's described in XML instead.
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Lattice as administrator when you sign in, so it can tile apps that run as administrator.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>
"#
    );
    let path = std::env::temp_dir().join("lattice-task.xml");
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(|c| c.to_le_bytes()));
    if std::fs::write(&path, bytes).is_err() {
        return false;
    }
    let ok = schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &path.display().to_string(), "/F"]);
    let _ = std::fs::remove_file(&path);
    refresh_task();
    ok
}

/// Remove the sign-in task. Needs elevation, since the task runs elevated.
pub fn delete_task() -> bool {
    let ok = schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]);
    refresh_task();
    ok
}
