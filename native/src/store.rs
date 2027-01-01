//! Reading and writing the settings file.
use crate::model::Settings;
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

#[derive(Clone)]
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

/// Where settings live: `%APPDATA%\Perimate`, or `OPENPERIPHERALS_DIR` if set.
pub fn default_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("OPENPERIPHERALS_DIR") {
        return d.into();
    }
    let root = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into()));
    root.join("Perimate")
}

/// Everything in a folder and the folders in it, except the settings themselves.
fn copy_beside(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (path, dest) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() {
            copy_beside(&path, &dest)?;
        } else if e.file_name() != "settings.json" && e.file_name() != "requests.txt" && !dest.exists() {
            fs::copy(path, dest)?;
        }
    }
    Ok(())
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
            // The names before, the last one first. What lies beside the settings comes along,
            // and the settings last: without them all of this is done again.
            let before = dir.with_file_name("OpenPeripherals");
            let mut old = before.join("settings.json");
            if old.try_exists()? {
                copy_beside(&before, &dir)?;
            } else {
                old = dir.with_file_name("OpenHeadset").join("settings.json");
            }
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
                crate::endpoint_fx::tidy_all(&mut s);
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
            return Err(io::Error::other("another program was using the file. Quit Perimate and open it again"));
        }
        fs::create_dir_all(&self.dir)?;
        write_atomic(&self.path(), &serde_json::to_vec_pretty(s)?)
    }
}

impl Store {
    /// Keep today's first settings, and those of the last days it was used.
    pub fn keep_daily(&self, [y, m, d]: [u16; 3]) -> io::Result<()> {
        const DAYS: usize = 7;
        let dir = self.dir.join("backups");
        let today = dir.join(format!("settings-{y:04}-{m:02}-{d:02}.json"));
        if self.locked || !self.path().exists() || today.exists() {
            return Ok(());
        }
        fs::create_dir_all(&dir)?;
        fs::copy(self.path(), today)?;
        for old in self.daily().iter().skip(DAYS) {
            fs::remove_file(old)?;
        }
        Ok(())
    }

    /// The daily copies, the newest first.
    pub fn daily(&self) -> Vec<PathBuf> {
        let ours = |p: &PathBuf| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.len() == 24 && name.starts_with("settings-") && name.ends_with(".json")
        };
        let mut all: Vec<_> = fs::read_dir(self.dir.join("backups")).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())).filter(ours).collect();
        all.sort();
        all.reverse();
        all
    }

    /// Settings from a backup. What is in use is kept beside it first.
    pub fn read_backup(&self, from: &Path) -> Result<Settings, String> {
        if fs::metadata(from).is_ok_and(|m| m.len() > 8 << 20) {
            return Err("it is too large to be a backup".into());
        }
        let bytes = fs::read(from).map_err(|e| e.to_string())?;
        // Every part has a default, so any other JSON file would pass as empty settings.
        let raw: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| "it is not a backup")?;
        if !["prefs", "voice", "profiles"].iter().all(|k| raw.get(k).is_some()) {
            return Err("it is not a backup".into());
        }
        let mut s: Settings = serde_json::from_value(raw).map_err(|_| "it is not a backup")?;
        s.sanitize();
        crate::endpoint_fx::tidy_all(&mut s);
        if self.path().exists() {
            fs::copy(self.path(), self.dir.join("settings before restoring.json")).map_err(|e| e.to_string())?;
        }
        Ok(s)
    }
}

/// What a second start of the program asks the running one to do, one line each.
const REQUESTS: &str = "requests.txt";

pub fn ask(request: &str) -> io::Result<()> {
    let dir = default_dir();
    fs::create_dir_all(&dir)?;
    let mut f = fs::OpenOptions::new().create(true).append(true).open(dir.join(REQUESTS))?;
    io::Write::write_all(&mut f, format!("{}\n", request.replace(['\r', '\n'], " ")).as_bytes())
}

pub fn asked() -> Vec<String> {
    let path = default_dir().join(REQUESTS);
    let text = fs::read_to_string(&path).unwrap_or_default();
    let _ = fs::remove_file(path);
    text.lines().take(20).map(str::to_owned).collect()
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
    fn a_week_of_backups_is_kept_and_can_be_restored() {
        let dir = temp_dir("backups");
        let (store, mut s, _) = Store::open(&dir);
        s.voice.level = 77;
        store.save(&s).unwrap();
        fs::create_dir_all(dir.join("backups")).unwrap();
        fs::write(dir.join("backups/mine.json"), "x").unwrap();
        (1..=9).for_each(|d| store.keep_daily([2026, 12, d]).unwrap());
        let mut names: Vec<_> = fs::read_dir(dir.join("backups")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!((names.len(), names[0].as_str(), names[1].as_str()), (8, "mine.json", "settings-2026-12-03.json"));
        store.save(&Settings::default()).unwrap();
        assert_eq!(store.read_backup(&dir.join("backups/settings-2026-12-09.json")).unwrap(), s);
        assert!(dir.join("settings before restoring.json").exists());
        fs::write(dir.join("other.json"), "{\"name\":1}").unwrap();
        assert!(store.read_backup(&dir.join("other.json")).is_err());
    }

    #[test]
    fn upgrade_copies_once_and_preserves_original() {
        let root = temp_dir("upgrade");
        let old = root.join("OpenHeadset");
        let new = root.join("Perimate");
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
    fn the_new_name_brings_everything_along() {
        let root = temp_dir("renamed");
        let (older, old, new) = (root.join("OpenHeadset"), root.join("OpenPeripherals"), root.join("Perimate"));
        fs::create_dir(&older).unwrap();
        fs::write(older.join("settings.json"), r#"{"voice":{"pitch":1}}"#).unwrap();
        fs::create_dir_all(old.join("sounds")).unwrap();
        fs::write(old.join("sounds/horn.bin"), "horn").unwrap();
        fs::write(old.join("batteries.json"), "{}").unwrap();
        fs::write(old.join("settings.json"), r#"{"voice":{"pitch":4}}"#).unwrap();
        // A first start from a script leaves its request there before the settings are read.
        fs::create_dir(&new).unwrap();
        fs::write(new.join("requests.txt"), "mute").unwrap();
        assert_eq!(open_upgraded(new.clone()).1.voice.pitch, 4);
        assert_eq!(fs::read_to_string(new.join("sounds/horn.bin")).unwrap(), "horn");
        assert!(new.join("batteries.json").exists() && old.join("settings.json").exists() && old.join("sounds/horn.bin").exists());
        assert_eq!(fs::read_to_string(new.join("requests.txt")).unwrap(), "mute");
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
