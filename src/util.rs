/// UTF-16, null-terminated, for Win32 "W" functions.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The last crash message (set by the panic hook in main.rs), for the crop error prompt.
pub static LAST_PANIC: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// C:\ProgramData\WinBelt\logs\<name>.log for the service side (only admins and SYSTEM can
/// change those), C:\ProgramData\WinBelt\user-logs\<name>.log for what runs as the user.
pub fn log_path(name: &str) -> std::path::PathBuf {
    let sub = if matches!(name, "crop" | "menu" | "tray") { "user-logs" } else { "logs" };
    crate::colour::data_dir().join(sub).join(format!("{name}.log"))
}

/// Append a line to the log (kept under 512 KB). Never fails.
pub fn log(name: &str, msg: &str) {
    use std::io::Write;
    let path = log_path(name);
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    if std::fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {msg}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    }
}
