//! Installs what the sound needs: the free Equalizer APO, and this app's own voice changer as an
//! add-on for it. Both are then switched on for the devices in use.
//!
//! The window downloads Equalizer APO from its maker. This program then runs once more as
//! administrator, checks the file against a known checksum, starts the maker's own installer and
//! puts the add-on, which is part of this program, beside it.
use crate::{
    apo, apo_device,
    sound::{self, Device},
    win,
};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

pub struct Package {
    pub name: &'static str,
    url: &'static str,
    /// Where to get it by hand if the download changed.
    pub page: &'static str,
    size: usize,
    sha256: &'static str,
}

pub const EQUALIZER: Package = Package {
    name: "Equalizer APO",
    url: "https://downloads.sourceforge.net/project/equalizerapo/1.4.2/EqualizerAPO-x64-1.4.2.exe",
    page: "https://sourceforge.net/projects/equalizerapo/",
    size: 11_980_366,
    sha256: "7403be7427bbe1936a40dded082829b6e217fc4f5990fee5cba501f0ae055afa",
};

/// The voice changer, made by build.rs from the folder `addon`.
static ADDON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/addon.dll"));

pub const ADMIN: &str = "--setup-as-admin";
const EQUALIZER_ARG: &str = "--equalizer=";
const VOICE_ARG: &str = "--voice";
const ON_ARG: &str = "--on=";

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

impl Package {
    /// Only the exact file that was checked when this version of the app was made.
    fn genuine(&self, data: &[u8]) -> bool {
        data.len() == self.size && sha256(data) == self.sha256
    }

    fn download(&self, progress: &dyn Fn(String)) -> Result<Vec<u8>, String> {
        let explain = |e| match e {
            ureq::Error::StatusCode(_) => {
                format!("{} is no longer at its usual address. Get it from {}", self.name, self.page)
            }
            _ => format!("{} could not be downloaded. Check your internet connection.", self.name),
        };
        let agent: ureq::Agent =
            ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(600))).build().into();
        // SourceForge sends a web page instead of the file to anything that looks like a browser.
        let mut answer = agent.get(self.url).header("User-Agent", "OpenPeripherals").call().map_err(explain)?;
        let mut reader = answer.body_mut().as_reader().take(self.size as u64 + 1);
        let mut data = Vec::with_capacity(self.size);
        let mut shown = usize::MAX;
        loop {
            let n = (&mut reader)
                .take(128 * 1024)
                .read_to_end(&mut data)
                .map_err(|_| format!("The download of {} was interrupted.", self.name))?;
            let percent = data.len() * 100 / self.size;
            if percent != shown {
                shown = percent;
                progress(format!("Downloading {}, {}%", self.name, percent.min(100)));
            }
            if n == 0 {
                break;
            }
        }
        if !self.genuine(&data) {
            return Err(format!(
                "The download of {} is not the file this app expects, so it was not used. Get it from {}",
                self.name, self.page
            ));
        }
        Ok(data)
    }
}

/// What the user asked for. Equalizer APO is installed first if it is missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    /// Where to switch the system-wide equalizer on.
    pub on: Option<Device>,
    /// The microphone to put the voice changer in.
    pub voice: Option<Device>,
}

/// What is there now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Installed {
    pub equalizer: bool,
    pub voice: bool,
}

pub fn installed() -> Installed {
    Installed { equalizer: apo::install_dir().is_some(), voice: apo::addon().is_some_and(|f| f.is_file()) }
}

