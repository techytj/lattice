# Lattice

Automatic tiling for Windows 10 and 11, modelled on [Krohnkite](https://github.com/esjeon/krohnkite) for KDE.
Windows are arranged side by side so nothing overlaps, and you drive it from the keyboard.
It runs from the system tray and you can pause it at any time.

![icon](res/lattice.png)

## Install

Download `Lattice-Setup-x.y.z.exe` and run it. It installs for your user only, so it doesn't ask for admin rights.
It can start with Windows, and you can uninstall it from *Settings → Apps*.

## Use

- **Click the tray icon** to open Settings. **Right-click** it for layouts, pause/resume, and quit.
- The default shortcuts copy a typical Krohnkite setup, with **Win** in place of Meta:

| Keys | Does |
|---|---|
| `Win` + arrows | Focus the window in that direction (carries on to the next monitor) |
| `Win+Shift` + arrows | Move the window that way |
| `Win+=` / `Win+-` | Grow / shrink width |
| `Win+Shift+=` / `Win+Shift+-` | Grow / shrink height |
| `Win+\` / `Win+Shift+\` | Next / previous layout |
| `Win+J` | Rotate the split around this window |
| `Win+T` | Float / tile this window |
| `Win+Alt+P` | Pause / resume |

KDE's window shortcuts come along too (your Plasma bindings, Meta → Win):

| Keys | Does |
|---|---|
| `Win+W` / `Win+Q` | Close window |
| `Win+M` / `Win+Backspace` | Minimise / restore (un-maximise, or bring back the last minimised) |
| `Win+Alt+F` / `Win+F` | Maximise / full screen (covers the taskbar; press again to undo) |
| `Win+Ctrl+Esc` | Force-quit the focused app |
| `Alt+F3` | Window menu |
| ``Alt+` `` / ``Alt+Shift+` `` | Next / previous window of the same app |
| `Win+1` … `Win+0` | Go to desktop 1–10 (creates it if needed) |
| `Win+Tab` / `Win+Shift+Tab` | Next / previous desktop |
| `Win+G` | Overview (Task View) |
| `Win+Alt` + arrows | Focus in that direction (same as Win+arrows) |
| `Win+Ctrl+Shift` + arrows | Send window to the monitor that way |
| `Ctrl+Alt+Tab` | Focus next monitor |
| `Win+F5` / `Win+F6` | Pointer to focused window / screen centre |
| `Win+Alt+Del` / `Win+Alt+Shift+Del` | Shut down / restart the PC (asks first; apps with unsaved work still prompt) |

Windows has no way for another app to move a window to a different virtual desktop, so KDE's
Win+Shift+1…9 isn't included. Win+D (show desktop) and Win+Ctrl+Left/Right already do the same as KDE.

Every action can be bound in *Settings → Shortcuts*: click **+** and press the keys. Lattice can take over
shortcuts Windows uses (like Win+arrows for Snap) and gives them back while paused. Windows won't let any app use
Win+L or Ctrl+Alt+Del, so Krohnkite's Meta+L is on `Win+\` instead.

With the mouse, drag a window onto another one to swap them, or onto another monitor to move it there.
Maximise a window to lift it out of the tiling until you restore it. Apps that open already maximised
(browsers, Explorer) are tiled like any other window.

**Layouts:** Binary Tree, Columns, Tile, Monocle, Three Column, Spiral, Spread, Stair, Quarter, Floating.
Every monitor, and every virtual desktop, keeps its own layout.

## Settings

*Settings* (tray click, Start menu, or `lattice.exe --settings`) covers everything:

- **Tiling:** which layouts you cycle through and in what order, the default, previews for 1–6 windows,
  and an automatic layout for each window count (say, Monocle for one window and Columns for 2–3).
- **Shortcuts:** record, add, remove or reset any shortcut, with clashes flagged.
- **General:** gaps, a coloured border around the active window (thickness, accent or custom colour),
  pointer-follows-focus, where new windows go, start with Windows, run as administrator.
- **Apps:** shortcuts that open apps, including your own (see below).
- **Window rules:** apps that always float or are left alone. You can pick them from your open windows.
- **Monitors:** how your screens are arranged, and the layout on each.

**Run as administrator** (*Settings → General*, or the tray menu) lets Lattice tile apps that run as
administrator, such as Task Manager, admin terminals and installers. It also keeps your shortcuts working
while one of them is in front. Windows asks for permission once when you turn it on. With Start with Windows on,
Lattice then starts at sign-in through a scheduled task, so you don't get a prompt every time. Without it, Windows
won't let Lattice move those apps, so they stay floating, and shortcuts are ignored while one has focus.

**App shortcuts** (*Settings → Apps*) open apps from the keyboard:

| Keys | Opens |
|---|---|
| `Win+Shift+M` | Your default email app |
| `Win+Shift+B` | Your default web browser |
| `Win+E` | File Explorer |
| `Win+Enter` | PowerShell |
| `Win+Alt+Enter` | Command Prompt |

Click **Add an app** and pick from your installed apps (the same list as Start's *All apps*, Store apps included),
then press the keys you want. **Browse…** gives any other program, script, file or folder its own shortcut. Apps always open with your normal rights, even when Lattice runs as administrator.

Changes save straight away to `%APPDATA%\Lattice\config.toml`.

To control Lattice from scripts, AutoHotkey or a Stream Deck, run `lattice.exe --do <action>`, for example `lattice.exe --do next_layout`.

## Limits

- Windows running as administrator can't be moved by a normal app. To tile those too, turn on *Run as administrator*.
- Some apps have a minimum size. If a tile is smaller than that, the window will overlap its neighbour.

## Build

You need Rust (the `x86_64-pc-windows-gnu` or `-msvc` toolchain) on Windows, and [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer.

```
cargo build --release
"%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer\lattice.iss   # → dist\
```

`tools/vm-build.sh` does the same from Linux over SSH to a Windows machine. `tools/vm-run.sh` and the scripts
in `tests/` run checks inside the signed-in Windows session. `cargo test` covers the layout maths (including a simulated three-monitor arrangement), the Binary Tree and Columns layouts, and config parsing.
The Settings window is a WebView2 page (`ui/settings.html`); `WebView2Loader.dll` from the build has to sit next to `lattice.exe`.

## License

MIT
