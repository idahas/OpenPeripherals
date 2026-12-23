//! Equalizer APO: the free system-wide equalizer the app can drive.
use crate::{
    eq,
    model::{Band, BandKind, EqState, FREQS, PARTS, VoicePreset, VoiceSettings},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const FILE: &str = "openperipherals.txt";
// Existing installations may grant write access only to the previously included file.
const LEGACY_FILE: &str = "openheadset.txt";
/// The voice changer for Equalizer APO. The number goes up whenever the add-on changes, so that a
/// new version is installed beside one that Windows still has open.
pub const ADDON: &str = "openperipherals-voice-4.dll";
/// Those before it go on working until the user lets the new one be installed. The first of all
/// knows only the ready voices.
const BEFORE: [&str; 2] = ["openperipherals-voice-3.dll", "openperipherals-voice-2.dll"];
const FIRST: &str = "openperipherals-voice-1.dll";

/// How the add-on is to be used for the microphones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plugin {
    pub file: &'static str,
    /// It knows voices of one's own and the soundboard.
    pub able: bool,
    /// Whether the soundboard is heard.
    pub board: bool,
}

#[derive(Debug, PartialEq)]
pub enum ApoError {
    NotInstalled,
    /// Installed, but not switched on for a connected device.
    NoDevice,
    /// Windows refused the write.
    Denied,
    Other(String),
}

impl std::fmt::Display for ApoError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("System-wide EQ needs Equalizer APO, which is not installed."),
            Self::NoDevice => f.write_str("Equalizer APO is not switched on for your sound device yet."),
            Self::Denied => f.write_str("Windows blocked access to Equalizer APO. Allow it once to continue."),
            Self::Other(e) => write!(f, "Could not write the Equalizer APO file: {e}"),
        }
    }
}

impl From<io::Error> for ApoError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::PermissionDenied => Self::Denied,
            _ => Self::Other(e.to_string()),
        }
    }
}

/// Equalizer APO's config folder, from its registry key or the default place. A copy with its
/// own settings folder leaves the real one alone.
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("OPENPERIPHERALS_DIR") {
        return PathBuf::from(d).join("apo");
    }
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\EqualizerAPO")
        .and_then(|k| k.get_value::<String, _>("ConfigPath"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_else(|| "C:\\Program Files".into()))
                .join("EqualizerAPO\\config")
        })
}

/// The folder Equalizer APO is installed in. Its key and settings can outlive it.
pub fn install_dir() -> Option<PathBuf> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\EqualizerAPO").ok()?;
    let dir = PathBuf::from(key.get_value::<String, _>("InstallPath").ok()?);
    dir.join("EqualizerAPO.dll").is_file().then_some(dir)
}

/// The newest add-on that is there.
pub fn library() -> Option<&'static str> {
    let dir = install_dir()?.join("VSTPlugins");
    [ADDON, BEFORE[0], BEFORE[1], FIRST].into_iter().find(|f| dir.join(f).is_file())
}

pub fn able(library: &str) -> bool {
    library != FIRST
}

/// Where the voice add-on belongs, whether it is there or not.
pub fn addon() -> Option<PathBuf> {
    Some(install_dir()?.join("VSTPlugins").join(ADDON))
}

fn code(k: BandKind) -> &'static str {
    match k {
        BandKind::Peak => "PK",
        BandKind::LowShelf => "LSC",
        BandKind::HighShelf => "HSC",
        BandKind::LowPass => "LPQ",
        BandKind::HighPass => "HPQ",
        BandKind::Notch => "NO",
    }
}

pub fn to_text(e: &EqState) -> String {
    let mut t = String::from("# OpenPeripherals\r\n");
    if !e.on {
        return t + "Preamp: 0.0 dB\r\n";
    }
    t += &format!("Preamp: {:.1} dB\r\n", eq::preamp(e));
    if eq::is_graphic(e) {
        let points: Vec<_> =
            e.bands.iter().map(|b| format!("{} {:.1}", b.freq, if b.on { b.gain } else { 0. })).collect();
        return t + "GraphicEQ: " + &points.join("; ") + "\r\n";
    }
    // Bands without gain do nothing. If there is nothing else they stay, so the text can be read back.
    let flat = e.bands.iter().all(|b| b.kind.has_gain() && b.gain == 0.);
    for b in &e.bands {
        let on = if b.on { "ON" } else { "OFF" };
        if b.kind.has_gain() {
            if b.gain != 0. || flat {
                t += &format!("Filter: {on} {} Fc {} Hz Gain {:.1} dB Q {}\r\n", code(b.kind), b.freq, b.gain, b.q);
            }
        } else {
            t += &format!("Filter: {on} {} Fc {} Hz Q {}\r\n", code(b.kind), b.freq, b.q);
        }
    }
    t
}

