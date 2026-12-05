LATTICE - automatic tiling for Windows
======================================

Lattice arranges your windows so they never overlap, like the Krohnkite
tiling script for KDE. It lives in the system tray.

  Click the tray icon ............ open Settings
  Right-click the tray icon ...... layouts, pause / resume, quit
  Win + Alt + P .................. pause / resume from the keyboard

The window you're working in gets a coloured border (your Windows accent
colour). Change its thickness and colour, or turn it off, in
Settings > General > Active window.

DEFAULT SHORTCUTS (Krohnkite's, with Win in place of Meta)

  Win + arrows ............. focus the window in that direction
  Win + Shift + arrows ..... move the window that way
  Win + = / - .............. grow / shrink width
  Win + Shift + = / - ...... grow / shrink height
  Win + \ .................. next layout     Win + Shift + \ ... previous
  Win + J .................. rotate the split around this window
  Win + T .................. float / tile this window

WINDOWS AND DESKTOPS (your KDE window shortcuts)

  Win + W / Q .............. close window
  Win + M / Backspace ...... minimise / restore
  Win + Alt + F / Win + F .. maximise / full screen
  Win + Ctrl + Esc ......... force-quit the app
  Alt + ` .................. next window of the same app
  Win + 1 ... 0 ............ go to desktop 1-10
  Win + Tab ................ next desktop
  Win + G .................. overview (Task View)
  Win + Alt + Del .......... shut down the PC (asks first)
  Win + Alt + Shift + Del .. restart the PC (asks first)

APPS
  Win + Shift + M .......... your email app
  Win + Shift + B .......... your web browser
  Win + E .................. File Explorer
  Win + Enter .............. PowerShell
  Win + Alt + Enter ........ Command Prompt
  Add your own apps in Settings > Apps.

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
  you turn on Settings > General > Run as administrator - that's a
  Windows rule.
