//! Switching Equalizer APO on and off for one playback device or microphone.
//!
//! Windows reads from a device's `FxProperties` which effects to load for it. Equalizer APO puts
//! its two effects there (only the first for a microphone) and keeps what was there before under its own key, so that its own Device
//! Selector and its uninstaller can put everything back. This does the same, in the same format.
use std::io;
use winreg::{
    RegKey,
    enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE},
};

const DEVICES: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\MMDevices\\Audio";
const BACKUPS: &str = "SOFTWARE\\EqualizerAPO\\Child APOs";

const PRE_MIX: &str = "{EACD2258-FCAC-4FF4-B36D-419E924A6D79}";
const POST_MIX: &str = "{EC1CC9CE-FAED-4822-828A-82A81A6F018F}";
const DEFAULT_MODE: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
/// Written in place of an effect that was not there.
const NOTHING: &str = "!VALUE";
/// Written if there was no place for effects at all.
const NO_KEY: &str = "!KEY";

/// Values of `FxProperties` by number: 1 and 2 are the old pair of effects; 5, 6 and 7 the newer
/// ones for a stream, a mode and the whole device.
fn effect(n: u32) -> String {
    format!("{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},{n}")
}
/// The sound modes such a newer effect is used for.
fn modes(n: u32) -> String {
    format!("{{d3993a3f-99c2-4402-b5ec-a92a0367664b}},{n}")
}
const EFFECTS: [u32; 5] = [1, 2, 5, 6, 7];
/// Set when the user turned off "audio enhancements" for the device.
const EFFECTS_OFF: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";
/// Present on Bluetooth devices that Windows 11 combines into one.
const COMBINED: &str = "{b3f8fa53-0004-438e-9003-51a46e139bfc},41";

