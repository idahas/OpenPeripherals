//! Explicit Game-only setup for a connected H9 II. Never select Chat or capture.
use openperipherals::{setup, sound};
fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == setup::ADMIN) {
        unsafe { std::env::remove_var("OPENPERIPHERALS_DIR") };
        std::process::exit(setup::admin(&args));
    }
    if args != ["--install"] {
        return Err("Use --install to set up Perimate playback.".into());
    }
    let devices = sound::read().ok_or("Cannot enumerate audio devices")?;
    let mut game = devices.outputs.into_iter().filter(setup::inzone_game);
    let on = game
        .next()
        .ok_or("Connect the H9 II USB receiver in PC mode")?;
    if game.next().is_some() {
        return Err("Connect only one H9 II receiver".into());
    }
    println!(
        "{}",
        setup::run(
            setup::Wanted {
                on: Some(on),
                ..Default::default()
            },
            &|s| println!("{s}")
        )?
    );
    Ok(())
}
