//! Launch shortcuts: the default mail app, default browser, File Explorer, Command
//! Prompt, PowerShell, and the apps you add yourself in Settings → Apps.
//!
//! When Lattice runs as administrator, anything it starts directly would run as
//! administrator too, including your browser. So in that case the launch is handed
//! to the desktop's own shell (Explorer), which runs with your normal rights.

use crate::admin;
use crate::config::{CustomApp, LaunchApp};
use crate::win::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::UI::Shell::{
    AssocQueryStringW, ShellExecuteW, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_SHOWNORMAL};

/// The app registered for a protocol such as "https" or "mailto": `ASSOCSTR_EXECUTABLE`
/// gives its exe, or for a Store app (which can't be started from its exe) `ASSOCSTR_APPID`.
fn assoc(protocol: &str, what: ASSOCSTR) -> Option<String> {
    let proto = wide(protocol);
    let verb = wide("open");
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let hr = unsafe { AssocQueryStringW(ASSOCF_NONE as _, what, proto.as_ptr(), verb.as_ptr(), buf.as_mut_ptr(), &mut len) };
    if hr != 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    (!s.trim().is_empty()).then_some(s)
}

/// What to open for the app registered to handle `protocol`.
fn default_app(protocol: &str) -> Option<String> {
    let exe = assoc(protocol, ASSOCSTR_EXECUTABLE);
    let packaged = exe.as_deref().map_or(true, |e| e.to_ascii_lowercase().contains(r"\windowsapps\"));
    if !packaged {
        return exe;
    }
    assoc(protocol, ASSOCSTR_APPID).map(|id| format!(r"shell:AppsFolder\{id}"))
}

fn system32(exe: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{root}\System32\{exe}")
}

fn shell_open(file: &str, args: &str, dir: Option<&str>) -> bool {
    let (verb, file, args) = (wide("open"), wide(file), wide(args));
    let dir = dir.map(wide);
    let r = unsafe {
        ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), args.as_ptr(), dir.as_ref().map_or(null(), |d| d.as_ptr()), SW_SHOWNORMAL)
    };
    r as isize > 32
}

/// Ask the desktop's Explorer to run `file`, so it gets Explorer's normal rights rather
/// than ours. This is the documented route: desktop folder view → IShellDispatch2.
fn shell_open_unelevated(file: &str, args: &str, dir: &str) -> windows::core::Result<()> {
    use windows::core::{Interface, BSTR};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Com::{CoCreateInstance, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER};
    use windows::Win32::UI::Shell::*;
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut hwnd = 0i32;
        let loc = VARIANT::from(CSIDL_DESKTOP as i32);
        let disp = windows.FindWindowSW(&loc, &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let sp: IServiceProvider = disp.cast()?;
        let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let bg: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
        let folder: IShellFolderViewDual = bg.cast()?;
        let shell: IShellDispatch2 = folder.Application()?.cast()?;
        shell.ShellExecute(
            &BSTR::from(file),
            &VARIANT::from(BSTR::from(args)),
            &VARIANT::from(BSTR::from(dir)),
            &VARIANT::from(BSTR::from("open")),
            &VARIANT::from(SW_SHOWNORMAL as i32),
        )
    }
}

/// Start `file` with `args` at the user's normal rights.
fn run(file: &str, args: &str) -> bool {
    // The keypress gave us the right to set the foreground window; pass it on.
    unsafe { AllowSetForegroundWindow(u32::MAX) };
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    if admin::is_elevated() {
        if shell_open_unelevated(file, args, &home).is_ok() {
            return true;
        }
        // No Explorer desktop to ask: going through explorer.exe also drops our rights,
        // but can't pass arguments.
        if args.trim().is_empty() {
            return shell_open("explorer.exe", &format!("\"{file}\""), None);
        }
        return false;
    }
    shell_open(file, args, (!home.is_empty()).then_some(home.as_str()))
}

/// Open a built-in app. Err is a short message for the on-screen badge.
pub fn launch(app: LaunchApp) -> Result<(), String> {
    let target = match app {
        LaunchApp::Email => default_app("mailto").ok_or("No default email app is set in Windows")?,
        LaunchApp::Browser => default_app("https").ok_or("No default web browser is set in Windows")?,
        // A new explorer.exe hands over to the running shell, so it's never elevated.
        LaunchApp::Explorer => return if shell_open("explorer.exe", "", None) { Ok(()) } else { Err("Couldn't open File Explorer".into()) },
        LaunchApp::Cmd => system32("cmd.exe"),
        LaunchApp::PowerShell => system32(r"WindowsPowerShell\v1.0\powershell.exe"),
    };
    if run(&target, "") { Ok(()) } else { Err(format!("Couldn't open {}", name(app))) }
}

/// Open one of your own app shortcuts.
pub fn launch_custom(app: &CustomApp) -> Result<(), String> {
    let path = app.path.trim().trim_matches('"');
    let label = if app.name.trim().is_empty() { path } else { app.name.trim() };
    if path.is_empty() {
        return Err(format!("{label}: no app chosen"));
    }
    let path = expand_env(path);
    if run(&path, app.args.trim()) { Ok(()) } else { Err(format!("Couldn't open {label}")) }
}