/// The curve for a file of its own, whether or not the equalizer is on right now.
pub fn export(e: &EqState) -> String {
    to_text(&EqState { on: true, ..e.clone() })
}

/// Only for what is played: without this a microphone with Equalizer APO on it would get the
/// headphones' curve as well.
pub fn for_playback(text: &str) -> String {
    format!("If: stage != \"capture\"\r\n{text}EndIf:\r\n")
}

/// The voice changer for every microphone Equalizer APO is switched on for. The names are those
/// the add-on tells; a name without a folder means Equalizer APO's own one for add-ons. The stage
/// is named in case the lines before our file chose another one.
pub fn for_microphones(v: &VoiceSettings, plugin: Plugin) -> String {
    let mut more = String::new();
    if plugin.able {
        for (name, amount) in PARTS.iter().zip(v.parts()).filter(|(_, a)| *a > 0) {
            more += &format!(" {name} {amount}");
        }
    }
    if plugin.able && plugin.board {
        more += " Board 1";
    }
    // Only the newest knows these. The others would refuse the whole line.
    let t = v.tools;
    if plugin.file == ADDON {
        for (name, amount) in [("Compress", t.compress), ("Deess", t.deess)].iter().filter(|(_, a)| *a > 0) {
            more += &format!(" {name} {amount}");
        }
    }
    let mut tone = String::new();
    for (kind, gain) in ["LSC Fc 160 Hz", "PK Fc 1200 Hz", "HSC Fc 6000 Hz"].iter().zip(t.tone).filter(|(_, g)| *g != 0) {
        tone += &format!("Filter: ON {kind} Gain {gain} dB Q 0.7\r\n");
    }
    let preset = VoicePreset::ALL.iter().position(|p| *p == v.preset).unwrap_or(0);
    format!(
        "Stage: capture\r\nIf: stage == \"capture\"\r\nVSTPlugin: Library {} Preset {preset} Pitch {} Level {} Denoise {}{more}\r\n{tone}EndIf:\r\n",
        plugin.file, v.pitch, v.level, v.denoise as u8
    )
}

/// Lets headphones sound more like speakers in front of you: each ear hears a little of the other
/// side, later and duller, and two early echoes of a room. `amount` in percent.
pub fn room(amount: u8) -> String {
    let a = f32::from(amount.min(100)) / 100.;
    if a == 0. {
        return String::new();
    }
    let (cross, near, far) = (0.45 * a, 0.16 * a, 0.10 * a);
    // Never louder than before.
    let own = 1. / (1. + cross + near + far);
    let [cross, near, far] = [cross, near, far].map(|v| v * own);
    format!(
        "Copy: XL=L XR=R YL=L YR=R ZL=L ZR=R\r\n\
         Channel: XL XR\r\nFilter: ON LPQ Fc 900 Hz Q 0.6\r\nDelay: 0.3 ms\r\n\
         Channel: YL YR\r\nFilter: ON HPQ Fc 250 Hz Q 0.7\r\nFilter: ON LPQ Fc 5000 Hz Q 0.7\r\nDelay: 11 ms\r\n\
         Channel: ZL ZR\r\nFilter: ON HPQ Fc 250 Hz Q 0.7\r\nFilter: ON LPQ Fc 3500 Hz Q 0.7\r\nDelay: 19 ms\r\n\
         Channel: all\r\n\
         Copy: L={own:.3}*L+{cross:.3}*XR+{near:.3}*YR+{far:.3}*ZL R={own:.3}*R+{cross:.3}*XL+{near:.3}*YL+{far:.3}*ZR\r\n"
    )
}

fn parse_points(rest: &str) -> Option<Vec<Band>> {
    let points: Vec<(f32, f32)> = rest
        .split(';')
        .filter_map(|p| {
            let mut n = p.split_whitespace().map(|v| v.parse::<f32>());
            Some((n.next()?.ok()?, n.next()?.ok()?))
        })
        .filter(|(f, g)| *f > 0. && f.is_finite() && g.is_finite())
        .collect();
    if points.len() < 2 {
        return None;
    }
    let nearest = |f: f32| points.iter().min_by(|a, b| (a.0 / f).ln().abs().total_cmp(&(b.0 / f).ln().abs()));
    Some(FREQS.iter().map(|&freq| Band { freq, gain: nearest(freq).unwrap().1, ..Band::default() }).collect())
}

