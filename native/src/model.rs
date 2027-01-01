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

/// The colour of the desk that stands for all of them. A light that is black is just off.
pub const RAINBOW: [u8; 3] = [0; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Light {
    pub color: [u8; 3],
    pub effect: Effect,
    pub brightness: u8,
    pub period_ms: u16,
}

impl Light {
    pub const DARK: Light = Light { color: [0; 3], effect: Effect::Off, brightness: 0, period_ms: 4000 };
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

/// What a voice of one's own is mixed from, each 0 to 100. The names are also the add-on's.
pub const PARTS: [&str; 10] = ["Robot", "Radio", "Grit", "Wobble", "Echo", "Cave", "Warmth", "Clarity", "Gate", "Even"];
pub type Parts = [u8; PARTS.len()];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CustomVoice {
    pub name: String,
    pub pitch: i8,
    pub parts: Parts,
}

impl CustomVoice {
    fn sanitize(&mut self) {
        self.pitch = self.pitch.clamp(-12, 12);
        self.parts = self.parts.map(|p| p.min(100));
    }
}

/// A sound of the soundboard. The file is the app's own copy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Clip {
    pub name: String,
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub clips: Vec<Clip>,
    /// Others hear it through the microphone.
    pub mic: bool,
    /// The user hears it.
    pub ear: bool,
    /// Also for programs that take the microphone raw, past the effects of Windows.
    pub raw: bool,
    pub volume: u8,
}

impl Default for Board {
    fn default() -> Self {
        Board { clips: vec![], mic: false, ear: true, raw: true, volume: 70 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    /// Takes the place of the preset's effect.
    pub custom: Option<CustomVoice>,
    pub preset: VoicePreset,
    pub pitch: i8,
    /// Microphone level in percent, 0 to 200.
    pub level: u8,
    /// Hear yourself.
    pub monitor: bool,
    pub denoise: bool,
    /// Start the voice changer together with the app.
    pub autostart: bool,
    pub tools: MicTools,
}

/// What makes a microphone sound better, with or without another voice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MicTools {
    /// Evens out loud and quiet, 0 to 100.
    pub compress: u8,
    /// Softens a sharp S, 0 to 100.
    pub deess: u8,
    /// Low, middle and high, in dB.
    pub tone: [i8; 3],
    /// Silence while nobody talks: the higher, the louder one has to be. 0 to 100.
    pub gate: u8,
}

/// Where the gate is among the parts of a voice. The add-on knows it by that name.
const GATE: usize = 8;

impl VoiceSettings {
    /// What the add-on mixes in. A gate for the microphone works in every voice.
    pub fn parts(&self) -> Parts {
        let mut parts = self.custom.as_ref().map(|c| c.parts).unwrap_or_default();
        parts[GATE] = parts[GATE].max(self.tools.gate);
        parts
    }
}

impl MicTools {
    /// These need the newest voice add-on, the tone and the gate do not.
    pub fn dynamic(&self) -> bool {
        self.compress > 0 || self.deess > 0
    }
    pub fn sanitize(&mut self) {
        (self.compress, self.deess, self.gate) = (self.compress.min(100), self.deess.min(100), self.gate.min(100));
        self.tone = self.tone.map(|t| t.clamp(-12, 12));
    }
}

impl Default for VoiceSettings {
    fn default() -> Self {
        VoiceSettings {
            custom: None,
            preset: VoicePreset::Normal,
            pitch: 0,
            level: 100,
            monitor: false,
            denoise: true,
            autostart: false,
            tools: MicTools::default(),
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
    pub custom: Option<CustomVoice>,
    pub pitch: i8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UserPreset {
    pub name: String,
    pub eq: EqState,
}

/// The whole desk at one moment. `None` means "leave that as it is".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DeskScene {
    pub name: String,
    /// Equalizer, headset light, sidetone and voice.
    pub sound: Option<Profile>,
    /// The profile those followed, if they did.
    pub profile: Option<String>,
    pub voice_on: Option<bool>,
    pub output: Option<DeskDevice>,
    pub input: Option<DeskDevice>,
    /// DPI and polling rate by mouse.
    pub mice: BTreeMap<String, (u16, u16)>,
    pub light: Option<Paint>,
    pub look: Option<Look>,
}

/// The colours of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub palette: u8,
    pub daylight: bool,
    pub daylight_auto: bool,
    pub accent: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paint {
    /// Every device keeps its own light.
    Own,
    /// One colour for every light.
    Color([u8; 3]),
}

/// A sound device, by the id Windows gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DeskDevice {
    pub id: String,
    pub name: String,
    pub volume: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum When {
    /// File name in small letters.
    App(String),
    /// Minutes since midnight.
    Time { from: u16, to: u16 },
    Headset(bool),
    Battery(u8),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: u32,
    pub on: bool,
    pub when: When,
    pub scene: String,
    /// Put everything back when it no longer holds.
    pub back: bool,
}

/// When the lights go dark by themselves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightRest {
    /// After so many minutes without a touch. 0: never.
    pub away: u16,
    /// While the PC is locked.
    pub locked: bool,
    /// Every day between two times, in minutes since midnight.
    pub night: bool,
    pub from: u16,
    pub to: u16,
    /// The keyboard as well, which stores every change.
    pub keyboard: bool,
}

impl Default for LightRest {
    fn default() -> Self {
        LightRest { away: 0, locked: false, night: false, from: 23 * 60, to: 7 * 60, keyboard: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desk {
    pub scenes: Vec<DeskScene>,
    /// The scene chosen last, until something else is.
    pub scene: Option<String>,
    pub autopilot: bool,
    pub rules: Vec<Rule>,
    /// The rule in charge, and how the desk was before. Kept over a restart.
    pub active: Option<u32>,
    pub before: Option<Box<DeskScene>>,
    pub color: Option<[u8; 3]>,
    /// The mouse and the microphone, if they got a light of their own after that.
    pub own_lights: [bool; 2],
    /// The same for any other device with lights.
    pub own_rgb: std::collections::BTreeSet<String>,
    /// The headset keeps its own light.
    pub own_headset: bool,
    /// How bright each device shows the light of the desk, in percent. All others: fully.
    pub levels: BTreeMap<String, u8>,
    /// What the keyboard showed before the desk coloured it: effect, brightness, speed, rainbow, colour.
    pub keyboard_before: Option<(i32, i32, i32, bool, [u8; 3])>,
    /// Switched off as a whole. What was chosen is kept for the next time.
    pub off: bool,
    /// How the desk was before a scene was chosen by hand.
    pub home: Option<Box<DeskScene>>,
    pub popups: bool,
    pub battery_alerts: bool,
    /// Sound goes to the headset when it is switched on, and back when it is off.
    pub follow: bool,
    /// Where it goes back to.
    pub speakers: Option<String>,
    pub mute_light: bool,
    pub music_light: bool,
    /// The colour of what is on the screen, and what a game tells about itself.
    pub screen_light: bool,
    pub game_light: bool,
    pub spectrum: bool,
    pub keyboard_light: bool,
    pub rest: LightRest,
    /// The keyboard was made dark and still has to be lit again.
    pub keyboard_dark: bool,
}

impl Default for Desk {
    fn default() -> Self {
        Desk {
            scenes: vec![],
            scene: None,
            autopilot: true,
            rules: vec![],
            active: None,
            before: None,
            color: None,
            own_lights: [false; 2],
            own_rgb: Default::default(),
            own_headset: false,
            levels: BTreeMap::new(),
            keyboard_before: None,
            off: false,
            home: None,
            popups: true,
            battery_alerts: true,
            follow: false,
            speakers: None,
            mute_light: false,
            music_light: false,
            screen_light: false,
            game_light: false,
            spectrum: true,
            keyboard_light: false,
            rest: LightRest::default(),
            keyboard_dark: false,
        }
    }
}

impl Desk {
    pub fn level(&self, id: &str) -> u8 {
        self.levels.get(id).copied().unwrap_or(100)
    }

    pub fn put(&mut self, scene: DeskScene) {
        match self.scenes.iter_mut().find(|s| s.name == scene.name) {
            Some(s) => *s = scene,
            None => self.scenes.push(scene),
        }
    }

    /// Rules for a scene go with it.
    pub fn remove(&mut self, name: &str) {
        self.scenes.retain(|s| s.name != name);
        self.rules.retain(|r| r.scene != name);
        self.scene.take_if(|s| s == name);
    }

    pub fn add(&mut self, when: When, scene: String, back: bool) {
        let id = self.rules.iter().map(|r| r.id).max().unwrap_or(0).max(self.active.unwrap_or(0)) + 1;
        self.rules.push(Rule { id, on: true, when, scene, back });
    }

    fn sanitize(&mut self) {
        for s in self.scenes.iter_mut().chain(self.before.as_deref_mut()).chain(self.home.as_deref_mut()) {
            if let Some(p) = &mut s.sound {
                p.eq.sanitize();
                p.pitch = p.pitch.clamp(-12, 12);
                p.custom.iter_mut().for_each(CustomVoice::sanitize);
                p.sidetone = p.sidetone.map(|v| v.min(100));
            }
            for d in s.output.iter_mut().chain(&mut s.input) {
                d.volume = d.volume.map(|v| v.min(100));
            }
        }
        self.levels.values_mut().for_each(|v| *v = (*v).clamp(5, 100));
        (self.rest.away, self.rest.from, self.rest.to) = (self.rest.away.min(600), self.rest.from % 1440, self.rest.to % 1440);
        self.scenes.retain(|s| !s.name.trim().is_empty());
        let names: Vec<_> = self.scenes.iter().map(|s| s.name.clone()).collect();
        self.rules.retain(|r| names.contains(&r.scene));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub palette: u8,
    pub daylight: bool,
    /// Light or dark, as Windows shows its apps.
    pub daylight_auto: bool,
    /// The user's own colour instead of that of the theme.
    pub accent: Option<[u8; 3]>,
    pub hide_screens: bool,
    pub battery_style: u8,
    /// Of the headset, the mouse and the keyboard. None: the usual one.
    pub battery_colors: [Option<[u8; 3]>; 3],
    /// Green, yellow or red by how full it is, instead of a colour for each device.
    pub battery_by_charge: bool,
    pub headset_icon: bool,
    pub mouse_icon: bool,
    pub keyboard_icon: bool,
    pub start_with_windows: bool,
    pub reduce_motion: bool,
    pub tray_tip_shown: bool,
    /// The sheet that installs the helpers has been offered.
    pub setup_shown: bool,
    /// Two letters, or nothing for English.
    pub language: String,
    /// The last size of the window, in logical pixels. None: the size it picks itself.
    pub window_size: Option<(u32, u32)>,
    /// The window stays above other windows.
    pub always_on_top: bool,
    /// The device that was chosen last, by its id; empty is the first row.
    pub last_device: String,
    /// The page the headset was last on. Empty: the equalizer.
    pub headset_page: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { palette: 0, daylight: false, daylight_auto: false, accent: None, hide_screens: false, battery_style: 0, battery_colors: [None; 3], battery_by_charge: false, headset_icon: true, mouse_icon: true, keyboard_icon: true,
            start_with_windows: true, reduce_motion: false, tray_tip_shown: false, setup_shown: false, language: String::new(), window_size: None, always_on_top: false, last_device: String::new(), headset_page: String::new() }
    }
}

impl Prefs {
    pub fn look(&self) -> Look {
        Look { palette: self.palette, daylight: self.daylight, daylight_auto: self.daylight_auto, accent: self.accent }
    }
    pub fn wear(&mut self, l: Look) {
        (self.palette, self.daylight, self.daylight_auto, self.accent) = (l.palette, l.daylight, l.daylight_auto, l.accent);
    }
}

/// A colour that can be read on every dark theme, or on every light one, and that can be written on.
pub fn readable(color: [u8; 3], daylight: bool) -> [u8; 3] {
    let line = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let bright = |c: [f32; 3]| 0.2126 * line(c[0]) + 0.7152 * line(c[1]) + 0.0722 * line(c[2]);
    let c = color.map(|v| f32::from(v) / 255.);
    let toward = if daylight { 0. } else { 1. };
    let mixed = |part: f32| c.map(|v| v + (toward - v) * part);
    let part = (0..=20).map(|i| i as f32 / 20.).find(|p| if daylight { bright(mixed(*p)) <= 0.15 } else { bright(mixed(*p)) >= 0.28 });
    mixed(part.unwrap_or(1.)).map(|v| (v * 255.).round() as u8)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub key: u16,
    pub modifiers: u32,
}

/// One button and what it does. The steps are the texts of `command.rs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Shortcut {
    pub id: u32,
    pub chord: Option<Chord>,
    /// Or a button of the mouse or headset with this id.
    pub button: Option<(String, u8)>,
    /// Only while this program is in front. Empty for everywhere.
    pub app: String,
    /// Only while the button of the second layer is held.
    pub layer: bool,
    pub tap: Vec<String>,
    pub double: Vec<String>,
    pub hold: Vec<String>,
}

/// Keys pressed one after the other, as they were recorded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Macro {
    pub name: String,
    /// 0: once, 1: again and again while the button is held, 2: from one press to the next.
    pub mode: u8,
    pub strokes: Vec<Stroke>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Stroke {
    /// Milliseconds since the one before.
    pub after: u16,
    pub key: u16,
    pub up: bool,
}

/// The keys that do nothing while a game is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameMode {
    pub on: bool,
    /// Windows key, Alt + Tab, Alt + F4, Menu key, Caps Lock.
    pub keys: [bool; 5],
}

impl Default for GameMode {
    fn default() -> Self {
        GameMode { on: false, keys: [true, false, false, true, false] }
    }
}

/// What the user chose for one mouse.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MouseSetup {
    /// The DPI steps, in the order they are switched through.
    pub stages: Vec<u16>,
    /// While DPI shift is held.
    pub aim: Option<u16>,
    /// Buttons that no longer do what they do by themselves.
    pub silent: std::collections::BTreeSet<u8>,
    /// What this app wrote into the mouse for its buttons, and what was in there before.
    pub stored: BTreeMap<u8, String>,
    pub backup: String,
}

/// What the wheel does in a program, or everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    pub reverse: bool,
    /// Percent.
    pub speed: u16,
}

impl Default for Turn {
    fn default() -> Self {
        Turn { reverse: false, speed: 100 }
    }
}

/// A sound device in the user's order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Ranked {
    pub id: String,
    pub name: String,
    /// Never chosen by itself.
    pub skip: bool,
}

/// How long one percent of a battery lasted so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrainRate {
    /// Minutes of use for one percent.
    pub minutes: f32,
    /// From how many percent this was learned.
    pub percent: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppLevel {
    /// Its own volume, before that of its group.
    pub level: Option<u8>,
    pub muted: bool,
    /// Game, chat, music or other. Guessed while there is none.
    pub group: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    pub shortcuts: Vec<Shortcut>,
    pub panel_key: Option<Chord>,
    /// Several keys from one press, also in games.
    pub macros_in_games: bool,
    /// The best connected device is chosen whenever one comes or goes.
    pub rank: bool,
    pub outputs: Vec<Ranked>,
    pub inputs: Vec<Ranked>,
    pub remember: bool,
    /// By file name.
    pub levels: BTreeMap<String, AppLevel>,
    /// Programs with an output of their own, by file name. Windows does the work.
    pub routes: BTreeMap<String, String>,
    pub groups: [u8; 3],
    pub offer_games: bool,
    /// Seen once, in small letters.
    pub known_games: Vec<String>,
    pub remote: bool,
    pub remote_key: String,
    /// The buttons of the first page, as commands.
    pub tiles: Vec<String>,
    /// Shortcuts rest. The quick panel still opens.
    pub paused: bool,
    /// What the keyboard's triggers do while a game runs, by file name. 0: as they are, 1: no SOCD,
    /// 2: no SOCD and no Rapid Trigger, 3: Rapid Trigger without SOCD.
    pub game_keys: BTreeMap<String, u8>,
    pub macros: Vec<Macro>,
    pub game_mode: GameMode,
    /// Rules and keys for a program count only while it is in front, not whenever it runs.
    pub front_only: bool,
    /// By file name, and everywhere under no name.
    pub wheel: BTreeMap<String, Turn>,
    /// A second click this many milliseconds after the first is not meant. 0: all are.
    pub bounce: u16,
}

/// What the first page of Control has until it is changed.
pub const TILES: [&str; 12] =
    ["mute", "speakers", "play", "next", "equalizer", "voice", "desk", "music-lights", "next-output", "next-input", "next-scene", "stop-sounds"];
/// Buttons there were once.
const GONE: [&str; 8] = ["awake", "screenshot", "screens-off", "lock", "record", "desktop", "clipboard", "pin"];

impl Default for Control {
    fn default() -> Self {
        Control {
            shortcuts: vec![],
            // Ctrl + Alt + Space.
            panel_key: Some(Chord { key: 0x20, modifiers: 3 }),
            macros_in_games: false,
            rank: false,
            outputs: vec![],
            inputs: vec![],
            remember: true,
            levels: BTreeMap::new(),
            routes: BTreeMap::new(),
            groups: [100; 3],
            offer_games: true,
            known_games: vec![],
            remote: false,
            remote_key: String::new(),
            tiles: TILES.map(Into::into).into(),
            paused: false,
            game_keys: BTreeMap::new(),
            macros: vec![],
            game_mode: GameMode::default(),
            front_only: false,
            wheel: BTreeMap::new(),
            bounce: 0,
        }
    }
}

impl Control {
    fn sanitize(&mut self) {
        self.bounce = self.bounce.min(200);
        self.wheel.values_mut().for_each(|t| t.speed = t.speed.clamp(25, 400));
        self.groups = self.groups.map(|g| g.min(100));
        for l in self.levels.values_mut() {
            l.level = l.level.map(|v| v.min(100));
            l.group = l.group.filter(|g| *g < 4);
        }
        for (old, new) in GONE.iter().zip(TILES[8..].iter().cycle()) {
            if let Some(i) = self.tiles.iter().position(|t| t == old) {
                if self.tiles.iter().any(|t| t == new) {
                    self.tiles.remove(i);
                } else {
                    self.tiles[i] = (*new).into();
                }
            }
        }
        self.tiles.retain(|t| !t.starts_with("timer "));
        self.tiles.truncate(12);
        self.game_keys.retain(|_, plan| *plan < 4);
        self.shortcuts.truncate(100);
        self.macros.retain(|m| !m.name.trim().is_empty() && !m.strokes.is_empty());
        self.macros.truncate(50);
        for m in &mut self.macros {
            m.mode = m.mode.min(2);
            m.strokes.truncate(500);
        }
        for (i, s) in self.shortcuts.iter_mut().enumerate() {
            s.id = i as u32 + 1;
            for steps in [&mut s.tap, &mut s.double, &mut s.hold] {
                steps.retain(|x| !x.trim().is_empty() && !GONE.contains(&x.trim()) && !x.starts_with("timer "));
                steps.truncate(12);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkeys: BTreeMap<u8, Chord>,
    pub custom_keys: BTreeMap<String, BTreeMap<u8, Chord>>,
    pub button_maps: BTreeMap<String, BTreeMap<u8, u8>>,
    /// No entry means the endpoint follows the original system-wide filters.
    pub endpoint_fx: BTreeMap<String, EndpointFx>,
    /// The default output has no page of its own any more. What it had went to the equalizer.
    pub one_output: bool,
    /// The curve each output had last. Outputs a headset's own equalizer plays on are not here.
    pub curves: BTreeMap<String, EqState>,
    /// All outputs share one curve.
    pub same_curve: bool,
    pub prefs: Prefs,
    pub desk: Desk,
    pub control: Control,
    pub voice: VoiceSettings,
    /// The user's own voices.
    pub voices: Vec<CustomVoice>,
    pub board: Board,
    pub profiles: Vec<Profile>,
    pub profile: Option<String>,
    pub presets: Vec<UserPreset>,
    /// Keyed by headset model. "none" holds what is set while no headset is connected.
    pub devices: BTreeMap<String, DeviceSettings>,
    /// The lights of a mouse and a microphone. No entry leaves them alone.
    pub lamps: BTreeMap<String, Light>,
    pub triggers: Triggers,
    /// By the id of the mouse.
    pub mice: BTreeMap<String, MouseSetup>,
    /// Stays the same whatever profile is chosen.
    pub locks: Locks,
    /// The colours painted on single keys.
    pub key_paint: KeyPaint,
    /// By the id of the camera: a name and the values of its settings.
    pub cameras: BTreeMap<String, Vec<CameraLook>>,
    /// How fast the battery of each device goes down.
    pub drain: BTreeMap<String, DrainRate>,
    /// How much a headset sounds like speakers in a room, in percent.
    pub room: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Locks {
    pub eq: bool,
    pub light: bool,
    pub sidetone: bool,
    pub voice: bool,
}

/// The lowest layer covers the whole keyboard, and single keys lie on top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyPaint {
    /// 0: one colour, 1: from the first to the second, 2: rainbow, 3: dark.
    pub base: u8,
    pub colors: [[u8; 3]; 2],
    pub keys: BTreeMap<u8, [u8; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraLook {
    pub name: String,
    /// Which setting, its value, and whether the camera chooses it by itself.
    pub values: Vec<(i32, i32, bool)>,
}

/// Which keys of the keyboard the trigger settings are for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Triggers {
    /// 0: WASD, 1: every key, 2: the chosen ones.
    pub scope: u8,
    pub keys: std::collections::BTreeSet<u8>,
    /// Actuation and reset of the Rapid Trigger that was applied last, in tenths of a millimetre.
    pub rapid: Option<(u8, u8)>,
    /// The game the keyboard is set for right now and how, and what to put back afterwards.
    pub game: Option<(String, u8)>,
    pub before: Option<KeysBefore>,
}

/// How the keyboard was before a game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysBefore {
    /// SOCD was on.
    pub socd: bool,
    /// Mode and values as the keyboard gives them, and the keys that had them.
    pub sets: Vec<(u8, [u8; 8], Vec<u8>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EndpointFx {
    pub character: VoicePreset,
    pub speaker_trim: [i8; 10],
    /// Optional listening curve.
    #[serde(alias = "pebble_preset")]
    pub listening_preset: Option<u8>,
    /// Optional Find My Voice output trim, in percent.
    pub voice_level: Option<u8>,
    pub imported: Option<EqState>,
    pub shared: bool,
    pub bypass: bool,
    pub tone: [i8; 3],
    pub pitch: i8,
    pub denoise: bool,
}

impl EndpointFx {
    pub fn flat(&mut self) {
        self.shared=false;
        self.bypass=false;
        self.tone=[0;3];
        self.speaker_trim=[0;10];
        self.imported=None;
        self.listening_preset=None;
    }
    pub fn is_flat(&self)->bool {
        !self.shared && !self.bypass && self.tone==[0;3] && self.speaker_trim==[0;10] &&
        self.imported.is_none() && self.listening_preset.is_none()
    }
    fn sanitize(&mut self) {
        self.speaker_trim = self.speaker_trim.map(|v| v.clamp(-12, 12));
        self.voice_level = self.voice_level.map(|v| v.clamp(60, 150));
        if let Some(eq) = &mut self.imported {
            eq.sanitize();
        }
        self.tone = self.tone.map(|v| v.clamp(-12, 12));
        self.pitch = self.pitch.clamp(-12, 12);
    }
}

impl Default for Settings {
    fn default() -> Self {
        let p = |name: &str, preset: usize, color, effect, sidetone| Profile {
            name: name.into(),
            eq: EqState::from_gains(BUILT_IN[preset].0, &BUILT_IN[preset].1),
            light: Some(Light { color, effect, ..Light::default() }),
            sidetone: Some(sidetone),
            voice: VoicePreset::Normal,
            custom: None,
            pitch: 0,
        };
        Settings {
            drain: BTreeMap::new(),
            button_maps: BTreeMap::new(),
            hotkeys: BTreeMap::new(),
            custom_keys: BTreeMap::new(),
            endpoint_fx: BTreeMap::new(),
            one_output: false,
            curves: BTreeMap::new(),
            same_curve: false,
            prefs: Prefs::default(),
            desk: Desk::default(),
            control: Control::default(),
            voice: VoiceSettings::default(),
            voices: vec![],
            board: Board::default(),
            profiles: vec![
                p("Gaming", 2, [0xff, 0xb0, 0x2e], Effect::Breathing, 35),
                p("Music", 4, [0xa8, 0x8b, 0xff], Effect::Solid, 0),
                p("Late night", 5, [0xff, 0x4d, 0x4d], Effect::Solid, 20),
            ],
            profile: None,
            presets: vec![],
            devices: BTreeMap::new(),
            lamps: BTreeMap::new(),
            triggers: Triggers::default(),
            mice: BTreeMap::new(),
            locks: Locks::default(),
            key_paint: KeyPaint { base: 0, colors: [[0, 80, 255], [255, 0, 160]], keys: BTreeMap::new() },
            cameras: BTreeMap::new(),
            room: 0,
        }
    }
}

impl Settings {
    pub fn sanitize(&mut self) {
        self.endpoint_fx.values_mut().for_each(EndpointFx::sanitize);
        self.desk.sanitize();
        self.control.sanitize();
        for p in &mut self.profiles {
            p.eq.sanitize();
            p.pitch = p.pitch.clamp(-12, 12);
            p.custom.iter_mut().for_each(CustomVoice::sanitize);
            p.sidetone = p.sidetone.map(|s| s.min(100));
        }
        self.voices.iter_mut().chain(&mut self.voice.custom).for_each(CustomVoice::sanitize);
        self.voices.retain(|v| !v.name.trim().is_empty());
        self.board.volume = self.board.volume.min(100);
        // Only names in the app's own folder.
        self.board.clips.retain(|c| !c.file.is_empty() && !c.file.contains(['/', '\\', ':']) && !c.file.starts_with('.'));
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
        self.voice.tools.sanitize();
        self.curves.values_mut().for_each(EqState::sanitize);
        self.room = self.room.min(100);
        for m in self.mice.values_mut() {
            m.stages.retain(|d| (50..=50000).contains(d));
            m.stages.truncate(5);
            m.silent.retain(|b| (3..=16).contains(b));
        }
        self.profiles.retain(|p| !p.name.trim().is_empty());
        self.presets.retain(|p| !p.name.trim().is_empty());
    }

    /// Copy a profile onto a headset and the voice changer. Auto power-off, audio devices and
    /// where the equalizer runs are not part of a profile.
    pub fn apply_profile(&mut self, name: &str, device: &str, output: Output) -> bool {
        let Some(p) = self.profiles.iter().find(|p| p.name == name).cloned() else { return false };
        let d = self.devices.entry(device.into()).or_default();
        let output = d.eq.as_ref().map_or(output, |e| e.output);
        let locks = self.locks;
        if !locks.eq || d.eq.is_none() {
            d.eq = Some(EqState { output, ..p.eq });
        }
        if !locks.light {
            d.light = p.light.or(d.light);
        }
        if !locks.sidetone {
            d.sidetone = p.sidetone.or(d.sidetone);
        }
        d.profile = Some(name.into());
        if !locks.voice {
            self.voice.preset = p.voice;
            self.voice.custom = p.custom;
            self.voice.pitch = p.pitch;
        }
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
        // What is locked belongs to no profile.
        let locks = self.locks;
        if !locks.eq && now.eq != before.eq && let Some(e) = now.eq {
            p.eq = EqState { output: Output::System, ..e };
        }
        if !locks.light && now.light != before.light {
            p.light = now.light.or(p.light);
        }
        if !locks.sidetone && now.sidetone != before.sidetone {
            p.sidetone = now.sidetone.or(p.sidetone);
        }
        if !locks.voice {
            (p.voice, p.pitch, p.custom) = (self.voice.preset, self.voice.pitch, self.voice.custom.clone());
        }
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
            custom: self.voice.custom.clone(),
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
    fn the_desk_survives_a_restart_and_loses_dangling_rules() {
        let mut s = Settings::default();
        s.desk.put(DeskScene { name: "Night".into(), light: Some(Paint::Color([1, 2, 3])), ..DeskScene::default() });
        s.desk.add(When::Time { from: 1320, to: 420 }, "Night".into(), true);
        s.desk.add(When::App("a.exe".into()), "Gone".into(), true);
        let mut back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        back.sanitize();
        assert_eq!(back.desk.rules.len(), 1);
        back.desk.remove("Night");
        assert!(back.desk.rules.is_empty() && back.desk.scenes.is_empty());
        // Settings from before there was a desk.
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.desk.popups && !old.desk.follow);
    }

    #[test]
    fn a_profile_brings_its_own_voice() {
        let mut s = Settings::default();
        let mine = CustomVoice { name: "Ghost".into(), pitch: -3, parts: [0, 0, 0, 40, 0, 200, 0, 0, 0, 0] };
        s.voice.custom = Some(mine.clone());
        let p = s.snapshot("Spooky", "a");
        s.put_profile(p);
        s.apply_profile("Gaming", "a", Output::System);
        assert_eq!(s.voice.custom, None);
        s.apply_profile("Spooky", "a", Output::System);
        assert_eq!(s.voice.custom, Some(mine));
        s.board.clips = ["ok.wav", "..\\x.wav", "C:x"].map(|f| Clip { name: "n".into(), file: f.into() }).into();
        s.sanitize();
        assert_eq!((s.voice.custom.unwrap().parts[5], s.board.clips.len()), (100, 1));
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

    #[test]
    fn the_view_and_window_are_remembered() {
        let mut s = Settings::default();
        assert_eq!(
            (s.prefs.window_size, s.prefs.always_on_top, s.prefs.last_device.as_str(), s.prefs.headset_page.as_str()),
            (None, false, "", ""),
        );
        s.prefs.window_size = Some((1280, 800));
        s.prefs.always_on_top = true;
        s.prefs.last_device = "mouse:1".into();
        s.prefs.headset_page = "light".into();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        // Settings from before they were remembered still open the usual way.
        let old: Settings = serde_json::from_str(r#"{"prefs":{"palette":3}}"#).unwrap();
        assert_eq!(
            (old.prefs.palette, old.prefs.window_size, old.prefs.always_on_top, old.prefs.last_device.as_str()),
            (3, None, false, ""),
        );
    }
}
