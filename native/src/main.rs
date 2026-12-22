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
    if let Err(e) = app::run(args.iter().any(|a| a == "--background")) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("OpenPeripherals")
            .set_description(format!("The window could not be opened: {e}"))
            .show();
        std::process::exit(1);
    }
}
