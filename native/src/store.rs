//! Reading and writing the settings file.
use crate::model::Settings;
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

pub struct Store {
    dir: PathBuf,
    /// The file exists but could not be read, so it must not be replaced.
    locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loaded {
    Fine,
    /// Not valid; a copy is kept as `settings.bad.json`.
    Damaged,
    /// Another program holds the file.
    Locked,
}

/// Where settings live: `%APPDATA%\OpenPeripherals`, or `OPENPERIPHERALS_DIR` if set.
pub fn default_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("OPENPERIPHERALS_DIR") {
        return d.into();
    }
    let root = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into()));
    root.join("OpenPeripherals")
}

pub fn open_default() -> (Store, Settings, Loaded) {
    let dir = default_dir();
    if std::env::var_os("OPENPERIPHERALS_DIR").is_some() {
        return Store::open(dir);
    }
    open_upgraded(dir)
}

fn open_upgraded(dir: PathBuf) -> (Store, Settings, Loaded) {
    // Keep the original settings intact for rollback. Never overwrite an existing profile.
    let migrate = || -> io::Result<()> {
        let dest = dir.join("settings.json");
        if !dest.try_exists()? {
            let old = dir.with_file_name("OpenHeadset").join("settings.json");
            if old.try_exists()? {
                let bytes = fs::read(old)?;
                fs::create_dir_all(&dir)?;
                write_atomic(&dest, &bytes)?;
            }
        }
        Ok(())
    };
    if migrate().is_err() {
        return (Store { dir, locked: true }, Settings::default(), Loaded::Locked);
    }
    Store::open(dir)
}

/// Write through a temporary file so a crash never leaves half a file behind.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    io::Write::write_all(&mut f, data)?;
    // On the disk before it replaces the old file, or a power cut could leave it empty.
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)
}

impl Store {
    /// Open the folder and load the settings, or the defaults.
    pub fn open(dir: impl Into<PathBuf>) -> (Store, Settings, Loaded) {
        let mut store = Store { dir: dir.into(), locked: false };
        let _ = fs::create_dir_all(&store.dir);
        let mut tries = 0;
        let bytes = loop {
            match fs::read(store.path()) {
                Ok(b) => break b,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return (store, Settings::default(), Loaded::Fine),
                // A backup or virus scan at sign-in is over in a moment.
                Err(_) if tries < 10 => {
                    tries += 1;
                    thread::sleep(Duration::from_millis(200));
                }
                Err(_) => {
                    store.locked = true;
                    return (store, Settings::default(), Loaded::Locked);
                }
            }
        };
        match serde_json::from_slice::<Settings>(&bytes) {
            Ok(mut s) => {
                s.sanitize();
                (store, s, Loaded::Fine)
            }
            Err(_) => {
                let _ = fs::write(store.dir.join("settings.bad.json"), &bytes);
                (store, Settings::default(), Loaded::Damaged)
            }
        }
    }

    /// The settings in use are the defaults and not the user's.
    pub fn locked(&self) -> bool {
        self.locked
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    pub fn save(&self, s: &Settings) -> io::Result<()> {
        if self.locked {
            return Err(io::Error::other("another program was using the file. Quit OpenPeripherals and open it again"));
        }
        fs::create_dir_all(&self.dir)?;
        write_atomic(&self.path(), &serde_json::to_vec_pretty(s)?)
    }
}

#[cfg(test)]
pub(crate) fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("openperipherals-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_copies_once_and_preserves_original() {
        let root = temp_dir("upgrade");
        let old = root.join("OpenHeadset");
        let new = root.join("OpenPeripherals");
        fs::create_dir(&old).unwrap();
        let json = r#"{"voice":{"pitch":4}}"#;
        fs::write(old.join("settings.json"), json).unwrap();
        let (store, mut settings, loaded) = open_upgraded(new.clone());
        assert_eq!(loaded, Loaded::Fine);
        assert_eq!(settings.voice.pitch, 4);
        settings.voice.pitch = 2;
        store.save(&settings).unwrap();
        assert_eq!(open_upgraded(new).1.voice.pitch, 2);
        assert_eq!(fs::read_to_string(old.join("settings.json")).unwrap(), json);
    }

    #[test]
    fn saves_and_loads() {
        let d = temp_dir("roundtrip");
        let (store, mut s, loaded) = Store::open(&d);
        assert_eq!(loaded, Loaded::Fine);
        assert!(s.prefs.start_with_windows);
        s.apply_profile("Music", "g733", crate::model::Output::Headset);
        s.voice.pitch = -3;
        store.save(&s).unwrap();
        assert_eq!(Store::open(&d).1, s);
    }

    #[test]
    fn old_or_newer_files_still_load() {
        let d = temp_dir("fields");
        fs::write(d.join("settings.json"), r#"{"voice":{"pitch":4},"added_later":1}"#).unwrap();
        let (_, s, loaded) = Store::open(&d);
        assert_eq!(loaded, Loaded::Fine);
        assert_eq!((s.voice.pitch, s.voice.level, s.profiles.len()), (4, 100, 3));
    }

    #[test]
    fn a_file_in_use_is_never_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = temp_dir("locked");
        fs::write(d.join("settings.json"), r#"{"voice":{"pitch":4}}"#).unwrap();
        let hold = fs::OpenOptions::new().read(true).share_mode(0).open(d.join("settings.json")).unwrap();
        let (store, s, loaded) = Store::open(&d);
        assert_eq!(loaded, Loaded::Locked);
        drop(hold);
        assert!(store.save(&s).is_err());
        assert_eq!(Store::open(&d).1.voice.pitch, 4);
    }

    #[test]
    fn damaged_file_is_kept_and_defaults_are_used() {
        let d = temp_dir("damaged");
        fs::write(d.join("settings.json"), "{ not json").unwrap();
        let (_, s, loaded) = Store::open(&d);
        assert_eq!(loaded, Loaded::Damaged);
        assert_eq!(s, Settings::default());
        assert_eq!(fs::read_to_string(d.join("settings.bad.json")).unwrap(), "{ not json");
    }
}