/// Let the user pick an app (or a shortcut, script or file) to open. Start-menu shortcuts
/// are kept as .lnk files rather than followed, so they keep their arguments and icon.
pub fn browse(owner: isize) -> Option<String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filters = [
            COMDLG_FILTERSPEC { pszName: w!("Apps and shortcuts"), pszSpec: w!("*.exe;*.lnk;*.url;*.bat;*.cmd;*.ps1;*.msc") },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ];
        let _ = dlg.SetFileTypes(&filters);
        let _ = dlg.SetTitle(w!("Choose an app for this shortcut"));
        let opts = dlg.GetOptions().ok()?;
        let _ = dlg.SetOptions(opts | FOS_NODEREFERENCELINKS | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM);
        // Start in the Start menu's Programs folder, where most apps have a shortcut.
        let programs = std::env::var("ProgramData").map(|p| format!(r"{p}\Microsoft\Windows\Start Menu\Programs")).unwrap_or_default();
        let pw = wide(&programs);
        if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(pw.as_ptr()), None) {
            let _ = dlg.SetFolder(&folder);
        }
        dlg.Show(Some(HWND(owner as *mut _))).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Installed apps as Start's "All apps" lists them (desktop and Store apps), as
/// (name, target) pairs. The target opens the app the same way Start does.
#[cfg(test)]
pub fn installed_apps() -> Vec<(String, String)> {
    enumerate_apps().into_iter().map(|(n, p, _)| (n, p)).collect()
}

/// Send the installed-apps list to the Settings page, then their icons, from a
/// background thread so Settings stays responsive while ~200 icons load.
pub fn installed_apps_async(main: isize) {
    std::thread::spawn(move || unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let apps = enumerate_apps();
        let list: Vec<serde_json::Value> = apps.iter().map(|(n, p, _)| serde_json::json!({ "name": n, "path": p })).collect();
        crate::settings::send_from_thread(main, serde_json::json!({ "type": "installed", "list": list }).to_string());
        for chunk in apps.chunks(24) {
            let icons: serde_json::Map<String, serde_json::Value> = chunk
                .iter()
                .filter_map(|(_, p, item)| crate::icons::icon_data_url(item, 32).map(|u| (p.clone(), u.into())))
                .collect();
            crate::settings::send_from_thread(main, serde_json::json!({ "type": "icons", "icons": icons }).to_string());
        }
        drop(apps);
        windows::Win32::System::Com::CoUninitialize();
    });
}

fn enumerate_apps() -> Vec<(String, String, windows::Win32::UI::Shell::IShellItem)> {
    use windows::Win32::UI::Shell::*;
    let mut out = vec![];
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else { return out };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut batch: [Option<IShellItem>; 32] = Default::default();
            let mut got = 0u32;
            if items.Next(&mut batch, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            for item in batch.iter().take(got as usize).flatten() {
                let text = |sigdn| {
                    item.GetDisplayName(sigdn).ok().and_then(|p| {
                        let s = p.to_string().ok();
                        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                        s
                    })
                };
                let (Some(name), Some(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) else { continue };
                let lower = name.to_ascii_lowercase();
                // Uninstallers, readmes and help links clutter the list.
                if lower.starts_with("uninstall") || lower.contains("readme") || id.starts_with("http") {
                    continue;
                }
                out.push((name, format!(r"shell:AppsFolder\{id}"), item.clone()));
            }
            if got < batch.len() as u32 {
                break;
            }
        }
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0) && a.1 == b.1);
    out
}

#[cfg(test)]
pub fn first_icon() -> Option<String> {
    enumerate_apps().iter().find_map(|(_, _, i)| crate::icons::icon_data_url(i, 32))
}

/// `LATTICE_ICON_SHEET=path cargo test icon_sheet -- --ignored` writes a page of icons to look at.
#[cfg(test)]
#[test]
#[ignore]
fn icon_sheet() {
    unsafe { windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2) };
    let html: String = enumerate_apps()
        .iter()
        .take(40)
        .filter_map(|(n, _, i)| crate::icons::icon_data_url(i, 32).map(|u| format!("<div><img src=\"{u}\" width=32 height=32> {n}</div>")))
        .collect();
    std::fs::write(std::env::var("LATTICE_ICON_SHEET").unwrap(), format!("<body style='background:#202020;color:#eee;font:13px Segoe UI;columns:3'>{html}</body>")).unwrap();
}

/// Expand %VARS% so paths like %LOCALAPPDATA%\Programs\… work.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.split('%');
    out.push_str(parts.next().unwrap_or(""));
    let rest: Vec<&str> = parts.collect();
    let mut i = 0;
    while i < rest.len() {
        if i + 1 < rest.len() {
            match std::env::var(rest[i]) {
                Ok(v) if !rest[i].is_empty() => {
                    out.push_str(&v);
                    out.push_str(rest[i + 1]);
                }
                _ => {
                    out.push('%');
                    out.push_str(rest[i]);
                    out.push('%');
                    out.push_str(rest[i + 1]);
                }
            }
            i += 2;
        } else {
            out.push('%');
            out.push_str(rest[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_installed_apps() {
        unsafe { windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2) };
        let apps = super::installed_apps();
        assert!(apps.len() > 5, "expected installed apps, got {}", apps.len());
        assert!(apps.iter().all(|(_, p)| p.starts_with(r"shell:AppsFolder\")));
        for (n, p) in apps.iter().take(8) {
            println!("{n}  ->  {p}");
        }
        println!("total: {}", apps.len());
        let icon = super::first_icon().expect("an icon");
        assert!(icon.starts_with("data:image/png;base64,iVBORw0KGgo"));
        println!("icon bytes (base64): {}", icon.len());
    }

    #[test]
    fn expands_env_vars() {
        std::env::set_var("LATTICE_T", "X");
        assert_eq!(super::expand_env(r"%LATTICE_T%\a%NOPE%b%"), r"X\a%NOPE%b%");
    }
}

pub fn name(app: LaunchApp) -> &'static str {
    match app {
        LaunchApp::Email => "email",
        LaunchApp::Browser => "the web browser",
        LaunchApp::Explorer => "File Explorer",
        LaunchApp::Cmd => "Command Prompt",
        LaunchApp::PowerShell => "PowerShell",
    }
}
