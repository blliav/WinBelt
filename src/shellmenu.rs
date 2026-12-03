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
