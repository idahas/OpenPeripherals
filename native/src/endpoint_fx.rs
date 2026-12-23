//! Generate mutually exclusive Equalizer APO branches, leaving shared settings
//! as the fallback for endpoints that have never been customized.
use crate::{
    apo,
    model::{Band, BandKind, EndpointFx, EqState, FREQS, MicTools, VoiceSettings},
};
use std::collections::BTreeMap;

pub const SPEAKER_NAMES: [&str; 6] = [
    "Balanced",
    "Music",
    "Dialogue",
    "Gaming",
    "Footsteps",
    "Late night",
];

pub fn speaker_preset(index: i32) -> Option<EndpointFx> {
    SPEAKER_NAMES.get(index as usize)?;
    Some(EndpointFx {
        listening_preset: Some(index as u8),
        ..Default::default()
    })
}

// Original near-field voicings. Avoid sub-bass boosts on these small drivers.
// Each column is a broad peak in Hz. Tone sliders trim the curve before auto preamp.
fn listening_curve(index: u8, tone: [i8; 3]) -> Option<EqState> {
    let gains = match index {
        //       175   350   950  1950  3550  6500  11300
        0 => [0.0, -0.5, 0.0, -1.0, -1.7, -0.6, -2.0],
        1 => [1.6, -0.6, 0.0, -0.8, -1.8, 0.0, -1.5],
        2 => [-1.8, -1.0, 0.8, 1.2, -0.5, -1.0, -2.2],
        3 => [0.6, -1.3, 0.3, 1.1, -0.7, 0.4, -1.8],
        4 => [-3.4, -1.8, 0.6, 2.0, 0.8, 0.4, -1.8],
        5 => [-2.6, -0.5, 0.7, 0.0, -1.8, -1.5, -2.4],
        _ => return None,
    };
    let bands = [175., 350., 950., 1950., 3550., 6500., 11300.]
        .into_iter()
        .zip(gains)
        .zip([1.1, 1., 1., 1.25, 1.35, 1.6, 2.])
        .chain([
            ((180., tone[0] as f32), 0.9),
            ((1300., tone[1] as f32), 0.8),
            ((7500., tone[2] as f32), 0.8),
        ])
        .map(|((freq, gain), q)| Band {
            freq,
            gain,
            q,
            ..Band::default()
        })
        .collect();
    Some(EqState {
        bands,
        preset: SPEAKER_NAMES[index as usize].into(),
        ..EqState::default()
    })
}

/// The listening curves as presets for the equalizer of the default output, on its ten points.
pub fn speaker_curves() -> impl Iterator<Item = EqState> {
    (0..SPEAKER_NAMES.len() as u8).filter_map(|i| listening_curve(i, [0; 3])).map(|e| on_ten(&e))
}

fn on_ten(e: &EqState) -> EqState {
    let gains = FREQS.map(|f| (crate::eq::response(e, f) * 2.).round() / 2. + 0.);
    EqState { on: e.on, ..EqState::from_gains(&e.preset, &gains) }
}

/// An equalizer that took over a listening curve filter by filter, with points that lie on top of
/// each other. It gets the usual ten.
pub fn tidy(e: &mut EqState) {
    const OWN: [f32; 10] = [175., 350., 950., 1950., 3550., 6500., 11300., 180., 1300., 7500.];
    if e.bands.len() != 10 || e.bands.iter().zip(OWN).any(|(b, f)| b.freq != f) {
        return;
    }
    if let Some(name) = e.preset.strip_prefix("Pebble ") {
        e.preset = SPEAKER_NAMES.iter().find(|n| n.eq_ignore_ascii_case(name)).map_or("Custom", |n| n).into();
    }
    *e = EqState { output: e.output, ..on_ten(e) };
}

pub fn tidy_all(s: &mut crate::model::Settings) {
    let d = &mut s.desk;
    let scenes = d.scenes.iter_mut().chain(d.before.as_deref_mut()).chain(d.home.as_deref_mut());
    let sounds = scenes.filter_map(|x| x.sound.as_mut()).chain(&mut s.profiles).map(|p| &mut p.eq);
    sounds.chain(s.devices.values_mut().filter_map(|x| x.eq.as_mut())).chain(s.presets.iter_mut().map(|p| &mut p.eq)).for_each(tidy);
}

