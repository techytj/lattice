LATTICE - automatic tiling for Windows
======================================

Lattice arranges your windows so they never overlap, like the Krohnkite
tiling script for KDE. It lives in the system tray.

  Click the tray icon ............ open Settings
  Right-click the tray icon ...... layouts, pause / resume, quit
  Win + Alt + P .................. pause / resume from the keyboard

DEFAULT SHORTCUTS (Krohnkite's, with Win in place of Meta)

  Win + arrows ............. focus the window in that direction
  Win + Shift + arrows ..... move the window that way
  Win + = / - .............. grow / shrink width
  Win + Shift + = / - ...... grow / shrink height
  Win + \ .................. next layout     Win + Shift + \ ... previous
  Win + J .................. rotate the split around this window
  Win + T .................. float / tile this window

Change any of them in Settings > Shortcuts: click + and press the keys.

MOUSE
  Drag a window onto another one to swap them.
  Drag it to another monitor to move it there.
  Maximise a window to lift it out of the tiling until you restore it.

MONITORS
  Every monitor (and every virtual desktop) keeps its own layout.
  Directional shortcuts carry on to the next screen.

SCRIPTING
  lattice.exe --do <action>   runs one action in the running copy, e.g.
  lattice.exe --do next_layout

GOOD TO KNOW
  Windows running as administrator can't be moved by Lattice unless
  Lattice is also started as administrator - that's a Windows rule.
