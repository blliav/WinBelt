//! `winbelt.exe service`: Windows service (runs as SYSTEM) that keeps one `winbelt.exe worker`
//! running in the session that owns the screen (logon screen, lock screen or desktop), restarting
//! it when that session changes or the worker dies. Port of the Python --supervisor.
//!
//! `winbelt.exe install-service` / `uninstall-service` (ask for admin through UAC).
use crate::colour;
use crate::util::{log, wide};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const NAME: &str = "WinBelt";
const DISPLAY: &str = "WinBelt keyboard colour";
const DESCRIPTION: &str = "Colours the Razer keyboard by input language, also at the logon and lock screens.";

static STOP: AtomicBool = AtomicBool::new(false);
static STATUS: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

// ---------------------------------------------------------------- service
pub fn run() {
    let name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_ptr() as *mut u16, lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
}

fn report(state: SERVICE_STATUS_CURRENT_STATE) {
    let st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 5000,
    };
    unsafe { SetServiceStatus(STATUS.load(Ordering::SeqCst), &st) };
}

unsafe extern "system" fn handler(ctrl: u32, _t: u32, _d: *mut c_void, _c: *mut c_void) -> u32 {
    match ctrl {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOP.store(true, Ordering::SeqCst);
            report(SERVICE_STOP_PENDING);
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let h = unsafe { RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(handler), null_mut()) };
    STATUS.store(h, Ordering::SeqCst);
    report(SERVICE_RUNNING);
    log("service", &format!("start pid={}", std::process::id()));
    supervise();
    colour::restore_default(); // Windows shutting down or service stopped: boot colour back
    log("service", "stopped");
    report(SERVICE_STOPPED);
}

fn supervise() {
    let mut proc: HANDLE = null_mut();
    let mut sess = u32::MAX;
    while !STOP.load(Ordering::SeqCst) {
        let console = unsafe { WTSGetActiveConsoleSessionId() };
        let alive = !proc.is_null() && unsafe { WaitForSingleObject(proc, 0) } == WAIT_TIMEOUT;
        if console != u32::MAX && (!alive || sess != console) {
            kill(&mut proc);
            match spawn_worker(console) {
                Ok((h, pid)) => {
                    proc = h;
                    sess = console;
                    log("service", &format!("worker pid={pid} started in session {console}"));
                }
                Err(e) => {
                    log("service", &format!("starting worker in session {console} failed: {e}"));
                    std::thread::sleep(Duration::from_secs(3));
                }
            }
        }
        for _ in 0..10 {
            if STOP.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    kill(&mut proc);
}

fn kill(proc: &mut HANDLE) {
    if !proc.is_null() {
        unsafe {
            TerminateProcess(*proc, 0);
            WaitForSingleObject(*proc, 2000);
            CloseHandle(*proc);
        }
        *proc = null_mut();
    }
}

/// Start `winbelt.exe worker` as SYSTEM in the given session, on its interactive window station.
fn spawn_worker(session: u32) -> Result<(HANDLE, u32), String> {
    unsafe {
        let mut tok: HANDLE = null_mut();
        let mut dup: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut tok) == 0 {
            return Err(format!("OpenProcessToken {}", GetLastError()));
        }
        let ok = DuplicateTokenEx(tok, 0x0200_0000 /* MAXIMUM_ALLOWED */, null(), SecurityImpersonation, TokenPrimary, &mut dup);
        CloseHandle(tok);
        if ok == 0 {
            return Err(format!("DuplicateTokenEx {}", GetLastError()));
        }
        let result = (|| {
            if SetTokenInformation(dup, TokenSessionId, &session as *const u32 as *const c_void, 4) == 0 {
                return Err(format!("SetTokenInformation {}", GetLastError()));
            }
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut cmd = wide(&format!("\"{}\" worker", exe.display()));
            let mut desktop = wide(r"winsta0\default");
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = size_of::<STARTUPINFOW>() as u32;
            si.lpDesktop = desktop.as_mut_ptr();
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            if CreateProcessAsUserW(dup, null(), cmd.as_mut_ptr(), null(), null(), 0, CREATE_NO_WINDOW, null(), null(), &si, &mut pi) == 0 {
                return Err(format!("CreateProcessAsUserW {}", GetLastError()));
            }
            CloseHandle(pi.hThread);
            Ok((pi.hProcess, pi.dwProcessId))
        })();
        CloseHandle(dup);
        result
    }
}

// ---------------------------------------------------------------- install / uninstall
fn is_admin() -> bool {
    unsafe {
        let mut tok: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut elev: TOKEN_ELEVATION = std::mem::zeroed();
        let mut n = 0u32;
        let ok = GetTokenInformation(tok, TokenElevation, &mut elev as *mut _ as *mut c_void, 4, &mut n);
        CloseHandle(tok);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

/// Run this exe again with the same command through UAC and wait for it. Returns its exit code.
fn relaunch_elevated(args: &str) -> u32 {
    unsafe {
        let exe = wide(&std::env::current_exe().unwrap_or_default().display().to_string());
        let verb = wide("runas");
        let params = wide(args);
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS;
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = exe.as_ptr();
        sei.lpParameters = params.as_ptr();
        sei.nShow = SW_HIDE;
        if ShellExecuteExW(&mut sei) == 0 || sei.hProcess.is_null() {
            return 1223; // cancelled
        }
        WaitForSingleObject(sei.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(sei.hProcess, &mut code);
        CloseHandle(sei.hProcess);
        code
    }
}

fn show(text: &str, quiet: bool, error: bool) {
    log("install", text);
    if !quiet {
        let icon = if error { MB_ICONERROR } else { MB_ICONINFORMATION };
        unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("WinBelt").as_ptr(), MB_OK | icon) };
    }
}

/// `install-service [--quiet]` / `uninstall-service [--quiet]`. Returns the process exit code.
pub fn install_command(install: bool, quiet: bool) -> i32 {
    let verb = if install { "install-service" } else { "uninstall-service" };
    if !is_admin() {
        let code = relaunch_elevated(&format!("{verb} --quiet"));
        let msg = match (code, install) {
            (0, true) => "WinBelt service installed and started.".to_string(),
            (0, false) => "WinBelt service removed.".to_string(),
            (1223, _) => "Cancelled (administrator permission was not given).".to_string(),
            (c, _) => format!("Failed (code {c}). See C:\\ProgramData\\WinBelt\\logs\\install.log"),
        };
        show(&msg, quiet, code != 0);
        return code as i32;
    }
    let r = if install { do_install() } else { do_uninstall() };
    match r {
        Ok(()) => {
            show(if install { "WinBelt service installed and started." } else { "WinBelt service removed." }, quiet, false);
            0
        }
        Err(e) => {
            show(&format!("{verb} failed: {e}"), quiet, true);
            2
        }
    }
}

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseServiceHandle(self.0) };
        }
    }
}