/// Read an Equalizer APO or AutoEq text. `None` if it holds no filters.
pub fn parse(text: &str) -> Option<EqState> {
    parse_all(text).map(|(e, _)| e)
}

/// What to tell about filters that did not make it.
pub fn left_out_note(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 filter was left out: too many or not supported.".into()),
        n => Some(format!("{n} filters were left out: too many or not supported.")),
    }
}

/// The same as `parse`, and how many filters that are on had to be left out: those beyond ten and
/// those of a kind the app does not have.
pub fn parse_all(text: &str) -> Option<(EqState, usize)> {
    let mut left_out = 0;
    let mut e = EqState { bands: vec![], auto_preamp: true, preset: "Imported".into(), ..EqState::default() };
    for line in text.lines() {
        let Some((head, rest)) = line.trim().split_once(':') else { continue };
        let words: Vec<&str> = rest.split_whitespace().collect();
        let after = |key: &str| {
            let i = words.iter().position(|w| w.eq_ignore_ascii_case(key))?;
            words.get(i + 1)?.parse::<f32>().ok().filter(|v| v.is_finite())
        };
        let head = head.trim().to_ascii_lowercase();
        if head == "preamp" {
            if let Some(v) = words.first().and_then(|w| w.parse().ok()) {
                e.preamp = v;
                e.auto_preamp = false;
            }
        } else if head == "graphiceq" {
            if let Some(b) = parse_points(rest) {
                e.bands = b;
                e.filters = false;
            }
        } else if head.starts_with("filter") {
            let (Some(on), Some(kind)) = (words.first(), words.get(1)) else { continue };
            let on = on.eq_ignore_ascii_case("ON");
            // Room EQ Wizard writes "None" for the places it does not use.
            let counts = on && !kind.eq_ignore_ascii_case("None");
            let Some(freq) = after("Fc") else {
                left_out += counts as usize;
                continue;
            };
            let kind = match kind.to_ascii_uppercase().as_str() {
                "PK" | "PEQ" => BandKind::Peak,
                "LS" | "LSC" => BandKind::LowShelf,
                "HS" | "HSC" => BandKind::HighShelf,
                "LP" | "LPQ" => BandKind::LowPass,
                "HP" | "HPQ" => BandKind::HighPass,
                "NO" => BandKind::Notch,
                _ => {
                    left_out += counts as usize;
                    continue;
                }
            };
            let gain = after("Gain").unwrap_or(0.);
            if e.bands.len() < 10 {
                e.filters = true;
                e.bands.push(Band {
                    on,
                    kind,
                    freq,
                    gain,
                    q: after("Q").unwrap_or(0.71),
                });
            } else if on && !(kind.has_gain() && gain == 0.) {
                left_out += 1;
            }
        }
    }
    if e.bands.is_empty() {
        return None;
    }
    e.sanitize();
    Some((e, left_out))
}

/// Whether our file, as it is now, changes the voice.
pub fn changes_voice(dir: &Path) -> bool {
    fs::read_to_string(our_file(dir)).is_ok_and(|t| t.contains("VSTPlugin:"))
}

/// Whether the user has filters of their own in Equalizer APO that a microphone gets as well:
/// those not meant for certain devices or only for what is played.
pub fn others_on_microphone(dir: &Path) -> bool {
    let text = fs::read(dir.join("config.txt")).unwrap_or_default();
    let (mut everywhere, mut recorded) = (true, true);
    for line in String::from_utf8_lossy(&text).lines() {
        let Some((key, value)) = line.trim().split_once(':') else { continue };
        let (key, value) = (key.trim().to_lowercase(), value.trim().to_lowercase());
        match key.as_str() {
            "device" => everywhere = value == "all",
            "stage" => recorded = value.split_whitespace().any(|s| s == "capture"),
            "include" if value == FILE || value == LEGACY_FILE => {}
            "channel" | "if" | "elseif" | "else" | "endif" | "eval" => {}
            k if k.starts_with('#') => {}
            "preamp" | "graphiceq" | "include" | "convolution" | "delay" | "copy" | "vstplugin"
            | "loudnesscorrection" if everywhere && recorded => return true,
            k if k.starts_with("filter") && everywhere && recorded => return true,
            _ => {}
        }
    }
    false
}

