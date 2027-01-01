//! Installs what the sound needs: the free Equalizer APO, and this app's own voice changer as an
//! add-on for it. Both are then switched on for the devices in use.
//!
//! The elevated copy verifies its own embedded installer before staging it under Program Files.
use crate::{
    apo,
    apo_device::{self, Place},
    sound::{self, Device},
    win,
};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

static INSTALLER: &[u8] = include_bytes!("../vendor/EqualizerAPO/EqualizerAPO-x64-1.4.2.exe");
const INSTALLER_SHA256: &str = "7403be7427bbe1936a40dded082829b6e217fc4f5990fee5cba501f0ae055afa";

/// The voice changer, made by build.rs from the folder `addon`.
static ADDON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/addon.dll"));

pub const ADMIN: &str = "--setup-as-admin";
const EQUALIZER_ARG: &str = "--install-equalizer";
pub const PLAYBACK:&str="perimate-playback-1.dll";
const PLAYBACK_ARG:&str="--inzone-playback";
static PLAYBACK_DLL:&[u8]=include_bytes!(concat!(env!("OUT_DIR"),"/playback.dll"));
pub fn playback_ready()->bool{
    apo::install_dir().is_some_and(|dir|dir.join("VSTPlugins").join(PLAYBACK).is_file())
}
pub fn inzone_game(d:&Device)->bool{
    d.id.starts_with("{0.0.0.") && d.label().to_ascii_lowercase().contains("inzone h9 ii - game")
}
const VOICE_ARG: &str = "--voice";
const RAW_ARG: &str = "--raw-too";
const ON_ARG: &str = "--on=";
const RESTART_ARG: &str = "--restart-sound";

/// Exit code bits of the administrator part.
const EQUALIZER_FAILED: i32 = 2;
const VOICE_FAILED: i32 = 4;

fn sha256(data: &[u8]) -> String {
    let mut out = [0u8; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            data.len() as u32,
            out.as_mut_ptr(),
            32,
        )
    };
    if status != 0 {
        return String::new();
    }
    out.iter().map(|b| format!("{b:02x}")).collect()
}

fn genuine(data: &[u8]) -> bool {
    data.len() == 11_980_366 && sha256(data) == INSTALLER_SHA256
}

/// What the user asked for. Equalizer APO is installed first if it is missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    /// Where to switch the system-wide equalizer on.
    pub on: Option<Device>,
    /// The microphone to put the voice changer in.
    pub voice: Option<Device>,
    /// That microphone also for programs that ask for it raw.
    pub raw: bool,
}

/// What is there now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Installed {
    pub equalizer: bool,
    pub voice: bool,
    /// The add-on knows voices of one's own and the soundboard.
    pub current: bool,
    /// It is the one that belongs to this version of the app.
    pub newest: bool,
    /// Its file.
    pub library: Option<&'static str>,
}

pub fn installed() -> Installed {
    let library = apo::library();
    Installed {
        equalizer: apo::install_dir().is_some(),
        voice: library.is_some(),
        current: library.is_some_and(apo::able),
        newest: library == Some(apo::ADDON),
        library,
    }
}

/// Install and switch on, reporting each step. Takes minutes; not for the window's
/// thread. The text is what the user should know at the end.
pub fn run(wanted: Wanted, progress: &dyn Fn(String)) -> Result<String, String> {
    let devices: Vec<&Device> = [&wanted.on, &wanted.voice].into_iter().flatten().collect();
    if devices.is_empty() {
        return Ok("Nothing had to be changed.".into());
    }
    let mut arguments = ADMIN.to_string();
    for d in &devices {
        arguments += &format!(" {ON_ARG}{}", d.guid());
    }
    if wanted.on.as_ref().is_some_and(inzone_game){ arguments += &format!(" {PLAYBACK_ARG}"); }
    if wanted.voice.is_some() {
        arguments += &format!(" {VOICE_ARG}");
        if wanted.raw {
            arguments += &format!(" {RAW_ARG}");
        }
    }
    let fresh = !installed().equalizer;
    if fresh {
        progress("Checking the bundled Equalizer APO installer…".into());
        if !genuine(INSTALLER) {
            return Err("The bundled Equalizer APO installer failed verification. get a fresh copy of Perimate.".into());
        }
        arguments += &format!(" {EQUALIZER_ARG}");
    }
    progress("Windows will ask for permission. Audio may pause briefly.".into());
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let code = win::elevated(&exe, &arguments)?;
    if code & EQUALIZER_FAILED as u32 != 0 {
        return Err("Equalizer APO setup failed. Try again from Settings → Sound setup.".into());
    }
    if code & 8 !=0 {return Err("Perimate could not set up the H9 II playback processor.".into())}
    let there = installed();
    if !there.equalizer {
        return Err("Equalizer APO was not installed.".into());
    }
    // Its folder is open to every user, so this needs no administrator.
    if fresh && apo::start_clean(&apo::config_dir()).is_err() {
        return Err("The equalizer's folder could not be prepared. Run this setup again.".into());
    }
    let on = |d: &Device| apo_device::is_on(d.guid());
    report(&wanted, wanted.on.as_ref().is_some_and(on), there.newest && wanted.voice.as_ref().is_some_and(on))
}