/// What a device plays with its own settings, as one curve for the shared equalizer.
pub fn as_shared(fx: &EndpointFx) -> EqState {
    let base = speaker_eq(fx);
    let on = !fx.bypass;
    if fx.speaker_trim == [0; 10] && fx.imported.is_some() {
        return EqState { on, preset: "Imported".into(), ..base };
    }
    if fx.speaker_trim == [0; 10] && fx.listening_preset.is_some() && fx.tone == [0; 3] {
        return EqState { on, ..on_ten(&base) };
    }
    let trim = trim_eq(fx.speaker_trim);
    let gains = FREQS.map(|f| ((crate::eq::response(&base, f) + crate::eq::response(&trim, f)) * 2.).round() / 2.);
    EqState { on, ..EqState::from_gains(if gains == [0.; 10] { "Flat" } else { "Custom" }, &gains) }
}

/// Use the same three biquads for local audition and microphone processing.
pub fn voice_eq(tone: [i8; 3]) -> EqState {
    let bands = [
        (BandKind::LowShelf, 180.),
        (BandKind::Peak, 1800.),
        (BandKind::HighShelf, 5500.),
    ]
    .into_iter()
    .zip(tone)
    .map(|((kind, freq), gain)| Band {
        freq,
        kind,
        gain: gain as f32,
        q: 0.71,
        ..Band::default()
    })
    .collect();
    EqState {
        bands,
        ..EqState::default()
    }
}

/// Starting points, not measurements. Keep Windows volume and mute out of presets.
pub fn preset(mic: bool, index: i32) -> Option<EndpointFx> {
    if !mic {
        return speaker_preset(index);
    }
    let tone = match index {
        0 => [-3, 2, 1],
        1 => [1, 1, -1],
        2 => [0, 0, 0],
        _ => return None,
    };
    Some(EndpointFx {
        tone,
        denoise: index == 0,
        ..Default::default()
    })
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Preset {
    version: u8,
    microphone: bool,
    effects: EndpointFx,
}

pub fn export(microphone: bool, effects: EndpointFx) -> Result<String, String> {
    serde_json::to_string_pretty(&Preset {
        version: 1,
        microphone,
        effects,
    })
    .map_err(|e| e.to_string())
}

pub fn import(mic: bool, text: &str, apo_text: bool) -> Result<EndpointFx, String> {
    let mut fx = if apo_text && !mic {
        let eq = apo::parse(text).ok_or("No supported EQ filters found.")?;
        EndpointFx {
            imported: Some(eq),
            ..Default::default()
        }
    } else {
        let p: Preset =
            serde_json::from_str(text).map_err(|_| "Choose an Perimate preset file.")?;
        if p.version != 1 || p.microphone != mic {
            return Err("This preset doesn’t match this device type or version.".into());
        }
        p.effects
    };
    fx.shared = false;
    fx.bypass = false;
    fx.voice_level = fx.voice_level.map(|v| v.clamp(60, 150));
    fx.tone = fx.tone.map(|v| v.clamp(-12, 12));
    fx.pitch = fx.pitch.clamp(-12, 12);
    fx.speaker_trim = fx.speaker_trim.map(|v| v.clamp(-12, 12));
    if mic {
        fx.listening_preset = None;
        fx.imported = None;
    } else if let Some(i) = fx.listening_preset
        && (i as usize >= SPEAKER_NAMES.len() || fx.imported.is_some())
    {
        return Err("Invalid listening preset.".into());
    }
    if let Some(eq) = &mut fx.imported {
        eq.sanitize();
        eq.on = true;
        eq.auto_preamp = true;
    }
    Ok(fx)
}

fn guid(id: &str, capture: bool) -> Option<String> {
    let prefix = if capture {
        "{0.0.1.00000000}.{"
    } else {
        "{0.0.0.00000000}.{"
    };
    let raw = id.strip_prefix(prefix)?.strip_suffix('}')?;
    // Only canonical GUIDs from settings may enter an APO expression.
    (raw.len() == 36
        && raw.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        }))
    .then(|| raw.to_ascii_lowercase())
}

