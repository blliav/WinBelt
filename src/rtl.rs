//! Ctrl+` types U+202B (RIGHT-TO-LEFT EMBEDDING), like the old AutoHotkey tool.
//!
//! The character is typed the moment the hotkey fires. Word ignores typed characters while
//! Ctrl is down, so (like AutoHotkey) Ctrl is released around the character and pressed again,
//! because the user is still holding it (e.g. to go on with Ctrl+V).
//!
//! Safety net against a stuck Ctrl: WinBelt follows the *physical* Ctrl keys through raw input
//! (real keyboards only, not injected keys). If it pressed Ctrl again and the real key is already
//! up, it releases Ctrl itself.
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Input::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, RI_KEY_BREAK, RI_KEY_E0};

pub const HOTKEY_ID: i32 = 1;
pub const TIMER_ID: usize = 1;
const RLE: u16 = 0x202B;
const SAFETY_MS: u32 = 40;

const LEFT: u8 = 1;
const RIGHT: u8 = 2;

static PHYS_LEFT: AtomicBool = AtomicBool::new(false);
static PHYS_RIGHT: AtomicBool = AtomicBool::new(false);
/// Ctrl keys WinBelt pressed again and has not seen the real release of yet.
static FAKE: AtomicU8 = AtomicU8::new(0);

/// Returns false if another program already owns Ctrl+`.
pub fn register(hwnd: HWND) -> bool {
    let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    unsafe {
        if RegisterHotKey(hwnd, HOTKEY_ID, MOD_CONTROL | MOD_NOREPEAT, VK_OEM_3 as u32) == 0 {
            return false; // and don't listen to the keyboard for nothing
        }
        RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32);
        true
    }
}

pub fn unregister(hwnd: HWND) {
    let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_REMOVE, hwndTarget: null_mut() };
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_ID);
        RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32);
    }
}

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

fn logically_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

const CTRLS: [(u8, VIRTUAL_KEY, KEYBD_EVENT_FLAGS); 2] =
    [(LEFT, VK_LCONTROL, 0), (RIGHT, VK_RCONTROL, KEYEVENTF_EXTENDEDKEY)];

/// WM_HOTKEY: release Ctrl, type the character, press Ctrl again.
pub fn on_hotkey(hwnd: HWND) {
    let held: Vec<_> = CTRLS.iter().filter(|(_, vk, _)| logically_down(*vk)).collect();
    let mut inputs = Vec::new();
    for (_, vk, ext) in &held {
        inputs.push(key(*vk, 0, ext | KEYEVENTF_KEYUP));
    }
    inputs.push(key(0, RLE, KEYEVENTF_UNICODE));
    inputs.push(key(0, RLE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    for (_, vk, ext) in &held {
        inputs.push(key(*vk, 0, *ext));
    }
    send(&inputs);

    let fake = held.iter().fold(0, |acc, (bit, _, _)| acc | bit);
    if fake != 0 {
        FAKE.fetch_or(fake, Ordering::Relaxed);
        unsafe { SetTimer(hwnd, TIMER_ID, SAFETY_MS, None) };
    }
}

/// WM_TIMER: release any Ctrl we pressed whose real key is already up.
pub fn on_timer(hwnd: HWND) {
    let fake = FAKE.load(Ordering::Relaxed);
    let mut still = 0;
    for (bit, vk, ext) in CTRLS {
        if fake & bit == 0 {
            continue;
        }
        let phys = if bit == LEFT { &PHYS_LEFT } else { &PHYS_RIGHT };
        if phys.load(Ordering::Relaxed) {
            still |= bit; // user is still holding it: fine, check again later
        } else if logically_down(vk) {
            send(&[key(vk, 0, ext | KEYEVENTF_KEYUP)]);
        }
    }
    FAKE.store(still, Ordering::Relaxed);
    if still == 0 {
        unsafe { KillTimer(hwnd, TIMER_ID) };
    }
}

/// WM_INPUT: follow the real Ctrl keys (injected keys have no device and are ignored).
pub fn on_raw_input(lparam: LPARAM) {
    let mut raw: RAWINPUT = unsafe { std::mem::zeroed() };
    let mut size = size_of::<RAWINPUT>() as u32;
    let got = unsafe {
        GetRawInputData(
            lparam as HRAWINPUT,
            RID_INPUT,
            &mut raw as *mut RAWINPUT as *mut _,
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if got == u32::MAX || raw.header.dwType != RIM_TYPEKEYBOARD || raw.header.hDevice == 0 as HANDLE {
        return;
    }
    let kb = unsafe { raw.data.keyboard };
    if kb.VKey != VK_CONTROL {
        return;
    }
    let down = kb.Flags as u32 & RI_KEY_BREAK == 0;
    let target = if kb.Flags as u32 & RI_KEY_E0 != 0 { &PHYS_RIGHT } else { &PHYS_LEFT };
    target.store(down, Ordering::Relaxed);
}
