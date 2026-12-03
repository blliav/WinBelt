// WinBelt - small Windows helpers in one exe.
//   (no args)                       tray mode: icon + on/off switches + RTL hotkey
//   service                         Windows service (SYSTEM): keeps the keyboard-colour worker running
//   worker                          keyboard colour by input language (started by the service)
//   install-service [--quiet]       install + start the service (asks for admin)
//   uninstall-service [--quiet]     stop + remove the service (asks for admin)
//   crop <files...>                 auto-crop PDFs and images in place (right-click "Auto-crop")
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
    match args.first().map(String::as_str) {
        Some("crop") => crop::run(&args[1..]),
        Some("service") => service::run(),
        Some("worker") => colour::worker(),
        Some("install-service") => std::process::exit(service::install_command(true, quiet)),
        Some("uninstall-service") => std::process::exit(service::install_command(false, quiet)),
        _ => tray::run(),
    }
}
