use std::{env, fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    for f in ["ui/app.slint", "ui/widgets.slint", "ui/inzone.slint", "ui/power.slint"] {
        println!("cargo:rerun-if-changed={f}");
    }
    addon();
    println!("cargo:rerun-if-changed=playback.rs");
    let dst=Path::new(&env::var("OUT_DIR").unwrap()).join("playback.dll");
    assert!(Command::new(env::var_os("RUSTC").unwrap())
        .args(["playback.rs","--edition=2024","--crate-type=cdylib","-Copt-level=3","-Ctarget-feature=+crt-static","-Cstrip=symbols","-o"])
        .arg(dst).status().expect("build playback processor").success());
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations(translations())
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("the window description has an error");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico")
        .set("ProductName", "Perimate")
        .set("FileDescription", "Perimate")
        .set("OriginalFilename", "Perimate.exe")
        .set("InternalName", "Perimate");
    r.compile().expect("icon and version could not be added");
}

/// `lang/texts.txt` as the files that Slint reads, one for each language.
fn translations() -> std::path::PathBuf {
    println!("cargo:rerun-if-changed=lang/texts.txt");
    let root = Path::new(&env::var("OUT_DIR").unwrap()).join("lang");
    let text = fs::read_to_string("lang/texts.txt").expect("the translations are missing");
    for (i, l) in ["de", "es", "fr", "pt", "ro"].iter().enumerate() {
        let mut po = String::from("msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\n");
        for line in text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let parts: Vec<&str> = line.split('|').collect();
            assert_eq!(parts.len(), 6, "a language is missing: {line}");
            po += &format!("msgid {:?}\nmsgstr {:?}\n\n", parts[0], parts[i + 1]);
        }
        let dir = root.join(l).join("LC_MESSAGES");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("openperipherals.po"), po).unwrap();
    }
    root
}

/// The voice changer for Equalizer APO becomes part of this program, which installs it.
fn addon() {
    for p in ["addon/src", "addon/Cargo.toml", "addon/Cargo.lock", "src/eq.rs", "src/model.rs", "src/resample.rs", "src/ring.rs"] {
        println!("cargo:rerun-if-changed={p}");
    }
    // Set by package.ps1. Cargo keeps RUSTFLAGS itself from programs like this one.
    println!("cargo:rerun-if-env-changed=ADDON_RUSTFLAGS");
    let flags = env::var("ADDON_RUSTFLAGS").ok();
    let target = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap())
        .join(if flags.is_some() { "target/package/addon" } else { "target/addon" });
    let mut c = Command::new(env::var("CARGO").unwrap());
    c.args(["build", "--release", "--locked", "--target-dir"]).arg(&target).current_dir("addon");
    // Meant for the app's own build, such as the checks of `cargo clippy`.
    for v in ["CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER"] {
        c.env_remove(v);
    }
    if let Some(f) = flags {
        c.env("RUSTFLAGS", f);
    }
    assert!(c.status().expect("cargo could not be started").success(), "the voice add-on could not be built");
    let to = Path::new(&env::var("OUT_DIR").unwrap()).join("addon.dll");
    fs::copy(target.join("release/openperipherals_voice.dll"), to).expect("the voice add-on is missing");
}
