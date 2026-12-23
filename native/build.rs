use std::{env, fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    addon();
    slint_build::compile("ui/app.slint").expect("the window description has an error");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico")
        .set("ProductName", "OpenPeripherals")
        .set("FileDescription", "OpenPeripherals")
        .set("OriginalFilename", "OpenPeripherals.exe")
        .set("InternalName", "OpenPeripherals");
    r.compile().expect("icon and version could not be added");
}

/// The voice changer for Equalizer APO becomes part of this program, which installs it.
fn addon() {
    for p in ["addon/src", "addon/Cargo.toml", "addon/Cargo.lock", "src/eq.rs", "src/model.rs", "src/resample.rs", "src/ring.rs"] {
        println!("cargo:rerun-if-changed={p}");
    }
    let target = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("target/addon");
    let mut c = Command::new(env::var("CARGO").unwrap());
    c.args(["build", "--release", "--locked", "--target-dir"]).arg(&target).current_dir("addon");
    // Meant for the app's own build, such as the checks of `cargo clippy`.
    for v in ["CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER"] {
        c.env_remove(v);
    }
    assert!(c.status().expect("cargo could not be started").success(), "the voice add-on could not be built");
    let to = Path::new(&env::var("OUT_DIR").unwrap()).join("addon.dll");
    fs::copy(target.join("release/openperipherals_voice.dll"), to).expect("the voice add-on is missing");
}
