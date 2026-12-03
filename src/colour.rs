//! Keyboard colour by input language (port of RGBbyLanguage\chroma_by_language.py --worker).
//!
//! Runs as `winbelt.exe worker`, started by the WinBelt service as SYSTEM inside the session
//! that owns the screen, so it can see the logon screen, the lock screen and the desktop.
//! Every 0.2 s it reads the keyboard layout of the focused window and paints the keyboard;
//! every 5 s it re-sends the colours (after sleep, replugging, or other software changing them).
use crate::razer::{self, Grid, Keyboard, Rgb};
use crate::util::log;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::StationsAndDesktops::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------- colours (same as the Python)
const ENGLISH_RGB: Rgb = (40, 30, 35); // whole keyboard
const HEBREW_BG_RGB: Rgb = (30, 100, 100); // non-letter keys in Hebrew mode
const HEBREW_LETTER_RGB: Rgb = (0, 0, 0); // Hebrew letter keys
const OTHER_RGB: Rgb = (0, 0, 0); // any other layout
pub const DEFAULT_RGB: Rgb = (20, 20, 20); // saved in the keyboard: BIOS / boot / after shutdown

const CHECK: Duration = Duration::from_millis(200);
const REASSERT: Duration = Duration::from_secs(5);

/// Hebrew letter keys as (row, col) in the Chroma SDK layout; the hardware matrix is one column left.
const HEBREW_KEYS: [(usize, usize); 34] = [
    (3, 2), (4, 7), (4, 5), (3, 4), (2, 4), (3, 5), (3, 6), // A B C D E F G
    (3, 7), (2, 9), (3, 8), (3, 9), (3, 10), (4, 9), (4, 8), // H I J K L M N
    (2, 10), (2, 11), (2, 2), (2, 5), (3, 3), (2, 6), (2, 8), // O P Q R S T U
    (4, 6), (2, 3), (4, 4), (2, 7), (4, 3), // V W X Y Z
    (1, 1), (2, 12), (2, 13), (3, 11), (3, 12), (4, 10), (4, 11), (4, 12), // ` [ ] ; ' , . /
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    English,
    Hebrew,
    Other,
}

fn grid(mode: Mode) -> Grid {
    match mode {
        Mode::English => [[ENGLISH_RGB; razer::COLS]; razer::ROWS],
        Mode::Other => [[OTHER_RGB; razer::COLS]; razer::ROWS],
        Mode::Hebrew => {
            let mut g = [[HEBREW_BG_RGB; razer::COLS]; razer::ROWS];
            for (r, c) in HEBREW_KEYS {
                g[r][c - 1] = HEBREW_LETTER_RGB;
            }
            g
        }
    }
}

fn mode_for(langid: u16) -> Mode {
    if langid == 0x2000 {
        return Mode::English; // custom-locale English (en-IL), this machine's English layout
    }
    match langid & 0x3FF {
        0x0D => Mode::Hebrew,
        0x09 => Mode::English,
        _ => Mode::Other,
    }
}

// ---------------------------------------------------------------- on/off switch shared with the tray
/// C:\ProgramData\WinBelt - logs, and the on/off switch file that every user may change
/// (the service install sets that up) and SYSTEM reads.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("WinBelt")
}

pub fn switch_file() -> PathBuf {
    data_dir().join("keyboard-colour.txt")
}

/// Missing file = on. Any user can write this file and SYSTEM reads it five times a second,
/// so only its first bytes are ever looked at.
pub fn enabled() -> bool {
    use std::io::Read;
    let mut buf = [0u8; 8];
    match std::fs::File::open(switch_file()) {
        Ok(mut f) => {
            let n = f.read(&mut buf).unwrap_or(0);
            buf[..n].trim_ascii() != b"off"
        }
        Err(_) => true,
    }
}

pub fn set_enabled(on: bool) -> std::io::Result<()> {
    std::fs::write(switch_file(), if on { "on" } else { "off" })
}

// ---------------------------------------------------------------- desktop + layout
struct Desk(HDESK);

impl Desk {
    /// Attach this thread to the desktop that currently gets keyboard input (Default or Winlogon).
    fn follow(&mut self) {
        unsafe {
            let h = OpenInputDesktop(0, 0, 0x0200_0000 /* MAXIMUM_ALLOWED */);
            if h.is_null() {
                return;
            }
            if SetThreadDesktop(h) != 0 {
                if !self.0.is_null() {
                    CloseDesktop(self.0);
                }
                self.0 = h;
            } else {
                CloseDesktop(h);
            }
        }
    }

    fn name(&self) -> String {
        let mut buf = [0u16; 128];
        let mut n = 0u32;
        unsafe {
            GetUserObjectInformationW(self.0, UOI_NAME, buf.as_mut_ptr().cast(), 256, &mut n);
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&buf[..end])
    }
}

fn current_langid() -> Option<u16> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut tid = GetWindowThreadProcessId(hwnd, null_mut());
        let mut gi: GUITHREADINFO = std::mem::zeroed();
        gi.cbSize = size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gi) != 0 && !gi.hwndFocus.is_null() {
            let t = GetWindowThreadProcessId(gi.hwndFocus, null_mut());
            if t != 0 {
                tid = t;
            }
        }
        let lang = (GetKeyboardLayout(tid) as usize & 0xFFFF) as u16;
        if lang == 0 { None } else { Some(lang) }
    }
}

// ---------------------------------------------------------------- worker loop
pub fn worker() {
    log("worker", &format!("start pid={}", std::process::id()));
    let mut desk = Desk(null_mut());
    let mut kb: Option<Keyboard> = None;
    let mut last_mode: Option<Mode> = None;
    let mut last_desk = String::new();
    let mut last_paint = Instant::now() - REASSERT * 2;
    let mut was_on = true;
    let mut no_kb_logged = false;

    loop {
        std::thread::sleep(CHECK);

        if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
            break; // the service puts the boot colour back
        }

        let on = enabled();
        if !on {
            if was_on {
                // Switched off: show the keyboard's own default colour and stop painting.
                if let Some(k) = kb.take().or_else(Keyboard::open) {
                    let _ = k.set_onboard_default(DEFAULT_RGB);
                }
                log("worker", "switched off");
                was_on = false;
                last_mode = None;
            }
            continue;
        }
        if !was_on {
            log("worker", "switched on");
            was_on = true;
        }

        desk.follow();
        let name = desk.name();
        let mode = current_langid().map(mode_for).or(last_mode).unwrap_or(Mode::English);

        if kb.is_none() {
            kb = Keyboard::open();
            match &kb {
                Some(_) => {
                    log("worker", "keyboard opened");
                    no_kb_logged = false;
                    last_mode = None;
                }
                None => {
                    if !no_kb_logged {
                        log("worker", "no Razer DeathStalker V2 found - waiting");
                        no_kb_logged = true;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            }
        }

        let changed = Some(mode) != last_mode || name != last_desk;
        if changed || last_paint.elapsed() > REASSERT {
            match kb.as_ref().unwrap().set_frame(&grid(mode)) {
                Ok(()) => {
                    if changed {
                        log("worker", &format!("desktop={name} mode={mode:?}"));
                    }
                    last_mode = Some(mode);
                    last_desk = name;
                    last_paint = Instant::now();
                }
                Err(e) => {
                    // unplugged, sleeping, ...: reopen on the next round
                    log("worker", &format!("error: {e}"));
                    kb = None;
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
        }
    }
}

/// Put the boot/BIOS colour back (service stop and Windows shutdown).
pub fn restore_default() {
    if let Some(k) = Keyboard::open() {
        let _ = k.set_onboard_default(DEFAULT_RGB);
    }
}
