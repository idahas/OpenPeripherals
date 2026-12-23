// No console window in the finished program.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();
mod app;
mod endpoint;
mod picker;
mod mouse;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == openperipherals::setup::ADMIN) {
        // Started as administrator by the window, see setup::run. Any program of the user can set
        // this variable, so it must not say where an administrator writes.
        // SAFETY: there is no other thread yet.
        unsafe { std::env::remove_var("OPENPERIPHERALS_DIR") };
        std::process::exit(openperipherals::setup::admin(&args));
    }
    let request = match args.first().map(String::as_str) {
        Some("--scene") => args.get(1).map(|name| format!("scene {name}")),
        Some("--profile") => args.get(1).map(|name| format!("profile {name}")),
        Some("--sound") => args.get(1).map(|name| format!("sound {name}")),
        // Anything the app knows, such as --do "volume +5".
        Some("--do") => args.get(1).cloned(),
        Some("--stop-sounds") => Some("stop-sounds".into()),
        Some("--next-scene" | "--next-profile") => Some("next-scene".into()),
        Some("--mute") => Some("mute".into()),
        Some("--equalizer") => Some("equalizer".into()),
        _ => None,
    };
    if let Some(r) = &request {
        // Whichever copy runs does it: the one already open, or this one.
        let _ = openperipherals::store::ask(r);
    }
    if let Err(e) = app::run(request.is_some() || args.iter().any(|a| a == "--background"), request.is_some()) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Perimate")
            .set_description(format!("The window could not be opened: {e}"))
            .show();
        std::process::exit(1);
    }
}
