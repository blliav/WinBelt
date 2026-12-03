//! The Windows 11 right-click item lives in winbelt_menu.dll (menu-dll\), registered by the
//! WinBelt sparse package (package\). The exe only needs to know whether that package is
//! installed, so it can fall back to a classic right-click entry when it is not.
use windows::core::{HSTRING, Result};

pub const PUBLISHER: &str = "CN=WinBelt";

/// Is the WinBelt package (which provides the Windows 11 menu item) registered for this user?
pub fn package_installed() -> bool {
    use windows::Management::Deployment::PackageManager;
    let find = || -> Result<bool> {
        let pm = PackageManager::new()?;
        let list = pm.FindPackagesByUserSecurityIdNamePublisher(&HSTRING::new(), &HSTRING::from("WinBelt"), &HSTRING::from(PUBLISHER))?;
        Ok(list.First()?.HasCurrent()?)
    };
    find().unwrap_or(false)
}

/// WinBelt.msix kept next to winbelt.exe, if it was deployed there.
pub fn package_file() -> Option<std::path::PathBuf> {
    let p = std::env::current_exe().ok()?.with_file_name("WinBelt.msix");
    p.exists().then_some(p)
}

/// Add or remove the package (per user, no admin once its certificate is trusted).
/// Windows 11 does not reliably honour a "hidden" answer from the menu item, so the
/// tray switch removes the item for real. Runs in the background; Explorer picks it up
/// within a few seconds. If adding fails, the reason is logged (user-logs\menu.log) and the
/// classic right-click entry is written instead.
pub fn set_package(on: bool, msix: Option<&std::path::Path>) {
    use std::os::windows::process::CommandExt;
    let cmd = match (on, msix) {
        // Windows refuses to open a package stored under AppData ("path not found"), so it is
        // installed from a short-lived copy in the Public folder.
        // It is a sparse package: it holds only the identity, and the files (winbelt.exe,
        // winbelt_menu.dll) are used from this folder ("external location").
        (true, Some(p)) => format!(
            "$ErrorActionPreference = 'Stop'; $t = \"$env:PUBLIC\\WinBelt-$PID.msix\"; Copy-Item '{}' $t; try {{ Add-AppxPackage -Path $t -ExternalLocation '{}' }} finally {{ Remove-Item $t }}",
            // '' is a literal ' inside a PowerShell single-quoted string
            p.display().to_string().replace('\'', "''"),
            p.parent().map(|d| d.display().to_string()).unwrap_or_default().replace('\'', "''")
        ),
        (false, _) => "Get-AppxPackage -Name WinBelt | Remove-AppxPackage".to_string(),
        _ => return,
    };
    std::thread::spawn(move || {
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output();
        if on && !package_installed() {
            // Windows refused the package (e.g. its certificate is not trusted on this PC):
            // say why in the log and use the classic right-click entry instead.
            let why = match out {
                Ok(o) => String::from_utf8_lossy(&o.stderr).split_whitespace().collect::<Vec<_>>().join(" "),
                Err(e) => format!("could not start PowerShell: {e}"),
            };
            let why: String = why.chars().take(1500).collect();
            crate::util::log("menu", &format!("right-click package not added, using the classic menu entry instead: {why}"));
            crate::crop::set_classic_menu(true);
        }
    });
}
