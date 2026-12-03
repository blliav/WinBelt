//! Tray icon, menu with on/off switches, and the message loop that receives the hotkey.
use crate::{colour, crop, razer, rtl, service, settings, util::wide};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const TRAY_ID: u32 = 1;
const ID_RTL: usize = 101;
const ID_AUTOSTART: usize = 102;
const ID_COLOUR: usize = 103;
const ID_CROP: usize = 104;
const ID_EXIT: usize = 199;

static RTL_ACTIVE: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

fn message(text: &str) {
    unsafe {
        MessageBoxW(null_mut(), wide(text).as_ptr(), wide("WinBelt").as_ptr(), MB_OK | MB_ICONWARNING);
    }
}

pub fn run() {
    unsafe {
        // One tray instance per user session.
        CreateMutexW(null(), 0, wide(r"Local\WinBelt.Tray").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        // Started by Windows at sign-in, but this user switched "Start with Windows" off.
        if std::env::args().any(|a| a == "--autostart") && !settings::get_bool(settings::AUTOSTART, true) {
            return;
        }
        settings::refresh_autostart();

        let hinst = GetModuleHandleW(null());
        let class = wide("WinBeltTray");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        // Hidden top-level window (not message-only, so it gets the TaskbarCreated broadcast).
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), hinst, null());
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);

        add_icon(hwnd);
        // Keep the right-click entry in step with the switch (and with where this exe lives now).
        crop::sync_menu();
        if settings::get_bool(settings::RTL_HOTKEY, true) {
            set_rtl(hwnd, true, false);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Turn the RTL hotkey on/off. `save` writes the choice to the registry.
fn set_rtl(hwnd: HWND, on: bool, save: bool) {
    if on {
        if !rtl::register(hwnd) {
            message("Ctrl+` is already used by another program.\n\nIf the old \"Past RTL Embedding\" tool is running, close it (and remove it from the Startup folder), then turn the RTL hotkey on again from the WinBelt tray menu.");
            RTL_ACTIVE.store(false, Ordering::Relaxed);
            return;
        }
    } else {
        rtl::unregister(hwnd);
    }
    RTL_ACTIVE.store(on, Ordering::Relaxed);
    if save {
        settings::set_bool(settings::RTL_HOTKEY, on);
    }
}

fn toggle_colour() {
    if !razer::present() {
        return; // the item is greyed; nothing to switch
    }
    if !service::installed() {
        // First use on this PC: the background service is needed (asks for admin once).
        if service::install_command(true, false) == 0 {
            let _ = colour::set_enabled(true);
        }
        return;
    }
    if colour::set_enabled(!colour::enabled()).is_err() {
        message("Could not save the keyboard colour switch.\n\nRun the WinBelt installer again to repair it.");
    }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid
}

fn add_icon(hwnd: HWND) {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    // Our own icon (resource 1, embedded by build.rs), at the exact small-icon size.
    nid.hIcon = unsafe {
        let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let h = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR);
        if h.is_null() { LoadIconW(null_mut(), IDI_APPLICATION) } else { h as HICON }
    };
    for (dst, src) in nid.szTip.iter_mut().zip("WinBelt".encode_utf16()) {
        *dst = src;
    }
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn remove_icon(hwnd: HWND) {
    let nid = icon_data(hwnd);
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        let item = |id: usize, text: &str, checked: bool| {
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(menu, flags, id, wide(text).as_ptr());
        };
        item(ID_RTL, "RTL hotkey (Ctrl+`)", RTL_ACTIVE.load(Ordering::Relaxed));
        // Keyboard colour: greyed (and off) without a compatible keyboard; ticked only when the
        // service that does the work is installed and switched on.
        if razer::present() {
            item(ID_COLOUR, "Keyboard colour", service::installed() && colour::enabled());
        } else {
            AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_COLOUR, wide("Keyboard colour (no Razer DeathStalker V2 connected)").as_ptr());
        }
        item(ID_CROP, "Auto-crop in right-click menu", settings::get_bool(settings::CROP_MENU, true));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        item(ID_AUTOSTART, "Start with Windows", settings::autostart_enabled());
        AppendMenuW(menu, MF_STRING, ID_EXIT, wide("Exit").as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd); // so the menu closes when clicking elsewhere
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);

        match cmd as usize {
            ID_RTL => set_rtl(hwnd, !RTL_ACTIVE.load(Ordering::Relaxed), true),
            ID_COLOUR => toggle_colour(),
            ID_CROP => {
                settings::set_bool(settings::CROP_MENU, !settings::get_bool(settings::CROP_MENU, true));
                crop::sync_menu();
            }
            ID_AUTOSTART => settings::set_autostart(!settings::autostart_enabled()),
            ID_EXIT => {
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = lparam as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                show_menu(hwnd);
            }
            0
        }
        WM_HOTKEY if wparam as i32 == rtl::HOTKEY_ID => {
            rtl::on_hotkey(hwnd);
            0
        }
        WM_TIMER if wparam == rtl::TIMER_ID => {
            rtl::on_timer(hwnd);
            0
        }
        WM_INPUT => {
            rtl::on_raw_input(lparam);
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            remove_icon(hwnd);
            unsafe { PostQuitMessage(0) };
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            add_icon(hwnd); // Explorer restarted: put the icon back
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