/// What the user is told at the end.
fn report(wanted: &Wanted, equalizer: bool, voice: bool) -> Result<String, String> {
    let mut notes = vec![];
    if let Some(d) = &wanted.on {
        notes.push(match equalizer {
            true => format!("The equalizer is switched on for {}.", d.label()),
            false => format!("The equalizer could not be switched on for {}.", d.label()),
        });
    }
    if let Some(d) = &wanted.voice {
        notes.push(match voice {
            true => format!(
                "The voice changer is in {}. Use that microphone in your games and chat apps. Restart those that are open now.",
                d.label()
            ),
            false => format!("The voice changer could not be put into {}.", d.label()),
        });
    }
    let failed = (wanted.on.is_some() && !equalizer) || (wanted.voice.is_some() && !voice);
    if failed { Err(notes.join(" ")) } else { Ok(notes.join(" ")) }
}

/// Start Windows' sound service again. Windows asks the user first.
pub fn restart_sound() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match win::elevated(&exe, &format!("{ADMIN} {RESTART_ARG}"))? {
        0 => Ok("Windows' sound was started again.".into()),
        _ => Err("Windows' sound service could not be started again. Restart your PC.".into()),
    }
}

/// Equalizer APO's own window, for devices this app cannot switch.
pub fn choose_device() -> Result<String, String> {
    let dir = apo::install_dir().ok_or("Equalizer APO is not installed.")?;
    let tool = ["DeviceSelector.exe", "Configurator.exe"].iter().map(|n| dir.join(n)).find(|p| p.exists());
    win::elevated(&tool.ok_or("Equalizer APO's device window was not found. Install it again.")?, "")?;
    Ok("Equalizer APO's window was closed.".into())
}

/// Allow this app to write its equalizer file.
pub fn allow() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match win::elevated(&exe, ADMIN)? {
        0 => Ok(()),
        _ => Err("Equalizer APO could not be set up.".into()),
    }
}

// ---------- As administrator ----------

/// Runs as administrator. Without anything to do it only prepares Equalizer APO's folder.
pub fn admin(arguments: &[String]) -> i32 {
    if arguments.iter().any(|a| a == RESTART_ARG) {
        return !win::restart_audio() as i32;
    }
    let equalizer = arguments.iter().any(|a| a == EQUALIZER_ARG);
    let voice = arguments.iter().any(|a| a == VOICE_ARG);
    let on = arguments.iter().filter_map(|a| a.strip_prefix(ON_ARG)).filter(|g| apo_device::is_guid(g));
    let on: Vec<&str> = on.take(2).collect();
    let mut code = 0;
    if equalizer && !on.is_empty() && apo::install_dir().is_none() && in_safe_folder(INSTALLER, install_equalizer).is_none() {
        return EQUALIZER_FAILED;
    }
    let there = apo::install_dir().is_some();
    let only_allow = !equalizer && !voice && on.is_empty();
    if only_allow && !(there && win::apo_setup(&apo::config_dir()).is_ok()) {
        code |= EQUALIZER_FAILED;
    }
    if voice && !apo::addon().is_some_and(|f| install_addon(&f).is_ok()) {
        code |= VOICE_FAILED;
    }
    if there {
        let raw = arguments.iter().any(|a| a == RAW_ARG);
        let h9=if arguments.iter().any(|a|a==PLAYBACK_ARG){
            let Some(game)=sound::read().and_then(|s|s.outputs.into_iter().find(|d|inzone_game(d)&&on.iter().any(|g|g.eq_ignore_ascii_case(d.guid())))) else{return 8};
            let file=apo::install_dir().unwrap().join("VSTPlugins").join(PLAYBACK);
            if install_library(&file,PLAYBACK_DLL).is_err(){return 8}
            Some(game)
        }else{None};
        switch_on(&on, if raw { Place::Device } else { Place::Program });
        if let Some(game)=h9 {
            match apo_device::detach_inzone(game.guid()){
                Ok(true)=>{if !win::restart_audio(){return 8}},
                Ok(false)=>{},
                Err(_)=>return 8,
            }
        }
    }
    code
}

/// Put the add-on into Equalizer APO's folder, which only administrators can change.
fn install_addon(file: &Path) -> std::io::Result<()> { install_library(file,ADDON) }

fn install_library(file:&Path,bytes:&[u8])->std::io::Result<()>{
    if fs::read(file).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    let dir = file.parent().ok_or(std::io::ErrorKind::NotFound)?;
    fs::create_dir_all(dir)?;
    // Windows may have an older one open. It can be moved aside then, but not written over.
    let old = file.with_extension("old");
    let _ = fs::remove_file(&old);
    if file.exists() {
        fs::rename(file, &old)?;
    }
    let done = fs::write(file, bytes);
    if done.is_err() {
        let _ = fs::remove_file(file);
        let _ = fs::rename(&old, file);
    }
    let _ = fs::remove_file(&old);
    done
}

