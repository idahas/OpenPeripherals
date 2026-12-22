//! Everything the app remembers.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Centre frequencies of the ten equalizer bands, as the G733 and Cloud III S use them.
pub const FREQS: [f32; 10] = [32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.];
pub const MAX_GAIN: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BandKind {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
    Notch,
}

impl BandKind {
    pub const ALL: [BandKind; 6] =
        [Self::Peak, Self::LowShelf, Self::HighShelf, Self::LowPass, Self::HighPass, Self::Notch];
    pub fn has_gain(self) -> bool {
        matches!(self, Self::Peak | Self::LowShelf | Self::HighShelf)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Peak => "Peak",
            Self::LowShelf => "Low shelf",
            Self::HighShelf => "High shelf",
            Self::LowPass => "Low pass",
            Self::HighPass => "High pass",
            Self::Notch => "Notch",
        }
    }
}

/// Width of a band nobody has changed.
pub const DEFAULT_Q: f32 = 1.41;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    pub on: bool,
    pub kind: BandKind,
    pub freq: f32,
    pub gain: f32,
    pub q: f32,
}

impl Default for Band {
    fn default() -> Self {
        Band { on: true, kind: BandKind::Peak, freq: 1000., gain: 0., q: DEFAULT_Q }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Output {
    Headset,
    #[default]
    System,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqState {
    pub on: bool,
    pub bands: Vec<Band>,
    pub preamp: f32,
    pub auto_preamp: bool,
    pub preset: String,
    pub output: Output,
    /// The bands come from a list of filters and add up as such, even if they look like the ten
    /// of a graphic equalizer.
    pub filters: bool,
}

impl Default for EqState {
    fn default() -> Self {
        EqState::from_gains("Flat", &[0.; 10])
    }
}

impl EqState {
    pub fn from_gains(name: &str, gains: &[f32; 10]) -> Self {
        EqState {
            on: true,
            bands: FREQS.iter().zip(gains).map(|(&freq, &gain)| Band { freq, gain, ..Band::default() }).collect(),
            preamp: 0.,
            auto_preamp: true,
            preset: name.into(),
            output: Output::System,
            filters: false,
        }
    }

    /// Make values from a file or a hand-edited settings file safe to use.
    pub fn sanitize(&mut self) {
        let finite = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.bands.truncate(10);
        while self.bands.len() < 10 {
            self.bands.push(Band { freq: FREQS[self.bands.len()], ..Band::default() });
        }
        for b in &mut self.bands {
            b.freq = finite(b.freq, 1000.).clamp(20., 20000.);
            b.gain = finite(b.gain, 0.).clamp(-MAX_GAIN, MAX_GAIN);
            b.q = finite(b.q, DEFAULT_Q).clamp(0.1, 20.);
        }
        self.preamp = finite(self.preamp, 0.).clamp(-30., 10.);
    }
}

pub const BUILT_IN: [(&str, [f32; 10]); 6] = [
    ("Flat", [0.; 10]),
    ("Bass boost", [7., 6., 4., 2., 0., 0., 0., 0., 0., 0.]),
    ("Footsteps", [-5., -4., -2., 0., 1., 2., 4., 6., 4., 2.]),
    ("Vocals", [-6., -4., -1., 0., 1., 3., 5., 4., 2., 1.]),
    ("V-shape", [6., 5., 2., -1., -3., -3., -1., 2., 5., 6.]),
    ("Soft treble", [1., 1., 1., 0., 0., 0., -1., -4., -6., -7.]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Effect {
    Solid,
    #[default]
    Breathing,
    Cycle,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Light {
    pub color: [u8; 3],
    pub effect: Effect,
    pub brightness: u8,
    pub period_ms: u16,
}

impl Default for Light {
    fn default() -> Self {
        Light { color: [0xff, 0xb0, 0x2e], effect: Effect::Breathing, brightness: 100, period_ms: 4000 }
    }
}

/// Settings of one headset. `None` means "never set here, leave the headset alone".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DeviceSettings {
    pub eq: Option<EqState>,
    pub light: Option<Light>,
    pub sidetone: Option<u8>,
    /// Minutes before the headset turns itself off, 0 = never.
    pub auto_off: Option<u16>,
    /// The correction found for this model.
    pub matched: Option<Matched>,
    /// The profile these settings follow. `None` if they were made for this headset alone, and
    /// then no profile replaces them by itself.
    pub profile: Option<String>,
}

impl DeviceSettings {
    /// Something a profile would replace.
    pub fn tuned(&self) -> bool {
        self.eq.is_some() || self.light.is_some() || self.sidetone.is_some()
    }
}

/// An equalizer made from a measurement of one headset model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Matched {
    pub eq: EqState,
    /// Who measured it.
    pub source: String,
}

/// Name of the preset that holds it.
pub const MATCHED: &str = "For your headset";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VoicePreset {
    #[default]
    Normal,
    Deep,
    Chipmunk,
    Robot,
    Radio,
    Megaphone,
    Echo,
    Cave,
}

impl VoicePreset {
    pub const ALL: [VoicePreset; 8] = [
        Self::Normal,
        Self::Deep,
        Self::Chipmunk,
        Self::Robot,
        Self::Radio,
        Self::Megaphone,
        Self::Echo,
        Self::Cave,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Deep => "Deep",
            Self::Chipmunk => "Chipmunk",
            Self::Robot => "Robot",
            Self::Radio => "Radio",
            Self::Megaphone => "Megaphone",
            Self::Echo => "Echo",
            Self::Cave => "Cave",
        }
    }
    /// Pitch the preset starts from, in semitones.
    pub fn pitch(self) -> i8 {
        match self {
            Self::Deep => -5,
            Self::Chipmunk => 6,
            Self::Robot | Self::Cave => -2,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    pub preset: VoicePreset,
    pub pitch: i8,
    /// Microphone level in percent, 0 to 200.
    pub level: u8,
    /// Hear yourself.
    pub monitor: bool,
    pub denoise: bool,
    /// Start the voice changer together with the app.
    pub autostart: bool,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        VoiceSettings {
            preset: VoicePreset::Normal,
            pitch: 0,
            level: 100,
            monitor: false,
            denoise: true,
            autostart: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub eq: EqState,
    pub light: Option<Light>,
    pub sidetone: Option<u8>,
    pub voice: VoicePreset,
    pub pitch: i8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UserPreset {
    pub name: String,
    pub eq: EqState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub palette: u8,
    pub daylight: bool,
    pub battery_style: u8,
    pub headset_icon: bool,
    pub mouse_icon: bool,
    pub start_with_windows: bool,
    pub reduce_motion: bool,
    pub tray_tip_shown: bool,
    /// The sheet that installs the helpers has been offered.
    pub setup_shown: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { palette: 0, daylight: false, battery_style: 0, headset_icon: true, mouse_icon: true,
            start_with_windows: true, reduce_motion: false, tray_tip_shown: false, setup_shown: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub key: u16,
    pub modifiers: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkeys: BTreeMap<u8, Chord>,
    pub custom_keys: BTreeMap<String, BTreeMap<u8, Chord>>,
    pub button_maps: BTreeMap<String, BTreeMap<u8, u8>>,
    /// No entry means the endpoint follows the original system-wide filters.
    pub endpoint_fx: BTreeMap<String, EndpointFx>,
    pub prefs: Prefs,
    pub voice: VoiceSettings,
    pub profiles: Vec<Profile>,
    pub profile: Option<String>,
    pub presets: Vec<UserPreset>,
    /// Keyed by headset model. "none" holds what is set while no headset is connected.
    pub devices: BTreeMap<String, DeviceSettings>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EndpointFx {
    pub character: VoicePreset,
    pub speaker_trim: [i8; 10],
    /// Keep the trusted correction separate from arbitrary imported filters.
    pub pebble_v3: bool,
    /// Optional listening curve, separate from the measured correction.
    pub pebble_preset: Option<u8>,
    /// Optional Find My Voice output trim, in percent.
    pub voice_level: Option<u8>,
    pub imported: Option<EqState>,
    pub shared: bool,
    pub bypass: bool,
    pub tone: [i8; 3],
    pub pitch: i8,
    pub denoise: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let p = |name: &str, preset: usize, color, effect, sidetone| Profile {
            name: name.into(),
            eq: EqState::from_gains(BUILT_IN[preset].0, &BUILT_IN[preset].1),
            light: Some(Light { color, effect, ..Light::default() }),
            sidetone: Some(sidetone),
            voice: VoicePreset::Normal,
            pitch: 0,
        };
        Settings {
            button_maps: BTreeMap::new(),
            hotkeys: BTreeMap::new(),
            custom_keys: BTreeMap::new(),
            endpoint_fx: BTreeMap::new(),
            prefs: Prefs::default(),
            voice: VoiceSettings::default(),
            profiles: vec![
                p("Gaming", 2, [0xff, 0xb0, 0x2e], Effect::Breathing, 35),
                p("Music", 4, [0xa8, 0x8b, 0xff], Effect::Solid, 0),
                p("Late night", 5, [0xff, 0x4d, 0x4d], Effect::Solid, 20),
            ],
            profile: None,
            presets: vec![],
            devices: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn sanitize(&mut self) {
        for fx in self.endpoint_fx.values_mut() {
            fx.speaker_trim = fx.speaker_trim.map(|v| v.clamp(-12,12));
            fx.voice_level = fx.voice_level.map(|v| v.clamp(60, 150));
            if let Some(eq) = &mut fx.imported { eq.sanitize(); }
            fx.tone = fx.tone.map(|v| v.clamp(-12, 12));
            fx.pitch = fx.pitch.clamp(-12, 12);
        }
        for p in &mut self.profiles {
            p.eq.sanitize();
            p.pitch = p.pitch.clamp(-12, 12);
            p.sidetone = p.sidetone.map(|s| s.min(100));
        }
        self.presets.iter_mut().for_each(|p| p.eq.sanitize());
        for d in self.devices.values_mut() {
            if let Some(eq) = &mut d.eq {
                eq.sanitize();
            }
            if let Some(m) = &mut d.matched {
                m.eq.sanitize();
            }
            d.sidetone = d.sidetone.map(|s| s.min(100));
        }
        self.voice.pitch = self.voice.pitch.clamp(-12, 12);
        self.voice.level = self.voice.level.min(200);
        self.profiles.retain(|p| !p.name.trim().is_empty());
        self.presets.retain(|p| !p.name.trim().is_empty());
    }

    /// Copy a profile onto a headset and the voice changer. Auto power-off, audio devices and
    /// where the equalizer runs are not part of a profile.
    pub fn apply_profile(&mut self, name: &str, device: &str, output: Output) -> bool {
        let Some(p) = self.profiles.iter().find(|p| p.name == name).cloned() else { return false };
        let d = self.devices.entry(device.into()).or_default();
        let output = d.eq.as_ref().map_or(output, |e| e.output);
        d.eq = Some(EqState { output, ..p.eq });
        d.light = p.light.or(d.light);
        d.sidetone = p.sidetone.or(d.sidetone);
        d.profile = Some(name.into());
        self.voice.preset = p.voice;
        self.voice.pitch = p.pitch;
        self.profile = Some(name.into());
        true
    }

    /// No longer keep changes in the chosen profile.
    pub fn leave_profile(&mut self, device: &str) {
        self.profile = None;
        if let Some(d) = self.devices.get_mut(device) {
            d.profile = None;
        }
    }

    /// In settings from before headsets knew their profile: those that are just like the chosen
    /// one follow it. All others were changed since, and keep what they have.
    pub fn link_profile(&mut self) {
        let Some(p) = self.profiles.iter().find(|p| Some(&p.name) == self.profile.as_ref()) else { return };
        for d in self.devices.values_mut().filter(|d| d.profile.is_none()) {
            let eq = d.eq.as_ref().is_some_and(|e| EqState { output: Output::System, ..e.clone() } == p.eq);
            let light = d.light.is_none() || p.light.is_none() || d.light == p.light;
            let sidetone = d.sidetone.is_none() || p.sidetone.is_none() || d.sidetone == p.sidetone;
            if eq && light && sidetone {
                d.profile = self.profile.clone();
            }
        }
    }

    /// Keep what was just changed on a headset in the chosen profile. The rest of the profile
    /// stays, so that a headset without lights does not take them from it.
    pub fn follow(&mut self, before: &DeviceSettings, device: &str) {
        if let Some(d) = self.devices.get_mut(device) {
            d.profile = self.profile.clone();
        }
        let Some(name) = &self.profile else { return };
        let Some(p) = self.profiles.iter_mut().find(|p| p.name == *name) else { return };
        let now = self.devices.get(device).cloned().unwrap_or_default();
        if now.eq != before.eq && let Some(e) = now.eq {
            p.eq = EqState { output: Output::System, ..e };
        }
        if now.light != before.light {
            p.light = now.light.or(p.light);
        }
        if now.sidetone != before.sidetone {
            p.sidetone = now.sidetone.or(p.sidetone);
        }
        (p.voice, p.pitch) = (self.voice.preset, self.voice.pitch);
    }

    /// The current state as a profile.
    pub fn snapshot(&self, name: &str, device: &str) -> Profile {
        let d = self.devices.get(device).cloned().unwrap_or_default();
        Profile {
            name: name.into(),
            eq: EqState { output: Output::System, ..d.eq.unwrap_or_default() },
            light: d.light,
            sidetone: d.sidetone,
            voice: self.voice.preset,
            pitch: self.voice.pitch,
        }
    }

    /// Add a profile, or replace the one with the same name.
    pub fn put_profile(&mut self, p: Profile) {
        match self.profiles.iter_mut().find(|x| x.name == p.name) {
            Some(x) => *x = p,
            None => self.profiles.push(p),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_follow_only_if_unchanged() {
        let mut s = Settings::default();
        for d in ["same", "changed"] {
            s.apply_profile("Gaming", d, Output::Headset);
            s.devices.get_mut(d).unwrap().profile = None;
        }
        s.devices.get_mut("changed").unwrap().sidetone = Some(99);
        s.link_profile();
        assert_eq!(s.devices["same"].profile.as_deref(), Some("Gaming"));
        assert_eq!(s.devices["changed"].profile, None);
    }

    #[test]
    fn the_chosen_profile_keeps_changes() {
        let mut s = Settings::default();
        let first = s.profiles.clone();
        // Without a profile nothing is kept anywhere.
        s.devices.entry("a".into()).or_default().sidetone = Some(70);
        s.follow(&DeviceSettings::default(), "a");
        assert_eq!(s.profiles, first);

        s.apply_profile("Gaming", "a", Output::Headset);
        let before = s.devices["a"].clone();
        let d = s.devices.get_mut("a").unwrap();
        d.eq.as_mut().unwrap().bands[0].gain = 5.;
        d.sidetone = Some(55);
        s.voice.pitch = -3;
        s.follow(&before, "a");
        let p = &s.profiles[0];
        assert_eq!((p.eq.bands[0].gain, p.eq.output, p.sidetone, p.pitch), (5., Output::System, Some(55), -3));
        assert_eq!(p.light, first[0].light);
        assert_eq!(s.profiles[1..], first[1..]);

        // Once left, it stays as it is.
        let mut left = s.clone();
        left.leave_profile("a");
        let before = left.devices["a"].clone();
        left.devices.get_mut("a").unwrap().sidetone = Some(1);
        left.follow(&before, "a");
        assert_eq!((&left.profiles, &left.devices["a"].profile), (&s.profiles, &None));

        // Another headset gets it as it is now.
        s.apply_profile("Gaming", "b", Output::System);
        assert_eq!(s.devices["b"].eq.as_ref().unwrap().bands[0].gain, 5.);
    }

    #[test]
    fn profile_changes_only_its_own_settings() {
        let mut s = Settings::default();
        s.devices.insert(
            "g733".into(),
            DeviceSettings {
                eq: Some(EqState { output: Output::Headset, ..EqState::default() }),
                auto_off: Some(30),
                ..Default::default()
            },
        );
        s.voice.monitor = true;
        assert!(s.apply_profile("Music", "g733", Output::System));
        let d = &s.devices["g733"];
        let eq = d.eq.as_ref().unwrap();
        assert_eq!((eq.preset.as_str(), eq.output), ("V-shape", Output::Headset));
        assert_eq!((d.auto_off, d.sidetone), (Some(30), Some(0)));
        assert!(s.voice.monitor);
        assert!(!s.apply_profile("missing", "g733", Output::System));
    }

    #[test]
    fn snapshot_of_an_applied_profile_is_that_profile() {
        let mut s = Settings::default();
        s.apply_profile("Gaming", "g733", Output::Headset);
        assert_eq!(s.snapshot("Gaming", "g733"), s.profiles[0]);
    }

    #[test]
    fn sanitize_repairs_bad_numbers() {
        let mut e = EqState {
            bands: vec![Band { freq: f32::NAN, gain: 99., q: 0., ..Band::default() }],
            ..EqState::default()
        };
        e.sanitize();
        assert_eq!(e.bands.len(), 10);
        assert_eq!((e.bands[0].freq, e.bands[0].gain, e.bands[0].q), (1000., 12., 0.1));
    }
}