fn open_scm() -> Result<Sc, String> {
    let h = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_ALL_ACCESS) };
    if h.is_null() { Err(format!("OpenSCManager {}", unsafe { GetLastError() })) } else { Ok(Sc(h)) }
}

fn open_service(scm: &Sc) -> Option<Sc> {
    let h = unsafe { OpenServiceW(scm.0, wide(NAME).as_ptr(), SERVICE_ALL_ACCESS) };
    if h.is_null() { None } else { Some(Sc(h)) }
}

/// Is the WinBelt service installed? (No admin needed.)
pub fn installed() -> bool {
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return false;
        }
        let scm = Sc(scm);
        let svc = OpenServiceW(scm.0, wide(NAME).as_ptr(), SERVICE_QUERY_STATUS);
        if svc.is_null() {
            return GetLastError() != ERROR_SERVICE_DOES_NOT_EXIST;
        }
        CloseServiceHandle(svc);
        true
    }
}

fn icacls(target: &std::path::Path, args: &[&str]) {
    // Full path: this runs elevated, so never pick up an "icacls.exe" from another folder.
    let mut sys = [0u16; 260];
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(sys.as_mut_ptr(), 260) } as usize;
    let exe = std::path::PathBuf::from(String::from_utf16_lossy(&sys[..n.min(260)])).join("icacls.exe");
    let _ = std::process::Command::new(exe).arg(target).args(args).creation_flags_hidden().status();
}