/// The window reads afterwards whether it worked, so nothing is reported here.
fn switch_on(guids: &[&str], place: Place) {
    let mut changed = vec![];
    for g in guids {
        let opened = sound::opens(g);
        match apo_device::switch_on(g, place) {
            Ok(undo) if undo.needed() => changed.push((g, opened, undo)),
            _ => {}
        }
    }
    if changed.is_empty() {
        return;
    }
    win::restart_audio();
    let opens = |guid: &str| {
        (0..10).any(|i| {
            std::thread::sleep(Duration::from_millis(if i == 0 { 0 } else { 500 }));
            sound::opens(guid)
        })
    };
    // A device that stopped working gets its old effects back.
    let broken: Vec<_> = changed.iter().filter(|(g, opened, _)| *opened && !opens(g)).collect();
    if broken.iter().filter(|(g, _, undo)| apo_device::undo(g, undo).is_ok()).count() > 0 {
        win::restart_audio();
    }
}

/// Check the file and copy it to a folder that only administrators can change, so that nothing can
/// be swapped or added between the check and the start.
fn in_safe_folder(data: &[u8], install: fn(&Path, &[u8]) -> Option<()>) -> Option<()> {
    if !genuine(data) {
        return None;
    }
    let dir = win::program_files()?.join(format!("OpenPeripherals setup {}", std::process::id()));
    // Fails if the folder is still there, because then its content is not known.
    fs::create_dir(&dir).ok()?;
    let done = install(&dir, data);
    let _ = fs::remove_dir_all(&dir);
    done
}

/// A program in the safe folder, which also unpacks its temporary files there.
fn program(dir: &Path, name: &str) -> Command {
    let mut c = Command::new(dir.join(name));
    c.current_dir(dir).env("TEMP", dir).env("TMP", dir);
    c
}

fn install_equalizer(dir: &Path, data: &[u8]) -> Option<()> {
    fs::write(dir.join("EqualizerAPO.exe"), data).ok()?;
    // Silent. Only its Device Selector would open at the very end, and wait for the user to tick
    // devices. They were chosen in this app already, so that window is ended when it starts.
    let mut installer = program(dir, "EqualizerAPO.exe").arg("/S").spawn().ok()?;
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        if let Some(status) = installer.try_wait().ok()? {
            return status.success().then(apo::install_dir).flatten().map(|_| ());
        }
        win::end_child(installer.id(), "DeviceSelector.exe");
        if Instant::now() > end {
            let _ = installer.kill();
            let _ = installer.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temp_dir;

    #[test]
    fn checksum() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn a_changed_file_is_never_run() {
        let mut changed = INSTALLER.to_vec();
        changed[0] ^= 1;
        assert_eq!(in_safe_folder(&changed, |_, _| panic!("must not start")), None);
    }

    #[test]
    fn the_add_on_is_replaced_even_while_it_is_open() {
        let f = temp_dir("setup-addon").join("VSTPlugins").join(apo::ADDON);
        install_addon(&f).unwrap();
        assert!(fs::read(&f).unwrap().starts_with(b"MZ"));
        fs::write(&f, "older").unwrap();
        install_addon(&f).unwrap();
        assert_eq!(fs::read(&f).unwrap(), ADDON);
        assert_eq!(fs::read_dir(f.parent().unwrap()).unwrap().count(), 1, "nothing is left behind");
    }

    #[test]
    fn what_did_not_work_is_said() {
        let d = |name: &str| {
            Some(Device { id: String::new(), name: name.into(), maker: String::new(), kind: sound::Kind::Headset, equalizer: false })
        };
        let both = Wanted { on: d("G733"), voice: d("Mic"), raw: true };
        assert!(report(&both, true, true).unwrap().contains("The voice changer is in Mic."));
        let half = report(&both, true, false).unwrap_err();
        assert!(half.contains("switched on for G733") && half.contains("could not be put into Mic"), "{half}");
        assert!(report(&Wanted { voice: d("Mic"), ..Wanted::default() }, false, true).is_ok());
        assert!(report(&Wanted { on: d("G733"), ..Wanted::default() }, false, false).is_err());
    }

    #[test]
    fn system_folders_are_found() {
        assert!(win::system_dir().join("icacls.exe").exists());
        assert!(win::program_files().unwrap().is_dir());
    }

    #[test]
    fn embedded_installer_matches_official_release() {
        assert!(genuine(INSTALLER));
        assert!(INSTALLER.starts_with(b"MZ"));
    }

    #[test]
    fn no_selected_devices_skips_installation() {
        assert!(run(Wanted::default(), &|_| panic!("no setup expected")).is_ok());
    }
}