/// Download, install and switch on, reporting each step. Takes minutes; not for the window's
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
    if wanted.voice.is_some() {
        arguments += &format!(" {VOICE_ARG}");
    }
    let dir = std::env::temp_dir().join("OpenPeripherals-setup");
    // Left over if the app was closed half-way.
    let _ = fs::remove_dir_all(&dir);
    let fresh = !installed().equalizer;
    let result = (|| {
        if fresh {
            let file = dir.join(EQUALIZER.name);
            let data = EQUALIZER.download(progress)?;
            fs::create_dir_all(&dir)
                .and_then(|_| fs::write(&file, data))
                .map_err(|e| format!("The download could not be saved: {e}"))?;
            arguments += &format!(" \"{EQUALIZER_ARG}{}\"", file.display());
        }
        progress("Say yes when Windows asks for permission. The sound stops for a moment.".into());
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        win::elevated(&exe, &arguments)
    })();
    let _ = fs::remove_dir_all(&dir);
    result?;
    let there = installed();
    if !there.equalizer {
        return Err("Equalizer APO was not installed.".into());
    }
    // Its folder is open to every user, so this needs no administrator.
    if fresh && apo::start_clean(&apo::config_dir()).is_err() {
        return Err("The equalizer's folder could not be prepared. Run this setup again.".into());
    }
    let on = |d: &Device| apo_device::is_on(d.guid());
    report(&wanted, wanted.on.as_ref().is_some_and(on), there.voice && wanted.voice.as_ref().is_some_and(on))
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
    let equalizer = arguments.iter().find_map(|a| a.strip_prefix(EQUALIZER_ARG)).map(PathBuf::from);
    let voice = arguments.iter().any(|a| a == VOICE_ARG);
    let on = arguments.iter().filter_map(|a| a.strip_prefix(ON_ARG)).filter(|g| apo_device::is_guid(g));
    let on: Vec<&str> = on.take(2).collect();
    let mut code = 0;
    if equalizer.as_ref().is_some_and(|f| in_safe_folder(&EQUALIZER, f, install_equalizer).is_none()) {
        code |= EQUALIZER_FAILED;
    }
    let there = apo::install_dir().is_some();
    let only_allow = equalizer.is_none() && !voice && on.is_empty();
    if only_allow && !(there && win::apo_setup(&apo::config_dir()).is_ok()) {
        code |= EQUALIZER_FAILED;
    }
    if voice && !apo::addon().is_some_and(|f| install_addon(&f).is_ok()) {
        code |= VOICE_FAILED;
    }
    if there {
        switch_on(&on);
    }
    code
}

/// Put the add-on into Equalizer APO's folder, which only administrators can change.
fn install_addon(file: &Path) -> std::io::Result<()> {
    if fs::read(file).is_ok_and(|old| old == ADDON) {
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
    let done = fs::write(file, ADDON);
    if done.is_err() {
        let _ = fs::remove_file(file);
        let _ = fs::rename(&old, file);
    }
    let _ = fs::remove_file(&old);
    done
}

/// The window reads afterwards whether it worked, so nothing is reported here.
fn switch_on(guids: &[&str]) {
    let mut changed = vec![];
    for g in guids {
        let opened = sound::opens(g);
        match apo_device::switch_on(g) {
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
fn in_safe_folder(p: &Package, file: &Path, install: fn(&Path, &[u8]) -> Option<()>) -> Option<()> {
    let data = fs::read(file).ok().filter(|d| p.genuine(d))?;
    let dir = win::program_files()?.join(format!("OpenPeripherals setup {}", p.name));
    let _ = fs::remove_dir_all(&dir);
    // Fails if the folder is still there, because then its content is not known.
    fs::create_dir(&dir).ok()?;
    let done = install(&dir, &data);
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
    while installer.try_wait().ok()?.is_none() {
        win::end_child(installer.id(), "DeviceSelector.exe");
        if Instant::now() > end {
            let _ = installer.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    apo::install_dir().map(|_| ())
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
        let d = temp_dir("setup");
        let f = d.join("x.exe");
        fs::write(&f, vec![0u8; EQUALIZER.size]).unwrap();
        assert_eq!(in_safe_folder(&EQUALIZER, &f, |_, _| panic!("must not start")), None);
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
        let both = Wanted { on: d("G733"), voice: d("Mic") };
        assert!(report(&both, true, true).unwrap().contains("The voice changer is in Mic."));
        let half = report(&both, true, false).unwrap_err();
        assert!(half.contains("switched on for G733") && half.contains("could not be put into Mic"), "{half}");
        assert!(report(&Wanted { on: None, voice: d("Mic") }, false, true).is_ok());
        assert!(report(&Wanted { on: d("G733"), voice: None }, false, false).is_err());
    }

    #[test]
    fn system_folders_are_found() {
        assert!(win::system_dir().join("icacls.exe").exists());
        assert!(win::program_files().unwrap().is_dir());
    }

    /// Needs the internet: `cargo test -- --ignored official`
    #[test]
    #[ignore]
    fn official_downloads_are_the_expected_files() {
        assert!(EQUALIZER.download(&|_| {}).is_ok());
    }
}
