# WinBelt

A small Windows 11 tray utility with a few everyday tools.

**[Download the latest installer (WinBelt-Setup.exe)](https://github.com/blliav/WinBelt/releases/latest/download/WinBelt-Setup.exe)** · [all releases](https://github.com/blliav/WinBelt/releases)

## What it does

- **Auto-crop** – right-click one or more PDFs or images (PNG, JPG, JPEG, JFIF) and choose
  *Auto-crop*. The white margins are removed and the file is replaced by the cropped one.
  PDFs stay vector: only the visible page area changes, nothing is redrawn.
- **RTL hotkey** – <kbd>Ctrl</kbd>+<kbd>`</kbd> types the right-to-left mark (U+202B), so a line that mixes
  Hebrew and English reads in the right order.
- **Keyboard colour by input language** – on a Razer DeathStalker V2 the keys change colour
  with the typing language, also on the lock and sign-in screens. Without that keyboard the
  option is greyed out and nothing is installed for it.

Each tool has its own on/off switch in the tray menu, next to *Start with Windows*.

## Install

1. Download `WinBelt-Setup.exe` from the link above and run it (needs an administrator).
2. Windows may show "Windows protected your PC" because the installer is not signed by a
   known publisher: choose **More info → Run anyway**.
3. WinBelt appears in the tray, near the clock.

Requires Windows 11, 64-bit.

## Uninstall

Settings → Apps → Installed apps → WinBelt → Uninstall. This removes the program, the
right-click entry, the background service and the settings of every user.

## If a crop fails

A message shows the WinBelt version, the file, and the exact error. Press `Ctrl+C` in that
message to copy it (or take a screenshot) and attach it to an
[issue](https://github.com/blliav/WinBelt/issues). The same lines are kept in
`C:\ProgramData\WinBelt\user-logs\crop.log`.

## Build from source

Needs [Rust](https://rustup.rs), the Windows SDK and [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
.\package\build-installer.ps1
```

The installer is written to `target\WinBelt-Setup.exe`.
