// WinBelt - small Windows helpers in one tray app.
//   (no args)  tray mode: icon + on/off switches + RTL hotkey
// Later: `crop <files>` (auto-crop) and `service` (keyboard colour, runs as SYSTEM).
#![windows_subsystem = "windows"]

mod rtl;
mod settings;
mod tray;
mod util;

fn main() {
    tray::run();
}