/// Write the equalizer. Returns true if Equalizer APO's config.txt includes our file.
pub fn write(dir: &Path, text: &str) -> Result<bool, ApoError> {
    if !dir.is_dir() {
        return Err(ApoError::NotInstalled);
    }
    // Equalizer APO reads the file again whenever it is written.
    let path = our_file(dir);
    if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
        fs::write(path, text)?;
    }
    Ok(included(dir))
}

pub fn included(dir: &Path) -> bool {
    active_file(dir).is_some()
}

fn active_file(dir: &Path) -> Option<&'static str> {
    let text = fs::read(dir.join("config.txt")).unwrap_or_default();
    let config = String::from_utf8_lossy(&text);
    [FILE, LEGACY_FILE].into_iter().find(|file| {
        config.lines().any(|line| line.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("include") && v.trim().eq_ignore_ascii_case(file)
        }))
    })
}

/// Whatever device the lines above are about, ours are for all of them.
pub fn include_lines() -> String {
    format!("\r\nDevice: all\r\nChannel: all\r\nInclude: {FILE}\r\n")
}

/// Add our file to config.txt, keeping everything already there.
pub fn include(dir: &Path) -> Result<(), ApoError> {
    if !dir.is_dir() {
        return Err(ApoError::NotInstalled);
    }
    if !included(dir) {
        use io::Write;
        let mut f = fs::OpenOptions::new().append(true).create(true).open(dir.join("config.txt"))?;
        f.write_all(include_lines().as_bytes())?;
    }
    Ok(())
}

/// A fresh installation comes with an example that changes the sound. Keep it under another
/// name and start clean.
pub fn start_clean(dir: &Path) -> io::Result<()> {
    let config = dir.join("config.txt");
    if config.exists() {
        let free = (1..).map(|i| match i {
            1 => dir.join("config before OpenPeripherals.txt"),
            i => dir.join(format!("config before OpenPeripherals {i}.txt")),
        });
        fs::rename(&config, free.into_iter().find(|p| !p.exists()).unwrap_or_else(|| dir.join("config.bak")))?;
    }
    fs::write(config, "")
}

