//! Per-user settings in HKCU\Software\WinBelt, plus "start with Windows".
//!
//! Start with Windows: the installer writes one entry for the whole PC (HKLM ...\Run,
//! `winbelt.exe --autostart`), so it works for every user whoever installed it. Each user's
//! tray switch is then the `Autostart` setting, which `--autostart` honours. Without the
//! installer (a copied exe) the switch writes the user's own Run entry instead.
use crate::util::wide;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::*;

const KEY: &str = r"Software\WinBelt";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager's "Startup apps" page records a disabled entry.
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const RUN_VALUE: &str = "WinBelt";

pub const RTL_HOTKEY: &str = "RtlHotkey";
pub const CROP_MENU: &str = "CropMenu";
pub const AUTOSTART: &str = "Autostart";

pub fn get_bool(name: &str, default: bool) -> bool {
    let mut data: u32 = 0;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut data as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    if r == ERROR_SUCCESS { data != 0 } else { default }
}

pub fn set_bool(name: &str, value: bool) {
    let data: u32 = value as u32;
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            REG_DWORD,
            &data as *const u32 as *const c_void,
            4,
        );
    }
}

fn run_entry(root: HKEY) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(root, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size)
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// Switched off on Task Manager's "Startup apps" page? (First byte odd = disabled.)
fn disabled_in_task_manager(root: HKEY) -> bool {
    let mut data = [0u8; 16];
    let mut size = data.len() as u32;
    let r = unsafe {
        RegGetValueW(root, wide(APPROVED_KEY).as_ptr(), wide(RUN_VALUE).as_ptr(), RRF_RT_REG_BINARY, null_mut(), data.as_mut_ptr().cast(), &mut size)
    };
    r == ERROR_SUCCESS && size > 0 && data[0] & 1 == 1
}

fn write_user_entry() {
    let exe = std::env::current_exe().unwrap_or_default();
    let cmd = wide(&format!("\"{}\"", exe.display()));
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr(), REG_SZ, cmd.as_ptr() as *const c_void, (cmd.len() * 2) as u32);
    }
}

fn delete_user_entry() {
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr()) };
}

/// Will WinBelt really start when this user signs in?
pub fn autostart_enabled() -> bool {
    if disabled_in_task_manager(HKEY_CURRENT_USER) || disabled_in_task_manager(HKEY_LOCAL_MACHINE) {
        return false;
    }
    if run_entry(HKEY_LOCAL_MACHINE).is_some() { get_bool(AUTOSTART, true) } else { run_entry(HKEY_CURRENT_USER).is_some() }
}

pub fn set_autostart(on: bool) {
    if run_entry(HKEY_LOCAL_MACHINE).is_some() {
        set_bool(AUTOSTART, on);
        delete_user_entry(); // the PC-wide entry does the starting
    } else if on {
        write_user_entry();
    } else {
        delete_user_entry();
    }
    if on {
        // Undo a "disabled" from Task Manager, where this user is allowed to.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(APPROVED_KEY).as_ptr(), wide(RUN_VALUE).as_ptr()) };
    }
}

/// At tray start: drop a user entry that the PC-wide one replaces (older versions wrote one),
/// and repair a user entry that points at a winbelt.exe that is no longer there.
pub fn refresh_autostart() {
    let Some(cmd) = run_entry(HKEY_CURRENT_USER) else { return };
    if run_entry(HKEY_LOCAL_MACHINE).is_some() {
        delete_user_entry();
        return;
    }
    let exe = cmd.trim().strip_prefix('"').and_then(|s| s.split('"').next()).unwrap_or(cmd.trim());
    if !std::path::Path::new(exe).exists() {
        write_user_entry();
    }
}
