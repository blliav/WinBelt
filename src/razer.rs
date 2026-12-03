//! Direct USB (HID) control of a Razer DeathStalker V2, no Razer software needed.
//! Port of RGBbyLanguage\razer_hid.py: Razer's 90-byte feature report (same layout OpenRazer uses).
use crate::util::wide;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::core::GUID;

const VID_PID: &str = "vid_1532&pid_0295";
const TRANSACTION_ID: u8 = 0x1F;
pub const ROWS: usize = 6;
pub const COLS: usize = 22;

pub type Rgb = (u8, u8, u8);
pub type Grid = [[Rgb; COLS]; ROWS];

/// Path of the keyboard's lighting-control interface (USB interface 3), if it is plugged in.
fn find_control_path() -> Option<Vec<u16>> {
    unsafe {
        let mut guid: GUID = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let mut len = 0u32;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &guid, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&guid, null(), buf.as_mut_ptr(), len, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return None;
        }
        buf.split(|&c| c == 0)
            .map(String::from_utf16_lossy)
            .find(|p| {
                let l = p.to_lowercase();
                l.contains(VID_PID) && l.contains("mi_03")
            })
            .map(|p| wide(&p))
    }
}

/// Is a compatible keyboard plugged in right now? (Works for any user, no admin needed.)
pub fn present() -> bool {
    find_control_path().is_some()
}

fn report(class: u8, id: u8, args: &[u8], data_size: Option<u8>) -> [u8; 91] {
    // byte 0 = HID report id 0, then the 90-byte Razer report
    let mut b = [0u8; 91];
    let r = &mut b[1..];
    r[1] = TRANSACTION_ID;
    r[5] = data_size.unwrap_or(args.len() as u8);
    r[6] = class;
    r[7] = id;
    r[8..8 + args.len()].copy_from_slice(args);
    r[88] = r[2..88].iter().fold(0, |c, x| c ^ x);
    b
}

pub struct Keyboard {
    h: HANDLE,
}

impl Keyboard {
    /// None if no DeathStalker V2 is connected.
    pub fn open() -> Option<Keyboard> {
        let path = find_control_path()?;
        let h = unsafe {
            CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut())
        };
        if h == INVALID_HANDLE_VALUE { None } else { Some(Keyboard { h }) }
    }

    fn transfer(&self, mut buf: [u8; 91]) -> Result<(), String> {
        unsafe {
            if HidD_SetFeature(self.h, buf.as_mut_ptr() as *mut c_void, 91) == 0 {
                return Err(format!("HidD_SetFeature failed ({})", GetLastError()));
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            let mut out = [0u8; 91];
            if HidD_GetFeature(self.h, out.as_mut_ptr() as *mut c_void, 91) == 0 {
                return Err(format!("HidD_GetFeature failed ({})", GetLastError()));
            }
        }
        Ok(())
    }

    /// Per-key colours. Switches instantly (the firmware "static" effect fades over ~5 s).
    pub fn set_frame(&self, grid: &Grid) -> Result<(), String> {
        for (row, keys) in grid.iter().enumerate() {
            let mut args = vec![0, 0, row as u8, 0, (COLS - 1) as u8];
            for &(r, g, b) in keys {
                args.extend([r, g, b]);
            }
            self.transfer(report(0x0F, 0x03, &args, None))?;
        }
        // apply custom frame: varstore=0, led=0, effect custom(8)
        self.transfer(report(0x0F, 0x02, &[0, 0, 0x08], Some(0x0C)))
    }

    /// Save a static colour in the keyboard itself (shown in BIOS / boot / with no software).
    pub fn set_onboard_default(&self, (r, g, b): Rgb) -> Result<(), String> {
        self.transfer(report(0x0F, 0x02, &[0x01, 0x05, 0x01, 0, 0, 0x01, r, g, b], None))
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.h) };
    }
}
