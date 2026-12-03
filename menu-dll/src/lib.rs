//! winbelt_menu.dll: "Auto-crop" in the Windows 11 right-click menu.
//!
//! Windows 11 only shows items from packaged apps in its short menu. The WinBelt sparse
//! package (package\content\AppxManifest.xml) registers this DLL; Explorer loads it in a
//! helper process (dllhost) when you right-click a PDF or image. Choosing the item starts
//! `winbelt.exe crop <files>` from the same folder, which does all the work. The tray switch
//! (HKCU\Software\WinBelt\CropMenu) hides the item without uninstalling anything.
#![allow(non_snake_case)]
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicPtr, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PWSTR, Ref, Result, implement, w};

/// Must match the Clsid in package\content\AppxManifest.xml.
const CLSID: GUID = GUID::from_u128(0x23270d2b_4df6_4cc6_ac09_03e45faf037a);

static LIVE: AtomicIsize = AtomicIsize::new(0);
static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HMODULE, reason: u32, _: *mut c_void) -> BOOL {
    if reason == 1 {
        MODULE.store(module.0, Ordering::SeqCst);
    }
    true.into()
}

#[unsafe(no_mangle)]
extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    unsafe {
        if *clsid != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory.into();
        factory.query(iid, out)
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE.load(Ordering::SeqCst) == 0 { S_OK } else { S_FALSE }
}

/// The installed winbelt.exe, else the copy next to this DLL.
fn winbelt_exe() -> std::path::PathBuf {
    // Installed copy (installer) first, then the older per-user copy.
    for (var, rel) in [("ProgramFiles", r"WinBelt\winbelt.exe"), ("LOCALAPPDATA", r"WinBelt\winbelt.exe")] {
        if let Some(base) = std::env::var_os(var) {
            let p = std::path::Path::new(&base).join(rel);
            if p.exists() {
                return p;
            }
        }
    }
    let mut buf = [0u16; 1024];
    let module = HMODULE(MODULE.load(Ordering::SeqCst));
    let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])).with_file_name("winbelt.exe")
}

/// The user's SID as text, e.g. "S-1-5-21-...".
fn user_sid() -> Option<String> {
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::*;
    use windows::Win32::System::Threading::*;
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut buf = [0u8; 256];
        let mut len = 0u32;
        let r = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut c_void), buf.len() as u32, &mut len);
        let _ = CloseHandle(token);
        r.ok()?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).ok()?;
        let out = s.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(s.0 as *mut c_void)));
        out
    }
}

/// Tray switch "Auto-crop in right-click menu" (default on).
/// Windows gives packaged code its own private copy of HKCU, so the real one is read
/// through HKEY_USERS\<SID> instead.
fn switch_on() -> bool {
    let Some(sid) = user_sid() else { return true };
    let key = HSTRING::from(format!(r"{sid}\Software\WinBelt"));
    let mut data = 1u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_USERS,
            &key,
            w!("CropMenu"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    r.is_err() || data != 0
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        let cmd: IExplorerCommand = CropCommand.into();
        unsafe { cmd.query(iid, object).ok() }
    }
    fn LockServer(&self, lock: BOOL) -> Result<()> {
        LIVE.fetch_add(if lock.as_bool() { 1 } else { -1 }, Ordering::SeqCst);
        Ok(())
    }
}

#[implement(IExplorerCommand)]
struct CropCommand;

impl Drop for CropCommand {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

fn dup(s: &str) -> Result<PWSTR> {
    unsafe { SHStrDupW(&HSTRING::from(s)) }
}

impl IExplorerCommand_Impl for CropCommand_Impl {
    fn GetTitle(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        dup("Auto-crop")
    }
    fn GetIcon(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        // The crop icon embedded in this DLL as resource 1 (see build.rs); "-1" means "resource id 1".
        let mut buf = [0u16; 1024];
        let module = HMODULE(MODULE.load(Ordering::SeqCst));
        let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
        dup(&format!("{},-1", String::from_utf16_lossy(&buf[..n])))
    }
    fn GetToolTip(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(CLSID)
    }
    fn GetState(&self, _items: Ref<IShellItemArray>, _slow_ok: BOOL) -> Result<u32> {
        Ok(if switch_on() { ECS_ENABLED.0 as u32 } else { ECS_HIDDEN.0 as u32 })
    }
    fn Invoke(&self, items: Ref<IShellItemArray>, _bind: Ref<IBindCtx>) -> Result<()> {
        let Some(items) = items.as_ref() else { return Ok(()) };
        let mut files = Vec::new();
        unsafe {
            for i in 0..items.GetCount()? {
                if let Ok(p) = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH) {
                    files.push(p.to_string().unwrap_or_default());
                    CoTaskMemFree(Some(p.0 as *const c_void));
                }
            }
        }
        // The exe does the work in its own process, so Explorer is never kept waiting.
        // Windows limits a command line to about 32,000 characters: a big selection is split.
        let exe = winbelt_exe();
        let start = |batch: &[&String]| {
            if let Err(e) = std::process::Command::new(&exe).arg("crop").args(batch).spawn() {
                // Nothing else would tell the user why nothing happened.
                let text = HSTRING::from(format!(
                    "WinBelt {} could not start auto-crop.\n\n{}\n    {e}\n\n(Ctrl+C copies this message.)",
                    env!("CARGO_PKG_VERSION"),
                    exe.display()
                ));
                unsafe { MessageBoxW(None, &text, w!("WinBelt auto-crop"), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST) };
            }
        };
        let mut batch: Vec<&String> = Vec::new();
        let mut len = 0;
        for f in &files {
            if !batch.is_empty() && len + f.len() + 3 > 30_000 {
                start(&batch);
                batch.clear();
                len = 0;
            }
            len += f.len() + 3;
            batch.push(f);
        }
        if !batch.is_empty() {
            start(&batch);
        }
        Ok(())
    }
    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }
    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}