/// C:\ProgramData\WinBelt: SYSTEM writes its logs there, so normal users must not be able to
/// redirect them (folder links). Only the on/off switch file and user-logs are writable by
/// every user. Run by the installer (`secure-data`) and by the service install.
pub fn secure_data_dir() {
    let data = colour::data_dir();
    let logs = data.join("logs");
    let user_logs = data.join("user-logs");
    let is_link = |p: &std::path::Path| std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false);
    for p in [&data, &logs] {
        if is_link(p) {
            let _ = std::fs::remove_dir(p);
        }
    }
    let _ = std::fs::create_dir_all(&logs);
    let _ = std::fs::create_dir_all(&user_logs);
    // Recreate the switch as a fresh file of ours, keeping the user's choice.
    let on = colour::enabled();
    let switch = colour::switch_file();
    let _ = std::fs::remove_file(&switch);
    let _ = colour::set_enabled(on);
    // Administrators own everything, default (inherited) permissions; an earlier version gave
    // every user "modify" on the whole folder.
    icacls(&data, &["/setowner", "*S-1-5-32-544", "/T", "/C", "/L", "/Q"]);
    icacls(&data, &["/reset", "/T", "/C", "/L", "/Q"]);
    // SYSTEM writes its logs here: users may read them but not create anything (ProgramData
    // lets users add files by default, so a planted link could redirect a SYSTEM write).
    icacls(&logs, &["/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", "*S-1-5-32-545:(OI)(CI)RX", "/Q"]);
    icacls(&switch, &["/grant", "*S-1-5-32-545:M", "/Q"]);
    // Logs written as the user (crop errors, right-click menu): every user may add to them.
    // SYSTEM never writes there.
    icacls(&user_logs, &["/grant", "*S-1-5-32-545:(OI)(CI)M", "/Q"]);
}

fn stop_and_wait(svc: &Sc) {
    unsafe {
        let mut st: SERVICE_STATUS = std::mem::zeroed();
        ControlService(svc.0, SERVICE_CONTROL_STOP, &mut st);
        for _ in 0..50 {
            if QueryServiceStatus(svc.0, &mut st) == 0 || st.dwCurrentState == SERVICE_STOPPED {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn program_dir() -> std::path::PathBuf {
    let pf = std::env::var_os("ProgramFiles").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Program Files".into());
    pf.join("WinBelt")
}

fn do_install() -> Result<(), String> {
    let scm = open_scm()?;
    if let Some(svc) = open_service(&scm) {
        stop_and_wait(&svc);
    }

    // The service runs from Program Files (only admins can change files there - a SYSTEM service
    // must never run an exe that a normal user could swap).
    let dir = program_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let target = dir.join("winbelt.exe");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if !same_file(&me, &target) {
        let mut tries = 0;
        while let Err(e) = std::fs::copy(&me, &target) {
            tries += 1;
            if tries > 20 {
                return Err(format!("copy to {}: {e}", target.display()));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    secure_data_dir();

    let bin = wide(&format!("\"{}\" service", target.display()));
    unsafe {
        let svc = match open_service(&scm) {
            Some(s) => {
                if ChangeServiceConfigW(s.0, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, bin.as_ptr(),
                    null(), null_mut(), null(), null(), null(), wide(DISPLAY).as_ptr()) == 0
                {
                    return Err(format!("ChangeServiceConfig {}", GetLastError()));
                }
                s
            }
            None => {
                let h = CreateServiceW(scm.0, wide(NAME).as_ptr(), wide(DISPLAY).as_ptr(), SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, bin.as_ptr(),
                    null(), null_mut(), null(), null(), null());
                if h.is_null() {
                    return Err(format!("CreateService {}", GetLastError()));
                }
                Sc(h)
            }
        };
        let mut desc = wide(DESCRIPTION);
        let d = SERVICE_DESCRIPTIONW { lpDescription: desc.as_mut_ptr() };
        ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DESCRIPTION, &d as *const _ as *const c_void);
        // If it ever crashes: restart after 5 s.
        let mut actions = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5000 }; 3];
        let fa = SERVICE_FAILURE_ACTIONSW {
            dwResetPeriod: 86400,
            lpRebootMsg: null_mut(),
            lpCommand: null_mut(),
            cActions: 3,
            lpsaActions: actions.as_mut_ptr(),
        };
        ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_FAILURE_ACTIONS, &fa as *const _ as *const c_void);
        if StartServiceW(svc.0, 0, null()) == 0 && GetLastError() != ERROR_SERVICE_ALREADY_RUNNING {
            return Err(format!("StartService {}", GetLastError()));
        }
    }
    Ok(())
}

fn do_uninstall() -> Result<(), String> {
    let scm = open_scm()?;
    if let Some(svc) = open_service(&scm) {
        stop_and_wait(&svc);
        if unsafe { DeleteService(svc.0) } == 0 {
            return Err(format!("DeleteService {}", unsafe { GetLastError() }));
        }
    }
    let me = std::env::current_exe().unwrap_or_default();
    let target = program_dir().join("winbelt.exe");
    if !same_file(&me, &target) {
        let _ = std::fs::remove_file(&target);
        let _ = std::fs::remove_dir(program_dir());
    }
    Ok(())
}

fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

trait Hidden {
    fn creation_flags_hidden(&mut self) -> &mut Self;
}
impl Hidden for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(CREATE_NO_WINDOW)
    }
}
