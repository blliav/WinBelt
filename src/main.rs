// WinBelt - small Windows helpers in one exe.
//   (no args)                       tray mode: icon + on/off switches + RTL hotkey
//   service                         Windows service (SYSTEM): keeps the keyboard-colour worker running
//   worker                          keyboard colour by input language (started by the service)
//   install-service [--quiet] [--if-keyboard]
//                                   install + start the service (asks for admin);
//                                   --if-keyboard: do nothing when no compatible keyboard is connected
//   uninstall-service [--quiet]     stop + remove the service (asks for admin)
//   secure-data                     (installer) set up C:\ProgramData\WinBelt and its permissions
//   --autostart                     tray mode, started by Windows at sign-in (honours the user's switch)
//   crop <files...>                auto-crop PDFs and images in place (right-click "Auto-crop")
#![windows_subsystem = "windows"]

mod colour;
mod crop;
mod razer;
mod rtl;
mod service;
mod settings;
mod shellmenu;
mod tray;
mod util;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quiet = args.iter().any(|a| a == "--quiet");
    let mode = args.first().map(String::as_str);

    // This exe has no console, so a crash would otherwise vanish without a trace: always log
    // it, and show it where a person is looking (never from the service side, where a
    // message box would wait unseen forever). Crop reports it in its own error prompt.
    let (log_name, show) = match mode {
        Some("crop") => ("crop", false),
        Some("service") => ("service", false),
        Some("worker") => ("worker", false),
        Some("install-service" | "uninstall-service" | "secure-data") => ("install", false),
        _ => ("tray", true),
    };
    std::panic::set_hook(Box::new(move |info| {
        let text = format!("WinBelt {} internal error ({log_name}): {info}", env!("CARGO_PKG_VERSION"));
        util::log(log_name, &text.replace('\n', " "));
        if let Ok(mut last) = util::LAST_PANIC.lock() {
            *last = Some(info.to_string());
        }
        if show {
            let text = format!("{text}\n\nSaved to: {}\n(Ctrl+C copies this message.)", util::log_path(log_name).display());
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::*;
                MessageBoxW(std::ptr::null_mut(), util::wide(&text).as_ptr(), util::wide("WinBelt").as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
            }
        }
    }));

    match mode {
        // Installer: (re)create C:\ProgramData\WinBelt with safe permissions. Needs admin.
        Some("secure-data") => service::secure_data_dir(),
        Some("crop") => crop::run(&args[1..]),
        Some("service") => service::run(),
        Some("worker") => colour::worker(),
        Some("install-service") => {
            // The installer passes --if-keyboard: without a compatible keyboard the feature stays off.
            if args.iter().any(|a| a == "--if-keyboard") && !razer::present() {
                util::log("install", "no compatible keyboard connected - service not installed");
                std::process::exit(0);
            }
            std::process::exit(service::install_command(true, quiet))
        }
        Some("uninstall-service") => std::process::exit(service::install_command(false, quiet)),
        _ => tray::run(),
    }
}
