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
    if mic {
        fx.pebble_v3 = false;
        fx.imported = None;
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

fn speaker(fx: &EndpointFx) -> String {
    if fx.pebble_v3 {
        return apo::to_text(&pebble());
    }
    if let Some(eq) = &fx.imported {
        return apo::to_text(eq);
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
    apo::to_text(&EqState::from_gains("Speakers", &gains))
}

pub fn config(
    settings: &BTreeMap<String, EndpointFx>,
    shared_eq: &str,
    shared_voice: Option<&VoiceSettings>,
    mic_plugin: bool,
) -> String {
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
            if fx.bypass || (capture && !mic_plugin) {
                text += "# Bypass this endpoint\r\n";
            } else if capture {
                if fx.tone != [0; 3] {
                    text += "If: stage == \"capture\"\r\n";
                    text += &if fx.voice_level.is_some() {
                        apo::to_text(&voice_eq(fx.tone))
                    } else {
                        speaker(fx)
                    };
                    text += "EndIf:\r\n";
                }
                text += &apo::for_microphones(&VoiceSettings {
                    pitch: fx.pitch.clamp(-12, 12),
                    level: fx.voice_level.unwrap_or(100).clamp(60, 150),
                    denoise: fx.denoise,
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
            text += &apo::for_microphones(v);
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
    const MIC: &str = "{0.0.1.00000000}.{A1234567-0000-0000-0000-000000000001}";
    const OUT: &str = "{0.0.0.00000000}.{B1234567-0000-0000-0000-000000000002}";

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
            true,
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
        let text = config(&profiles, "flat\r\n", None, false);
        assert!(text.contains("Bypass") && text.contains("flat"));
        assert!(
            !text.contains("VSTPlugin")
                && !text.contains("GraphicEQ")
                && !text.contains("Include:")
        );
    }
}
