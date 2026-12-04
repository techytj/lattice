# Lattice

Automatic tiling for Windows 10 and 11, modelled on [Krohnkite](https://github.com/esjeon/krohnkite) for KDE.
Windows are arranged side by side so nothing overlaps, and you drive it from the keyboard.
It runs from the system tray and you can pause it at any time.

![icon](res/lattice.png)

## Install

Download `Lattice-Setup-x.y.z.exe` and run it. It installs for your user only, so it doesn't ask for admin rights.
It can start with Windows, and you can uninstall it from *Settings → Apps*.

## Use

- **Click the tray icon** to pause or resume tiling. **Right-click** it for layouts, settings and quit.
- All shortcuts use **Win + Alt**, so they don't clash with Windows' own Win-key shortcuts:

| Keys (Win + Alt + …) | Does |
|---|---|
| `J` / `K` | Focus next / previous window |
| `Shift+J` / `Shift+K` | Move window down / up the stack |
| `Enter` | Make this window the master |
| `H` / `L` | Shrink / grow the master area |
| `I` / `D` | More / fewer windows in the master area |
| `F` / `Shift+F` | Float this window / everything on this monitor |
| `\` / `Shift+\` | Next / previous layout |
| `T` `M` `C` `S` `Q` `G` | Tile, Monocle, Three Column, Spiral, Quarter, Floating |
| `Shift+H` / `Shift+L` | Send window to previous / next monitor |
| `Ctrl+H` / `Ctrl+L` | Focus previous / next monitor |
| `R` | Re-scan and retile |
| `P` | Pause / resume |

With the mouse, drag a window onto another one to swap them, or onto another monitor to move it there.
In the Tile layout you can also drag the inner edge of a window to resize the split. A maximised window drops out of the tiling until you restore it.

**Layouts:** Tile, Monocle, Three Column, Spiral, Spread, Stair, Quarter, Floating. Each monitor has its own layout.

## Settings

Choose *Edit settings…* from the tray menu. It opens `%APPDATA%\Lattice\config.toml`, where you can change
gaps, the master size, which layouts the cycle goes through, every shortcut, and which apps always float or are
left alone. Save the file, then choose *Reload settings*.

To control Lattice from scripts, AutoHotkey or a Stream Deck, run `lattice.exe --do <action>`, for example `lattice.exe --do next_layout`. The action names are the ones listed in `config.toml`.

## Limits

- Windows running as administrator can't be moved by a normal app. To tile those too, run Lattice as administrator.
- Some apps have a minimum size. If a tile is smaller than that, the window will overlap its neighbour.

## Build

You need Rust (the `x86_64-pc-windows-gnu` or `-msvc` toolchain) on Windows, and [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer.

```
cargo build --release
"%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer\lattice.iss   # → dist\
```

`tools/vm-build.sh` does the same from Linux over SSH to a Windows machine. `tools/vm-run.sh` and the scripts
in `tests/` run checks inside the signed-in Windows session. `cargo test` covers the layout maths and config parsing.

## License

MIT
