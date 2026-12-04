LATTICE - automatic tiling for Windows
======================================

Lattice arranges your windows so they never overlap, like the Krohnkite
tiling script for KDE. It lives in the system tray.

  Click the tray icon ............ pause / resume tiling
  Right-click the tray icon ...... layouts, settings, shortcuts, quit
  Win + Alt + P .................. pause / resume from the keyboard

MOST-USED SHORTCUTS (all start with Win + Alt)

  J / K ............ focus next / previous window
  Shift + J / K .... move window down / up the stack
  Enter ............ make this window the master (big one)
  H / L ............ shrink / grow the master area
  I / D ............ more / fewer windows in the master area
  F ................ float this window (leave it where you put it)
  \ ................ next layout          Shift + \ ... previous layout
  T  M  C  S  Q  G . Tile, Monocle, Three Column, Spiral, Quarter, Floating
  Shift + H / L .... send window to the previous / next monitor
  Ctrl + H / L ..... focus the previous / next monitor
  R ................ re-scan and retile

The full, printable list is under "Keyboard shortcuts..." in the tray menu.

MOUSE
  Drag a window onto another one to swap them.
  Drag it to another monitor to move it there.
  Drag the inner edge of a window in the Tile layout to resize the split.
  Maximize any window to take it out of the tiling until you restore it.

SETTINGS
  Tray menu > Edit settings... opens %APPDATA%\Lattice\config.toml.
  Change gaps, the master size, which layouts to cycle, shortcuts, and
  which apps always float or are ignored, then choose Reload settings.

SCRIPTING
  lattice.exe --do <action>   runs one action in the running copy, e.g.
  lattice.exe --do next_layout   (action names are in config.toml)

GOOD TO KNOW
  Windows running as administrator can't be moved by Lattice unless
  Lattice is also started as administrator - that's a Windows rule.