pub fn speaker_eq(fx: &EndpointFx) -> EqState {
    if let Some(eq) = &fx.imported {
        return eq.clone();
    }
    if let Some(eq) = fx.listening_preset.and_then(|i| listening_curve(i, fx.tone)) {
        return eq;
    }
    let [bass, mid, treble] = fx.tone.map(|v| v.clamp(-12, 12) as f32);
    let gains = [
        bass,
        bass,
        bass,
        (bass + mid) / 2.,
        mid,
        mid,
        mid,
        (treble + mid) / 2.,
        treble,
        treble,
    ];
    EqState::from_gains("Speakers", &gains)
}

pub fn trim_eq(trim: [i8; 10]) -> EqState {
    EqState::from_gains("Speaker trim", &trim.map(|v| v.clamp(-12, 12) as f32))
}

fn speaker(fx: &EndpointFx) -> String {
    let mut text = apo::to_text(&speaker_eq(fx));
    if fx.speaker_trim != [0; 10] {
        text += &apo::to_text(&trim_eq(fx.speaker_trim));
    }
    text
}

/// Whether a device has effects of its own, Off included. It then gets those in place of the
/// shared equalizer or voice.
pub fn overrides(settings: &BTreeMap<String, EndpointFx>, id: &str) -> bool {
    settings.get(id).is_some_and(|fx| !fx.shared) && (guid(id, false).is_some() || guid(id, true).is_some())
}

/// Lines for this output alone.
pub fn only_for(id: &str, text: &str) -> String {
    match guid(id, false).filter(|_| !text.is_empty()) {
        Some(g) => format!("If: sizeof(regexSearch(\"{g}\", tolower(deviceGuid))) > 0\r\n{text}EndIf:\r\n"),
        None => String::new(),
    }
}

