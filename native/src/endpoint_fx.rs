//! Generate mutually exclusive Equalizer APO branches, leaving shared settings
//! as the fallback for endpoints that have never been customized.
use crate::{
    apo,
    model::{Band, BandKind, EndpointFx, EqState, VoiceSettings},
};
use std::collections::BTreeMap;

pub fn is_pebble(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "pebble v3" | "creative pebble v3"
    )
}

// Community REW measurement, June 2021. Reconstruct from constants after every
// load so the 11.397 kHz cut survives without relaxing the general ±12 dB limit.
// https://gall.dcinside.com/mgallery/board/view/?id=speakers&no=181872
fn pebble() -> EqState {
    let bands = [
        (1787., -6.2, 3.528),
        (2122., -5.2, 4.856),
        (2620., -4.2, 5.),
        (3633., -6.9, 1.508),
        (6456., -5.2, 2.339),
        (7715., -1.1, 4.964),
        (11397., -17., 3.149),
        (13608., -6., 4.598),
        (15115., -1.4, 4.944),
    ]
    .into_iter()
    .map(|(freq, gain, q)| Band {
        freq,
        gain,
        q,
        ..Band::default()
    })
    .collect();
    EqState {
        bands,
        ..EqState::default()
    }
}

pub const PEBBLE_NAMES: [&str; 6] = [
    "Balanced",
    "Music",
    "Dialogue",
    "Gaming",
    "Footsteps",
    "Late night",
];

pub fn pebble_preset(index: i32) -> Option<EndpointFx> {
    PEBBLE_NAMES.get(index as usize)?;
    Some(EndpointFx {
        pebble_preset: Some(index as u8),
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
        preset: PEBBLE_NAMES[index as usize].into(),
        ..EqState::default()
    })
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
    let tone = match (mic, index) {
        (false, 0) => [-3, 3, 1],
        (false, 1) => [2, 0, 1],
        (false, 2) => [-4, 1, -2],
        (true, 0) => [-3, 2, 1],
        (true, 1) => [1, 1, -1],
        (true, 2) => [0, 0, 0],
        _ => return None,
    };
    Some(EndpointFx {
        tone,
        denoise: mic && index == 0,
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
            serde_json::from_str(text).map_err(|_| "Choose an OpenPeripherals preset file.")?;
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
        fx.pebble_v3 = false;
        fx.pebble_preset = None;
        fx.imported = None;
    } else if let Some(i) = fx.pebble_preset
        && (i as usize >= PEBBLE_NAMES.len() || fx.pebble_v3 || fx.imported.is_some())
    {
        return Err("Invalid Pebble V3 preset.".into());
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
    if fx.pebble_v3 {
        return pebble();
    }
    if let Some(eq) = &fx.imported {
        return eq.clone();
    }
    if let Some(eq) = fx.pebble_preset.and_then(|i| listening_curve(i, fx.tone)) {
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

pub fn config(
    settings: &BTreeMap<String, EndpointFx>,
    shared_eq: &str,
    shared_voice: Option<&VoiceSettings>,
    mic_plugin: Option<apo::Plugin>,
) -> String {
    let plugin = mic_plugin.unwrap_or_default();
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
            if fx.bypass && capture && plugin.board {
                // No effects, but the soundboard still comes through.
                text += &apo::for_microphones(&plain, plugin);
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
                text += &apo::for_microphones(&VoiceSettings {
                    preset: fx.character,
                    pitch: fx.pitch.clamp(-12, 12),
                    level: fx.voice_level.unwrap_or(100).clamp(60, 150),
                    denoise: fx.denoise,
                    ..VoiceSettings::default()
                }, plugin);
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
            text += &apo::for_microphones(v, plugin);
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
    #[test]
    fn flat_removes_all_eq_layers_without_touching_voice(){
        let mut fx=EndpointFx{shared:true,bypass:true,tone:[3;3],pebble_v3:true,pebble_preset:Some(1),speaker_trim:[4;10],imported:Some(EqState::default()),pitch:4,denoise:true,..Default::default()};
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
    fn pebble_listening_curves_have_headroom_and_survive_export() {
        use crate::eq::{preamp, response};
        for i in 0..6 {
            let fx = pebble_preset(i).unwrap();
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
        assert!(pebble_preset(6).is_none());
    }

    #[test]
    fn a_device_with_its_own_effects_does_not_get_the_shared_ones() {
        let voice = VoiceSettings { preset: crate::model::VoicePreset::Robot, ..Default::default() };
        for id in [MIC, OUT] {
            for (shared, bypass) in [(false, false), (false, true), (true, false)] {
                let all = BTreeMap::from([(id.to_string(), EndpointFx { shared, bypass, ..Default::default() })]);
                assert_eq!(overrides(&all, id), !shared);
                // What is said must be what is written.
                let text = config(&all, "SHARED\r\n", Some(&voice), Some(apo::Plugin::default()));
                let own = guid(id, id == MIC).unwrap();
                assert_eq!(text.contains(&own), overrides(&all, id));
            }
        }
        assert!(!overrides(&BTreeMap::new(), MIC));
    }

    #[test]
    fn pebble_preserves_all_nine_cuts() {
        assert!(is_pebble("Creative Pebble V3"));
        assert!(!is_pebble("Creative Pebble V3 Pro"));
        let fx = EndpointFx {
            pebble_v3: true,
            ..Default::default()
        };
        let restored = import(false, &export(false, fx).unwrap(), false).unwrap();
        let text = speaker(&restored);
        assert_eq!(text.matches("Filter: ON PK").count(), 9);
        assert!(text.contains("11397 Hz Gain -17.0 dB Q 3.149"));
        assert!(text.contains("15115 Hz Gain -1.4 dB Q 4.944"));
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
        let mut speaker_fx = pebble_preset(4).unwrap();
        let original = speaker(&speaker_fx);
        speaker_fx.speaker_trim[5] = 3;
        let mic = EndpointFx {
            character: crate::model::VoicePreset::Robot,
            pitch: -2,
            ..Default::default()
        };
        let mic = import(true, &export(true, mic).unwrap(), false).unwrap();
        let settings = BTreeMap::from([(OUT.into(), speaker_fx), (MIC.into(), mic)]);
        let text = config(&settings, "", None, Some(apo::Plugin::default()));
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
            Some(apo::Plugin::default()),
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