/// The only form in which a device is accepted, since it becomes part of a registry path.
pub fn is_guid(s: &str) -> bool {
    s.len() == 38
        && s.bytes().enumerate().all(|(i, c)| match i {
            0 => c == b'{',
            37 => c == b'}',
            9 | 14 | 19 | 24 => c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn text(key: &RegKey, name: &str) -> io::Result<Option<String>> {
    match key.get_value::<String, _>(name) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn remove(key: &RegKey, name: &str) -> io::Result<()> {
    match key.delete_value(name) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn ours(effect: &str) -> bool {
    effect.eq_ignore_ascii_case(PRE_MIX) || effect.eq_ignore_ascii_case(POST_MIX)
}

fn on_in(fx: &RegKey) -> bool {
    EFFECTS.iter().any(|&n| text(fx, &effect(n)).is_ok_and(|v| v.is_some_and(|v| ours(&v))))
        && !fx.get_value::<u32, _>(EFFECTS_OFF).is_ok_and(|v| v != 0)
}

/// The entry of a device, and whether it is a microphone.
fn device(guid: &str) -> io::Result<(RegKey, bool)> {
    if !is_guid(guid) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let open = |kind: &str| RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(format!("{DEVICES}\\{kind}\\{guid}"));
    match open("Render") {
        Ok(d) => Ok((d, false)),
        Err(_) => open("Capture").map(|d| (d, true)),
    }
}

pub fn is_on(guid: &str) -> bool {
    device(guid).and_then(|(d, _)| d.open_subkey("FxProperties")).is_ok_and(|fx| on_in(&fx))
}

pub fn is_microphone(guid: &str) -> bool {
    device(guid).is_ok_and(|(_, microphone)| microphone)
}

/// Where a microphone gets its effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// For each program, after Windows' own echo and noise filters. Programs that ask for the raw
    /// microphone go past it.
    Program,
    /// In the device, where nothing goes past.
    Device,
}

/// Where a microphone has its effect now, if it could be in either place.
pub fn place(guid: &str) -> Option<Place> {
    let (device, microphone) = device(guid).ok()?;
    if microphone { place_in(&device, &device.open_subkey("FxProperties").ok()?) } else { None }
}

fn place_in(device: &RegKey, fx: &RegKey) -> Option<Place> {
    let at = |n| text(fx, &effect(n)).ok().flatten().is_some_and(|v| ours(&v));
    match () {
        _ if at(7) => Some(Place::Device),
        _ if at(5) && !combined(device) => Some(Place::Program),
        _ => None,
    }
}

fn combined(device: &RegKey) -> bool {
    device.open_subkey("Properties").is_ok_and(|p| p.get_raw_value(COMBINED).is_ok())
}

/// What switching on changed, to take back exactly that.
#[derive(Debug, PartialEq)]
pub struct Undo {
    added: bool,
    /// It was in another place before.
    moved: Option<Place>,
    effects_off: Option<u32>,
}

impl Undo {
    /// False if it was switched on already. Then the audio service can go on running.
    pub fn needed(&self) -> bool {
        self.added || self.moved.is_some() || self.effects_off.is_some()
    }
}

/// Whether Windows can load Equalizer APO at all. Without this its entries would only silence
/// the driver's own effects. Also sets what Windows needs to accept it, as its installer does.
fn loadable() -> io::Result<()> {
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    for id in [PRE_MIX, POST_MIX] {
        let dll: String = machine.open_subkey(format!("SOFTWARE\\Classes\\CLSID\\{id}\\InprocServer32"))?.get_value("")?;
        if !std::path::Path::new(&dll).exists() {
            return Err(io::ErrorKind::NotFound.into());
        }
    }
    let name = "DisableProtectedAudioDG";
    let (audio, _) = machine.create_subkey("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Audio")?;
    match audio.get_value::<u32, _>(name) {
        Ok(1) => Ok(()),
        _ => audio.set_value(name, &1u32),
    }
}

fn with_keys<T>(guid: &str, f: impl FnOnce(&RegKey, &RegKey, bool) -> io::Result<T>) -> io::Result<T> {
    let (device, microphone) = device(guid)?;
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (backups, _) = machine.create_subkey(BACKUPS)?;
    let result = f(&device, &backups, microphone);
    let empty = backups.enum_keys().next().is_none();
    drop(backups);
    if empty {
        // Left behind, it would keep Equalizer APO's uninstaller from removing its key.
        let _ = machine.delete_subkey(BACKUPS);
    }
    result
}

/// Needs administrator rights, and works once Windows' audio service was started again.
pub fn switch_on(guid: &str, place: Place) -> io::Result<Undo> {
    with_keys(guid, |device, backups, microphone| {
        loadable()?;
        add(device, backups, guid, microphone.then_some(place))
    })
}

/// Leave the original CLSIDs in the rollback record, but don't cascade the
/// manufacturer's processor behind the independent Game processor.
pub fn detach_inzone(guid:&str)->io::Result<bool>{
    with_keys(guid, |_,backups,mic|{
        if mic || !is_on(guid){return Err(io::ErrorKind::InvalidInput.into())}
        let key=backups.open_subkey_with_flags(guid,KEY_READ|KEY_SET_VALUE)?;
        let mut changed=false;
        for (name,clsid) in [("PreMixChild","{91E0E40B-B337-4FBA-B5D6-A2A6A5ECC93D}"),("PostMixChild","{C3E23499-5356-4092-A10A-9821EF789E01}")]{
            if text(&key,name)?.is_some_and(|s|s.eq_ignore_ascii_case(clsid)){
                key.set_value(name,&"")?;
                changed=true;
            }
        }
        Ok(changed)
    })
}

pub fn undo(guid: &str, u: &Undo) -> io::Result<()> {
    with_keys(guid, |device, backups, _| take_back(device, backups, guid, u))
}

fn take_back(device: &RegKey, backups: &RegKey, guid: &str, u: &Undo) -> io::Result<()> {
    if let Some(v) = u.effects_off {
        effects_of(device)?.set_value(EFFECTS_OFF, &v)?;
    }
    match u.moved {
        Some(place) => {
            remove_from(device, backups, guid)?;
            add(device, backups, guid, Some(place)).map(|_| ())
        }
        None if u.added => remove_from(device, backups, guid),
        None => Ok(()),
    }
}

fn effects_of(device: &RegKey) -> io::Result<RegKey> {
    device.open_subkey_with_flags("FxProperties", KEY_READ | KEY_SET_VALUE)
}

/// `microphone`: where, if it is one.
fn add(device: &RegKey, backups: &RegKey, guid: &str, microphone: Option<Place>) -> io::Result<Undo> {
    let fx = effects_of(device)?;
    // In the wrong place: first everything as it was.
    let moved = place_in(device, &fx).filter(|now| microphone.is_some_and(|want| want != *now) && backups.open_subkey(guid).is_ok());
    if moved.is_some() {
        remove_from(device, backups, guid)?;
    }
    let mut before = vec![];
    for n in EFFECTS {
        before.push((n, text(&fx, &effect(n))?));
    }
    let added = !before.iter().any(|(_, v)| v.as_ref().is_some_and(|v| ours(v)));
    let effects_off = fx.get_value(EFFECTS_OFF).ok();
    if added {
        let had = |n: u32| before.iter().find(|(m, _)| *m == n).and_then(|(_, v)| v.clone());
        let multiple = [13, 14, 15].iter().any(|&n| fx.get_raw_value(effect(n)).is_ok());
        let newer = multiple || [5, 6, 7].iter().any(|&n| had(n).is_some());
        // Where the two effects go: the old pair only if the driver knows nothing else, and
        // "mode" instead of "whole device" for combined devices, where the latter is not used.
        let (pre, post) = match () {
            _ if !newer && (had(1).is_some() || had(2).is_some()) => (1, 2),
            _ if combined(device) => (5, 6),
            _ if microphone == Some(Place::Device) => (7, 5),
            _ => (5, 7),
        };
        // The driver's own effects in those places go on working, called by Equalizer APO.
        let (own_pre, own_post) = match (had(pre), had(post)) {
            (None, None) => (had(1), had(2)),
            own => own,
        };
        // A microphone has only the first of the two; what its driver has in the other stays.
        let own_post = own_post.filter(|_| microphone.is_none());

        // First the way back, then the change.
        let (backup, _) = backups.create_subkey(guid)?;
        for (n, v) in &before {
            backup.set_value(effect(*n), &v.as_deref().unwrap_or(NOTHING))?;
        }
        backup.set_value("PreMixChild", &own_pre.unwrap_or_default())?;
        backup.set_value("PostMixChild", &own_post.unwrap_or_default())?;
        backup.set_value("AllowSilentBufferModification", &"false")?;
        backup.set_value("Version", &"2")?;

        let change = || {
            for &(n, ours) in &[(pre, PRE_MIX), (post, POST_MIX)][..if microphone.is_some() { 1 } else { 2 }] {
                fx.set_value(effect(n), &ours)?;
                if n >= 5 && fx.get_raw_value(modes(n)).is_err() {
                    fx.set_value(modes(n), &vec![DEFAULT_MODE])?;
                }
            }
            if pre >= 5 {
                remove(&fx, &effect(1))?;
                remove(&fx, &effect(2))?;
            }
            Ok(())
        };
        if let Err(e) = change() {
            let _ = remove_from(device, backups, guid);
            if let Some(before) = moved {
                let _ = add(device, backups, guid, Some(before));
            }
            return Err(e);
        }
    }
    remove(&fx, EFFECTS_OFF)?;
    Ok(Undo { added: added && moved.is_none(), moved, effects_off })
}

fn remove_from(device: &RegKey, backups: &RegKey, guid: &str) -> io::Result<()> {
    let backup = backups.open_subkey(guid)?;
    let mut before = vec![];
    for n in EFFECTS {
        before.push((n, text(&backup, &effect(n))?.ok_or(io::ErrorKind::NotFound)?));
    }
    drop(backup);
    if before.iter().any(|(_, v)| v == NO_KEY) {
        device.delete_subkey_all("FxProperties")?;
    } else {
        let fx = effects_of(device)?;
        for (n, v) in before {
            match v.as_str() {
                NOTHING | "" => remove(&fx, &effect(n))?,
                v => fx.set_value(effect(n), &v)?,
            }
        }
    }
    backups.delete_subkey_all(guid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temp_dir;
    use std::collections::BTreeMap;

    const ID: &str = "{58e8a8a1-98e1-4e4e-883b-0b15bb81f827}";

    /// A registry of its own in a file, so that nothing of the PC is touched.
    fn registry(name: &str, effects: &[(u32, &str)]) -> (RegKey, RegKey, RegKey) {
        let root = RegKey::load_app_key(temp_dir(name).join("hive"), false).unwrap();
        let device = root.create_subkey("device").unwrap().0;
        let fx = device.create_subkey("FxProperties").unwrap().0;
        for (n, v) in effects {
            fx.set_value(effect(*n), v).unwrap();
        }
        fx.set_value("{other},0", &7u32).unwrap();
        (device, root.create_subkey("backups").unwrap().0, fx)
    }

    fn all(fx: &RegKey) -> BTreeMap<String, Vec<u8>> {
        fx.enum_values().map(|v| v.unwrap()).map(|(n, v)| (n, v.bytes.to_vec())).collect()
    }

    #[test]
    fn on_and_off_again_leaves_the_driver_as_it_was() {
        let cases: [(&str, &[(u32, &str)], u32, u32, &str, &str); 4] = [
            ("apo-none", &[(13, "{m}")], 5, 7, "", ""),
            ("apo-new", &[(5, "{stream}"), (6, "{mode}"), (7, "{all}")], 5, 7, "{stream}", "{all}"),
            ("apo-old", &[(1, "{l}"), (2, "{g}")], 1, 2, "{l}", "{g}"),
            ("apo-mixed", &[(1, "{l}"), (2, "{g}"), (6, "{mode}")], 5, 7, "{l}", "{g}"),
        ];
        for (name, effects, pre, post, own_pre, own_post) in cases {
            let (device, backups, fx) = registry(name, effects);
            let before = all(&fx);
            assert!(!on_in(&fx));
            add(&device, &backups, ID, None).unwrap();
            assert!(on_in(&fx), "{name}");
            assert_eq!(text(&fx, &effect(pre)).unwrap().as_deref(), Some(PRE_MIX), "{name}");
            assert_eq!(text(&fx, &effect(post)).unwrap().as_deref(), Some(POST_MIX), "{name}");
            let b = backups.open_subkey(ID).unwrap();
            assert_eq!(text(&b, "PreMixChild").unwrap().as_deref(), Some(own_pre), "{name}");
            assert_eq!(text(&b, "PostMixChild").unwrap().as_deref(), Some(own_post), "{name}");
            // A second time changes nothing, above all not the backup.
            let (changed, saved) = (all(&fx), all(&b));
            add(&device, &backups, ID, None).unwrap();
            assert_eq!((all(&fx), all(&b)), (changed, saved), "{name}");
            drop(b);

            remove_from(&device, &backups, ID).unwrap();
            let mut after = all(&fx);
            // The list of modes stays, as with Equalizer APO itself. It does nothing alone.
            after.retain(|n, _| !n.starts_with("{d3993a3f"));
            assert_eq!(after, before, "{name}");
            assert!(backups.open_subkey(ID).is_err());
        }
    }

    #[test]
    fn microphones_get_one_effect_and_keep_the_rest() {
        let (device, backups, fx) = registry("apo-mic", &[(5, "{stream}"), (6, "{mode}"), (7, "{all}")]);
        let before = all(&fx);
        let undo = add(&device, &backups, ID, Some(Place::Program)).unwrap();
        assert!(on_in(&fx));
        let now = [5, 6, 7].map(|n| text(&fx, &effect(n)).unwrap().unwrap());
        assert_eq!(now, [PRE_MIX, "{mode}", "{all}"]);
        let b = backups.open_subkey(ID).unwrap();
        assert_eq!(text(&b, "PreMixChild").unwrap().as_deref(), Some("{stream}"));
        assert_eq!(text(&b, "PostMixChild").unwrap().as_deref(), Some(""));
        drop(b);
        take_back(&device, &backups, ID, &undo).unwrap();
        let mut after = all(&fx);
        after.retain(|n, _| !n.starts_with("{d3993a3f"));
        assert_eq!(after, before);
    }

    #[test]
    fn a_microphone_changes_its_place_and_back() {
        let (device, backups, fx) = registry("apo-place", &[(5, "{stream}"), (7, "{all}")]);
        let before = all(&fx);
        let clean = |fx: &RegKey| {
            let mut now = all(fx);
            now.retain(|n, _| !n.starts_with("{d3993a3f"));
            now
        };
        let now = || [5, 7].map(|n| text(&fx, &effect(n)).unwrap().unwrap());
        let own = || text(&backups.open_subkey(ID).unwrap(), "PreMixChild").unwrap().unwrap();
        add(&device, &backups, ID, Some(Place::Program)).unwrap();
        assert_eq!((place_in(&device, &fx), now()), (Some(Place::Program), [PRE_MIX.into(), "{all}".into()]));
        let undo = add(&device, &backups, ID, Some(Place::Device)).unwrap();
        assert!(undo.needed() && !undo.added);
        // The driver's own effects go on working in both places.
        assert_eq!((place_in(&device, &fx), now(), own()), (Some(Place::Device), ["{stream}".into(), PRE_MIX.into()], "{all}".into()));
        assert!(!add(&device, &backups, ID, Some(Place::Device)).unwrap().needed());
        take_back(&device, &backups, ID, &undo).unwrap();
        assert_eq!((place_in(&device, &fx), now(), own()), (Some(Place::Program), [PRE_MIX.into(), "{all}".into()], "{stream}".into()));
        remove_from(&device, &backups, ID).unwrap();
        assert_eq!(clean(&fx), before);
    }

    #[test]
    fn combined_devices_use_the_mode_effect() {
        let (device, backups, fx) = registry("apo-combined", &[]);
        device.create_subkey("Properties").unwrap().0.set_value(COMBINED, &1u32).unwrap();
        add(&device, &backups, ID, None).unwrap();
        assert_eq!(text(&fx, &effect(6)).unwrap().as_deref(), Some(POST_MIX));
        assert_eq!(text(&fx, &effect(7)).unwrap(), None);
    }

    #[test]
    fn turned_off_enhancements_are_turned_on() {
        let (device, backups, fx) = registry("apo-enh", &[]);
        fx.set_value(EFFECTS_OFF, &1u32).unwrap();
        let before = all(&fx);
        let first = add(&device, &backups, ID, None).unwrap();
        take_back(&device, &backups, ID, &first).unwrap();
        let mut after = all(&fx);
        after.retain(|n, _| !n.starts_with("{d3993a3f"));
        assert_eq!(after, before, "as before, with enhancements off");

        add(&device, &backups, ID, None).unwrap();
        fx.set_value(EFFECTS_OFF, &1u32).unwrap();
        assert!(!on_in(&fx));
        let again = add(&device, &backups, ID, None).unwrap();
        assert!(on_in(&fx));
        assert!(again.needed());
        // It was there before, so taking back leaves it there.
        assert_eq!(again, Undo { added: false, moved: None, effects_off: Some(1) });
        take_back(&device, &backups, ID, &again).unwrap();
        assert!(!on_in(&fx));
        assert!(backups.open_subkey(ID).is_ok());
    }

    #[test]
    fn a_device_without_effects_is_left_alone() {
        let root = RegKey::load_app_key(temp_dir("apo-nokey").join("hive"), false).unwrap();
        let (device, backups) = (root.create_subkey("d").unwrap().0, root.create_subkey("b").unwrap().0);
        assert!(add(&device, &backups, ID, None).is_err());
        assert!(backups.open_subkey(ID).is_err());
        assert!(remove_from(&device, &backups, ID).is_err(), "nothing to go back to");
    }

    #[test]
    fn only_real_ids_are_accepted() {
        assert!(is_guid(ID));
        for bad in ["", "{}", "58e8a8a1-98e1-4e4e-883b-0b15bb81f827", "{58e8a8a1-98e1-4e4e-883b-0b15bb81f8\\7}"] {
            assert!(!is_guid(bad), "{bad}");
            assert!(switch_on(bad, Place::Program).is_err());
        }
    }
}