pub fn config(
    settings: &BTreeMap<String, EndpointFx>,
    shared_eq: &str,
    shared_voice: Option<&VoiceSettings>,
    mic_plugin: Option<apo::Plugin>,
) -> String {
    let through = |v: &VoiceSettings| mic_plugin.map_or_else(|| "# The add-on is not installed\r\n".into(), |p| apo::for_microphones(v, p));
    let board = mic_plugin.is_some_and(|p| p.board);
    let plain = VoiceSettings { denoise: false, ..VoiceSettings::default() };
    let mut text = String::new();
    for capture in [false, true] {
        let mut branched = false;
        for (id, fx) in settings {
            if fx.shared {
                continue;
            }
            let Some(guid) = guid(id, capture) else {
                continue;
            };
            let keyword = if branched { "ElseIf" } else { "If" };
            branched = true;
            text +=
                &format!("{keyword}: sizeof(regexSearch(\"{guid}\", tolower(deviceGuid))) > 0\r\n");
            if fx.bypass && capture && board {
                // No effects, but the soundboard still comes through.
                text += &through(&plain);
            } else if fx.bypass || (capture && mic_plugin.is_none()) {
                text += "# Bypass this endpoint\r\n";
            } else if capture {
                if fx.tone != [0; 3] {
                    text += "If: stage == \"capture\"\r\n";
                    text += &if fx.voice_level.is_some() {
                        apo::to_text(&voice_eq(fx.tone))
                    } else {
                        apo::to_text(&speaker_eq(fx))
                    };
                    text += "EndIf:\r\n";
                }
                text += &through(&VoiceSettings {
                    preset: fx.character,
                    pitch: fx.pitch.clamp(-12, 12),
                    level: fx.voice_level.unwrap_or(100).clamp(60, 150),
                    denoise: fx.denoise,
                    // It has a tone of its own.
                    tools: shared_voice.map(|v| MicTools { tone: [0; 3], ..v.tools }).unwrap_or_default(),
                    ..VoiceSettings::default()
                });
            } else {
                text += &apo::for_playback(&speaker(fx));
            }
        }
        if branched {
            text += "Else:\r\n";
        }
        if !capture {
            text += &apo::for_playback(shared_eq);
        } else if let Some(v) = shared_voice {
            text += &through(v);
        } else if branched {
            text += "# No shared microphone effect\r\n";
        }
        if branched {
            text += "EndIf:\r\n";
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    const PLUGIN: apo::Plugin = apo::Plugin { file: apo::ADDON, able: false, board: false };
    #[test]
    fn flat_removes_all_eq_layers_without_touching_voice(){
        let mut fx=EndpointFx{shared:true,bypass:true,tone:[3;3],listening_preset:Some(1),speaker_trim:[4;10],imported:Some(EqState::default()),pitch:4,denoise:true,..Default::default()};
        fx.flat();
        assert!(fx.is_flat());
        assert_eq!(speaker_eq(&fx).preamp,0.);
        assert!(speaker_eq(&fx).bands.iter().all(|b|b.gain==0.));
        assert!(fx.denoise);
        assert_eq!(fx.pitch,4);
    }
    const MIC: &str = "{0.0.1.00000000}.{A1234567-0000-0000-0000-000000000001}";
    const OUT: &str = "{0.0.0.00000000}.{B1234567-0000-0000-0000-000000000002}";

    #[test]
    fn listening_curves_have_headroom_and_survive_export() {
        use crate::eq::{preamp, response};
        for i in 0..6 {
            let fx = speaker_preset(i).unwrap();
            let eq = listening_curve(i as u8, fx.tone).unwrap();
            let restored = import(false, &export(false, fx.clone()).unwrap(), false).unwrap();
            assert_eq!(restored, fx);
            assert_eq!(speaker(&restored), apo::to_text(&eq));
            let headroom = preamp(&eq);
            for step in 0..=500 {
                let hz = 20. * 1000_f32.powf(step as f32 / 500.);
                assert!(response(&eq, hz) + headroom < 0.1);
            }
            assert!(response(&eq, 60.) < 0.3);
            assert!(response(&eq, 11300.) < -1.);
        }
        let fps = listening_curve(4, [0; 3]).unwrap();
        assert!(response(&fps, 1950.) - response(&fps, 175.) > 5.);
        assert!(speaker_preset(6).is_none());
    }

    #[test]
    fn a_device_with_its_own_effects_does_not_get_the_shared_ones() {
        let voice = VoiceSettings { preset: crate::model::VoicePreset::Robot, ..Default::default() };
        for id in [MIC, OUT] {
            for (shared, bypass) in [(false, false), (false, true), (true, false)] {
                let all = BTreeMap::from([(id.to_string(), EndpointFx { shared, bypass, ..Default::default() })]);
                assert_eq!(overrides(&all, id), !shared);
                // What is said must be what is written.
                let text = config(&all, "SHARED\r\n", Some(&voice), Some(PLUGIN));
                let own = guid(id, id == MIC).unwrap();
                assert_eq!(text.contains(&own), overrides(&all, id));
            }
        }
        assert!(!overrides(&BTreeMap::new(), MIC));
    }

    #[test]
    fn settings_with_the_former_measured_curve_still_load() {
        let old: EndpointFx = serde_json::from_str(r#"{"pebble_v3":true}"#).unwrap();
        assert!(old.is_flat());
    }

    #[test]
    fn own_settings_move_to_the_shared_equalizer() {
        let fx = speaker_preset(0).unwrap();
        let e = as_shared(&fx);
        assert_eq!(e.preset, "Balanced");
        assert_eq!(speaker_curves().next().unwrap().bands, e.bands);
        // One point for each of the usual places. Only the narrow dip near 11 kHz comes out flatter.
        for (i, e) in speaker_curves().enumerate() {
            assert!(crate::eq::is_graphic(&e) && e.bands.iter().zip(FREQS).all(|(b, f)| b.freq == f));
            let own = listening_curve(i as u8, [0; 3]).unwrap();
            for step in 0..=60 {
                let f = 60. * 200f32.powf(step as f32 / 60.);
                let off = crate::eq::response(&e, f) - crate::eq::response(&own, f);
                assert!(off.abs() < 1.8, "{} {f} {off}", e.preset);
            }
        }
        // What an earlier version left behind is put in order.
        let mut old = EqState { preset: "Pebble late night".into(), ..listening_curve(5, [0; 3]).unwrap() };
        tidy(&mut old);
        assert_eq!(old, speaker_curves().last().unwrap());
        let mut other = EqState::default();
        tidy(&mut other);
        assert_eq!(other, EqState::default());
        assert_eq!(as_shared(&EndpointFx::default()).preset, "Flat");
        assert!(!as_shared(&EndpointFx { bypass: true, ..fx.clone() }).on);
        let mut trimmed = fx;
        trimmed.speaker_trim[5] = 4;
        let gain = as_shared(&trimmed).bands[5].gain;
        assert!((3. ..5.5).contains(&gain), "{gain}");
    }

    #[test]
    fn presets_keep_device_types_separate() {
        let fx = preset(true, 0).unwrap();
        let json = export(true, fx.clone()).unwrap();
        assert_eq!(import(true, &json, false).unwrap(), fx);
        assert!(import(false, &json, false).is_err());
        assert!(import(true, "Include: file", true).is_err());
        let eq = import(
            false,
            "Include: other.txt\nFilter 1: ON PK Fc 250 Hz Gain 4 dB Q 1",
            true,
        )
        .unwrap();
        assert!(speaker(&eq).contains("250 Hz"));
        assert!(!speaker(&eq).contains("Include:"));
    }

    #[test]
    fn speaker_edits_preserve_the_base_and_mic_character_is_local() {
        let mut speaker_fx = speaker_preset(4).unwrap();
        let original = speaker(&speaker_fx);
        speaker_fx.speaker_trim[5] = 3;
        let mic = EndpointFx {
            character: crate::model::VoicePreset::Robot,
            pitch: -2,
            ..Default::default()
        };
        let mic = import(true, &export(true, mic).unwrap(), false).unwrap();
        let settings = BTreeMap::from([(OUT.into(), speaker_fx), (MIC.into(), mic)]);
        let text = config(&settings, "", None, Some(PLUGIN));
        assert!(text.contains(&original));
        assert!(text.contains("1000 3.0"));
        assert!(text.contains("Preset 3 Pitch -2"));
        assert_eq!(text.matches("VSTPlugin:").count(), 1);
        assert!(!config(&settings, "", None, None).contains("VSTPlugin:"));
    }

    #[test]
    fn separate_curves_and_voice() {
        let mut profiles = BTreeMap::new();
        profiles.insert(
            OUT.into(),
            EndpointFx {
                tone: [6, 0, -4],
                ..Default::default()
            },
        );
        profiles.insert(
            MIC.into(),
            EndpointFx {
                pitch: -2,
                denoise: true,
                ..Default::default()
            },
        );
        let config = config(
            &profiles,
            "shared\r\n",
            Some(&VoiceSettings::default()),
            Some(PLUGIN),
        );
        let (speaker, rest) = config.split_once("Else:\r\n").unwrap();
        assert!(
            speaker.contains("b1234567")
                && speaker.contains("32 6.0")
                && speaker.contains("16000 -4.0")
        );
        assert!(!speaker.contains("shared") && !speaker.contains("VSTPlugin"));
        let (mic, fallback) = rest.split_once("Else:\r\n").unwrap();
        assert!(
            mic.contains("shared")
                && mic.contains("a1234567")
                && mic.contains("Pitch -2 Level 100 Denoise 1")
        );
        assert!(fallback.contains("Pitch 0"));
        assert_eq!(config.matches("EndIf:").count(), 6);
    }

    #[test]
    fn bypass_invalid_ids_and_shutdown() {
        let mut profiles = BTreeMap::new();
        profiles.insert(
            OUT.into(),
            EndpointFx {
                bypass: true,
                ..Default::default()
            },
        );
        profiles.insert(MIC.into(), EndpointFx::default());
        profiles.insert("bad\r\nInclude: external.txt".into(), EndpointFx::default());
        let text = config(&profiles, "flat\r\n", None, None);
        assert!(text.contains("Bypass") && text.contains("flat"));
        assert!(
            !text.contains("VSTPlugin")
                && !text.contains("GraphicEQ")
                && !text.contains("Include:")
        );
    }
}