pub fn our_file(dir: &Path) -> PathBuf {
    dir.join(active_file(dir).unwrap_or(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temp_dir;

    #[test]
    fn graphic_text_survives_a_round_trip() {
        let e = EqState::from_gains("x", &[-5., -4., -2., 0., 1., 2., 4., 6., 4., 2.]);
        let t = to_text(&e);
        assert!(t.contains("GraphicEQ: 32 -5.0; 64 -4.0; 125 -2.0;"), "{t}");
        assert_eq!(parse(&t).unwrap().bands, e.bands);
    }

    #[test]
    fn reads_autoeq_files_and_writes_them_back() {
        let t = "Preamp: -6.2 dB\nFilter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.70\nFilter 2: OFF PK Fc 2500 Hz Gain -3.1 dB Q 1.41\nFilter 3: ON HPQ Fc 30 Hz Q 0.7\n";
        let e = parse(t).unwrap();
        assert_eq!((e.preamp, e.auto_preamp), (-6.2, false));
        assert_eq!((e.bands[0].kind, e.bands[0].freq, e.bands[0].gain), (BandKind::LowShelf, 105., 5.5));
        assert!(!e.bands[1].on);
        let out = to_text(&e);
        assert!(out.contains("Preamp: -6.2 dB"));
        assert!(out.contains("Filter: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.7"));
        assert!(out.contains("Filter: ON HPQ Fc 30 Hz Q 0.7"));
        assert_eq!(parse(&out).unwrap().bands[..3], e.bands[..3]);
    }

    #[test]
    fn rejects_text_without_filters() {
        assert!(parse("hello\nPreamp: -3 dB").is_none());
        assert!(parse("Filter: ON PK Fc NaN Hz Gain 3 dB").is_none());
    }

    #[test]
    fn off_means_flat() {
        let e = EqState { on: false, ..EqState::from_gains("x", &[6.; 10]) };
        assert_eq!(to_text(&e), "# OpenPeripherals\r\nPreamp: 0.0 dB\r\n");
    }

    #[test]
    fn an_export_keeps_the_curve_while_off() {
        let e = EqState { on: false, ..EqState::from_gains("x", &[6., 0., 0., 0., 0., 0., 0., 0., 0., -3.]) };
        assert_eq!(parse(&export(&e)).unwrap().bands, e.bands);
        let mut flat = EqState::default();
        flat.bands[0].freq = 50.;
        assert_eq!(parse(&export(&flat)).unwrap().bands, flat.bands);
    }

    #[test]
    fn filters_left_out_are_counted() {
        let line = |what: &str| format!("Filter: {what} Q 1\n");
        let ten = line("ON PK Fc 100 Hz Gain 3 dB").repeat(10);
        let count = |t: &str| parse_all(&(ten.clone() + t)).unwrap().1;
        assert_eq!(count(""), 0);
        assert_eq!(count(&line("ON PK Fc 200 Hz Gain 3 dB").repeat(3)), 3);
        // These would do nothing anyway.
        assert_eq!(count(&(line("OFF PK Fc 200 Hz Gain 3 dB") + &line("ON PK Fc 200 Hz Gain 0 dB") + "Filter 9: ON None\n")), 0);
        let (e, n) = parse_all(&(line("ON PK Fc 100 Hz Gain 3 dB") + &line("ON BP Fc 200 Hz"))).unwrap();
        assert_eq!((e.bands[0].freq, n), (100., 1));
        assert!(left_out_note(0).is_none() && left_out_note(2).unwrap().starts_with("2 filters"));
    }

    #[test]
    fn filters_at_the_standard_bands_stay_filters() {
        let t: String = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]
            .iter()
            .map(|f| format!("Filter: ON PK Fc {f} Hz Gain 6.0 dB Q 1.41\n"))
            .collect();
        let e = parse(&t).unwrap();
        // Neighbours add up: more than the 6 dB of each.
        assert!((eq::response(&e, 1000.) - 8.81).abs() < 0.1, "{}", eq::response(&e, 1000.));
        let out = to_text(&e);
        assert!(!out.contains("GraphicEQ") && out.matches("Filter:").count() == 10, "{out}");
        assert_eq!(parse(&out).unwrap().bands, e.bands);
        // And after the settings were saved and read again.
        let saved: EqState = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(to_text(&saved), out);
    }

    #[test]
    fn microphones_are_left_out() {
        let t = for_playback(&to_text(&EqState::from_gains("x", &[1.; 10])));
        assert!(t.starts_with("If: stage != \"capture\"\r\n# OpenPeripherals\r\nPreamp: "), "{t}");
        assert!(t.ends_with("\r\nEndIf:\r\n"), "{t}");
    }

    #[test]
    fn the_room_never_gets_too_loud() {
        assert_eq!(room(0), "");
        for amount in [1, 50, 100, 255] {
            let t = room(amount);
            let last = t.lines().last().unwrap().split("R=").next().unwrap().to_string();
            let sum: f32 = last.split(['=', '+']).filter_map(|p| p.split('*').next()?.parse::<f32>().ok()).sum();
            assert!((0.99..1.01).contains(&sum), "{last}: {sum}");
            assert!(t.contains("Channel: all\r\nCopy: L="), "what follows is for every channel again");
        }
    }

    #[test]
    fn the_voice_is_only_for_microphones() {
        let v = VoiceSettings { preset: VoicePreset::ALL[2], pitch: -4, level: 150, denoise: true, ..VoiceSettings::default() };
        assert_eq!(
            for_microphones(&v, Plugin { file: FIRST, able: false, board: false }),
            "Stage: capture\r\nIf: stage == \"capture\"\r\nVSTPlugin: Library openperipherals-voice-1.dll Preset 2 Pitch -4 Level 150 Denoise 1\r\nEndIf:\r\n"
        );
        let mine = crate::model::CustomVoice { parts: [0, 40, 0, 0, 0, 9, 0, 0, 0, 0], ..Default::default() };
        let v = VoiceSettings { custom: Some(mine), ..v };
        assert!(for_microphones(&v, Plugin { file: ADDON, able: true, board: true }).contains("voice-4.dll Preset 2 Pitch -4 Level 150 Denoise 1 Radio 40 Cave 9 Board 1\r\n"));
        // The gate for the microphone goes the same way as that of an own voice, the higher one wins.
        let plugin = Plugin { file: ADDON, able: true, board: false };
        let gate = |own: Option<u8>, tool: u8, able: bool| {
            let custom = own.map(|g| crate::model::CustomVoice { parts: [0, 0, 0, 0, 0, 0, 0, 0, g, 0], ..Default::default() });
            let tools = crate::model::MicTools { gate: tool, ..Default::default() };
            let text = for_microphones(&VoiceSettings { custom, tools, ..Default::default() }, Plugin { able, ..plugin });
            text.split(" Gate ").nth(1).map(|t| t.split_whitespace().next().unwrap().to_string())
        };
        assert_eq!(gate(None, 0, true), None);
        assert_eq!(gate(None, 45, true).as_deref(), Some("45"));
        assert_eq!(gate(Some(60), 45, true).as_deref(), Some("60"));
        assert_eq!(gate(None, 45, false), None, "an older add-on does not know it");
        let v = VoiceSettings { tools: crate::model::MicTools { compress: 40, deess: 20, tone: [3, 0, -2], gate: 0 }, custom: None, ..v };
        let new = for_microphones(&v, Plugin { file: ADDON, able: true, board: false });
        assert!(new.contains("Denoise 1 Compress 40 Deess 20\r\nFilter: ON LSC Fc 160 Hz Gain 3 dB Q 0.7\r\nFilter: ON HSC Fc 6000 Hz Gain -2 dB Q 0.7\r\nEndIf:"), "{new}");
        let old = for_microphones(&v, Plugin { file: BEFORE[0], able: true, board: false });
        assert!(old.contains("Denoise 1\r\nFilter: ON LSC"), "{old}");
        // The old one would not know these.
        assert!(for_microphones(&v, Plugin { file: FIRST, able: false, board: true }).contains("Denoise 1\r\n"));
    }

    #[test]
    fn sees_the_users_own_filters_for_a_microphone() {
        let d = temp_dir("apo-others");
        fs::create_dir_all(&d).unwrap();
        let others = |t: &str| {
            fs::write(d.join("config.txt"), t).unwrap();
            others_on_microphone(&d)
        };
        assert!(!others(&include_lines()));
        assert!(!others("# Preamp: -6 dB\r\nDevice: Speakers\r\nPreamp: -6 dB"));
        assert!(!others("Stage: post-mix\r\nFilter 1: ON PK Fc 100 Hz Gain 3 dB Q 1"));
        assert!(others("Preamp: -6 dB\r\nInclude: openperipherals.txt"));
        assert!(others("Device: Speakers\r\nDevice: all\r\nInclude: example.txt"));
        assert!(others("Filter 1: ON PK Fc 100 Hz Gain 3 dB Q 1"));
        assert!(!changes_voice(&d));
        fs::write(our_file(&d), for_microphones(&VoiceSettings::default(), Plugin { file: ADDON, able: false, board: false })).unwrap();
        assert!(changes_voice(&d));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_fresh_installation_starts_clean() {
        let d = temp_dir("apo-fresh");
        fs::write(d.join("config.txt"), "Include: example.txt").unwrap();
        start_clean(&d).unwrap();
        include(&d).unwrap();
        assert!(!fs::read_to_string(d.join("config.txt")).unwrap().contains("example"));
        assert_eq!(fs::read_to_string(d.join("config before OpenPeripherals.txt")).unwrap(), "Include: example.txt");
    }

    #[test]
    fn missing_folder_means_not_installed() {
        assert_eq!(write(Path::new("C:\\does\\not\\exist"), ""), Err(ApoError::NotInstalled));
    }

    #[test]
    fn existing_include_is_reused_on_upgrade() {
        let d = temp_dir("apo-upgrade");
        let config = format!("Include: {LEGACY_FILE}\r\n");
        fs::write(d.join("config.txt"), &config).unwrap();
        include(&d).unwrap();
        assert!(write(&d, "Preamp: -1 dB").unwrap());
        assert_eq!(fs::read_to_string(d.join("config.txt")).unwrap(), config);
        assert_eq!(fs::read_to_string(d.join(LEGACY_FILE)).unwrap(), "Preamp: -1 dB");
        assert!(!d.join(FILE).exists());
        assert!(!others_on_microphone(&d));
    }

    #[test]
    fn include_is_added_once_and_keeps_the_rest() {
        let d = temp_dir("apo");
        fs::write(d.join("config.txt"), "Preamp: -6 dB\r\n").unwrap();
        assert_eq!(write(&d, "x"), Ok(false));
        include(&d).unwrap();
        include(&d).unwrap();
        assert_eq!(write(&d, "x"), Ok(true));
        let c = fs::read_to_string(d.join("config.txt")).unwrap();
        assert!(c.starts_with("Preamp: -6 dB"));
        assert_eq!(c.matches("Include:").count(), 1);
    }
}
