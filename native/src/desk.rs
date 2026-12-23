//! The desk as a whole: which scene the rules ask for, alerts, share codes and mouse sensitivity.
//! Nothing here touches Windows or a device.
use crate::model::{Band, BandKind, DeskScene, EqState, Profile, Rule, When};
use std::collections::{BTreeMap, BTreeSet};

/// What the rules look at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// File names of the running programs, in small letters.
    pub apps: BTreeSet<String>,
    /// Minutes since midnight.
    pub minute: u16,
    pub headset_on: bool,
    /// Of the headset, and only while it is not charging.
    pub battery: Option<u8>,
}

/// "Game.exe" and "C:\Games\Game.exe" are the same program.
pub fn app_name(text: &str) -> String {
    let name = text.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or_default().trim().to_lowercase();
    if name.is_empty() || name.ends_with(".exe") { name } else { name + ".exe" }
}

/// "7:05" or "22" as minutes since midnight.
pub fn minutes(text: &str) -> Option<u16> {
    let (h, m) = text.trim().split_once([':', '.']).unwrap_or((text.trim(), "0"));
    let (h, m) = (h.trim().parse::<u16>().ok()?, m.trim().parse::<u16>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// `active` keeps a battery rule from flickering around its limit.
fn holds(when: &When, f: &Facts, active: bool) -> bool {
    match when {
        When::App(name) => f.apps.contains(name),
        // Also over midnight.
        When::Time { from, to } if from <= to => (*from..*to).contains(&f.minute),
        When::Time { from, to } => f.minute >= *from || f.minute < *to,
        When::Headset(on) => f.headset_on == *on,
        When::Battery(limit) => f.battery.is_some_and(|b| b <= limit.saturating_add(if active { 3 } else { 0 })),
    }
}

/// The rule in charge: the first in the list that holds.
pub fn winner<'a>(rules: &'a [Rule], f: &Facts, active: Option<u32>) -> Option<&'a Rule> {
    rules.iter().find(|r| r.on && holds(&r.when, f, active == Some(r.id)))
}

pub fn describe(when: &When) -> String {
    match when {
        When::App(name) => format!("While {name} runs"),
        When::Time { from, to } => format!("From {} to {}", clock(*from), clock(*to)),
        When::Headset(true) => "While the headset is on".into(),
        When::Headset(false) => "While the headset is off".into(),
        When::Battery(b) => format!("Headset battery at {b}% or less"),
    }
}

/// What to put back when a rule ends: only what its scene changed, and only where nothing else
/// changed it since.
pub fn undo(before: &DeskScene, scene: &DeskScene, now: &DeskScene) -> DeskScene {
    let same_sound = match (&scene.profile, &scene.sound, &now.sound) {
        (Some(p), ..) => now.profile.as_ref() == Some(p),
        (None, Some(a), Some(b)) => now.profile.is_none() && a.eq == b.eq && (a.voice, a.pitch, &a.custom) == (b.voice, b.pitch, &b.custom),
        _ => false,
    };
    let sound = scene.sound.is_some() && same_sound;
    let device = |f: fn(&DeskScene) -> Option<&crate::model::DeskDevice>| {
        f(scene).is_some_and(|d| f(now).is_some_and(|n| n.id == d.id || n.name == d.name)).then(|| f(before).cloned()).flatten()
    };
    DeskScene {
        name: before.name.clone(),
        sound: before.sound.clone().filter(|_| sound),
        profile: before.profile.clone().filter(|_| sound),
        voice_on: before.voice_on.filter(|_| scene.voice_on.is_some() && now.voice_on == scene.voice_on),
        output: device(|s| s.output.as_ref()),
        input: device(|s| s.input.as_ref()),
        mice: before.mice.iter().filter(|(id, _)| scene.mice.contains_key(*id) && scene.mice.get(*id) == now.mice.get(*id)).map(|(k, v)| (k.clone(), *v)).collect(),
        light: before.light.filter(|_| scene.light.is_some() && now.light == scene.light),
        look: before.look.filter(|_| scene.look.is_some() && now.look == scene.look),
    }
}

/// `top` where it says something, and `base` everywhere else.
pub fn over(base: DeskScene, top: DeskScene) -> DeskScene {
    let (sound, profile) = if top.sound.is_some() { (top.sound, top.profile) } else { (base.sound, base.profile) };
    let mut mice = base.mice;
    mice.extend(top.mice);
    DeskScene {
        name: top.name,
        sound,
        profile,
        voice_on: top.voice_on.or(base.voice_on),
        output: top.output.or(base.output),
        input: top.input.or(base.input),
        mice,
        light: top.light.or(base.light),
        look: top.look.or(base.look),
    }
}

/// Says when a battery gets low: once at 20% and once at 10%, and again after it was charged.
#[derive(Default)]
pub struct Batteries(BTreeMap<String, u8>);

impl Batteries {
    pub fn check(&mut self, id: &str, level: u8, charging: bool) -> bool {
        if charging || level > 25 {
            self.0.remove(id);
            return false;
        }
        let step = match level {
            0..=10 => 10,
            11..=20 => 20,
            _ => return false,
        };
        if self.0.get(id).is_some_and(|said| *said <= step) {
            return false;
        }
        self.0.insert(id.into(), step);
        true
    }
}

// ---------- Share codes ----------

const CODE: &str = "OPEQ1-";
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn text_of(bytes: &[u8]) -> String {
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..=c.len()).for_each(|i| out.push(DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char));
    }
    out
}

fn bytes_of(text: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    for c in text.as_bytes().chunks(4) {
        if c.len() == 1 {
            return None;
        }
        let mut n = 0u32;
        for i in 0..4 {
            n = n << 6 | c.get(i).map_or(Some(0), |b| DIGITS.iter().position(|d| d == b))? as u32;
        }
        out.extend_from_slice(&n.to_be_bytes()[1..c.len()]);
    }
    Some(out)
}

/// Finds a mistyped or cut code.
fn check(bytes: &[u8]) -> u16 {
    let h = bytes.iter().fold(0x811c_9dc5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193));
    (h >> 16) as u16 ^ h as u16
}

/// An equalizer as a short text to paste into a chat.
pub fn to_code(e: &EqState) -> String {
    let mut b = vec![e.filters as u8 | (e.auto_preamp as u8) << 1];
    b.extend_from_slice(&((e.preamp * 10.).round() as i16).to_be_bytes());
    b.push(e.bands.len() as u8);
    for x in &e.bands {
        let kind = BandKind::ALL.iter().position(|k| *k == x.kind).unwrap_or(0) as u8;
        b.push(kind << 1 | x.on as u8);
        b.extend_from_slice(&(x.freq.round() as u16).to_be_bytes());
        b.push((x.gain * 10.).round() as i8 as u8);
        b.extend_from_slice(&((x.q * 100.).round() as u16).to_be_bytes());
    }
    let name: String = e.preset.chars().take(24).collect();
    b.extend_from_slice(name.as_bytes());
    b.extend_from_slice(&check(&b).to_be_bytes());
    format!("{CODE}{}", text_of(&b))
}

const PROFILE: &str = "OPP1-";

/// A whole profile: its equalizer as above, and the rest beside it.
pub fn profile_code(p: &Profile) -> String {
    let mut rest = serde_json::to_value(p).unwrap_or_default();
    if let Some(m) = rest.as_object_mut() {
        m.remove("eq");
        m.retain(|_, v| !v.is_null());
    }
    let mut b = serde_json::to_vec(&rest).unwrap_or_default();
    b.extend_from_slice(&check(&b).to_be_bytes());
    format!("{PROFILE}{}.{}", text_of(&b), to_code(&p.eq))
}

pub fn from_profile_code(text: &str) -> Option<Profile> {
    let at = text.find(PROFILE)? + PROFILE.len();
    let code: String = text[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    let all = bytes_of(&code)?;
    let (b, sum) = all.split_at_checked(all.len().checked_sub(2)?)?;
    if check(b).to_be_bytes() != sum {
        return None;
    }
    let mut p: Profile = serde_json::from_slice(b).ok()?;
    p.eq = from_code(&text[at..])?;
    p.name = p.name.chars().filter(|c| !c.is_control()).take(40).collect();
    (!p.name.trim().is_empty()).then_some(p)
}

pub fn from_code(text: &str) -> Option<EqState> {
    // Chats like to break lines and add things around it.
    let at = text.find(CODE)? + CODE.len();
    let code: String = text[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    let all = bytes_of(&code)?;
    let (b, sum) = all.split_at_checked(all.len().checked_sub(2)?)?;
    if check(b).to_be_bytes() != sum {
        return None;
    }
    let pair = |i: usize| Some([*b.get(i)?, *b.get(i + 1)?]);
    let count = *b.get(3)? as usize;
    let mut bands = vec![];
    for i in (0..count.min(10)).map(|i| 4 + i * 6) {
        let head = *b.get(i)?;
        bands.push(Band {
            on: head & 1 != 0,
            kind: *BandKind::ALL.get((head >> 1) as usize)?,
            freq: u16::from_be_bytes(pair(i + 1)?) as f32,
            gain: *b.get(i + 3)? as i8 as f32 / 10.,
            q: u16::from_be_bytes(pair(i + 4)?) as f32 / 100.,
        });
    }
    let name = std::str::from_utf8(b.get(4 + count * 6..)?).ok()?.trim();
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut e = EqState {
        on: true,
        bands,
        preamp: i16::from_be_bytes(pair(1)?) as f32 / 10.,
        auto_preamp: b[0] & 2 != 0,
        filters: b[0] & 1 != 0,
        preset: if name.is_empty() { "Shared".into() } else { name },
        ..EqState::default()
    };
    e.sanitize();
    Some(e)
}

// ---------- Mouse sensitivity ----------

/// Degrees a game turns for one count of the mouse at sensitivity 1.
pub const GAMES: [(&str, f64); 5] = [
    ("CS2 · Apex", 0.022),
    ("Valorant", 0.07),
    ("Overwatch 2 · CoD", 0.0066),
    ("Fortnite (%)", 0.005555),
    ("Rainbow Six", 0.00572957795),
];

/// How far the mouse moves for a full turn.
pub fn turn_cm(game: usize, sensitivity: f64, dpi: f64) -> Option<f64> {
    let per_count = GAMES.get(game)?.1 * sensitivity;
    (per_count > 0. && dpi > 0. && per_count.is_finite() && dpi.is_finite()).then(|| 360. / per_count / dpi * 2.54)
}

/// The sensitivity in another game, or at another DPI, that turns just as far.
pub fn same_turn(from: usize, sensitivity: f64, dpi: f64, to: usize, to_dpi: f64) -> Option<f64> {
    let cm = turn_cm(from, sensitivity, dpi)?;
    let s = 360. * 2.54 / cm / to_dpi / GAMES.get(to)?.1;
    s.is_finite().then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: u32, when: When) -> Rule {
        Rule { id, on: true, when, scene: format!("s{id}"), back: true }
    }

    #[test]
    fn the_first_rule_that_holds_wins() {
        let mut rules =
            vec![rule(1, When::App("cs2.exe".into())), rule(2, When::Time { from: 22 * 60, to: 7 * 60 }), rule(3, When::Headset(false))];
        let mut f = Facts { minute: 12 * 60, headset_on: true, ..Facts::default() };
        let won = |r: &[Rule], f: &Facts| winner(r, f, None).map(|r| r.id);
        assert_eq!(won(&rules, &f), None);
        f.minute = 23 * 60;
        assert_eq!(won(&rules, &f), Some(2));
        f.minute = 6 * 60 + 59;
        assert_eq!(won(&rules, &f), Some(2));
        f.apps.insert("cs2.exe".into());
        assert_eq!(won(&rules, &f), Some(1));
        rules[0].on = false;
        f.minute = 7 * 60;
        assert_eq!(won(&rules, &f), None);
        f.headset_on = false;
        assert_eq!(won(&rules, &f), Some(3));
    }

    #[test]
    fn an_empty_time_never_holds() {
        assert!(!holds(&When::Time { from: 60, to: 60 }, &Facts { minute: 60, ..Facts::default() }, false));
    }

    #[test]
    fn a_battery_rule_does_not_flicker() {
        let rules = [rule(1, When::Battery(15))];
        let at = |b, active| winner(&rules, &Facts { battery: b, ..Facts::default() }, active).is_some();
        assert!(at(Some(15), None) && !at(Some(16), None));
        assert!(at(Some(17), Some(1)) && !at(Some(19), Some(1)) && !at(None, Some(1)));
    }

    #[test]
    fn names_and_times_are_understood() {
        assert_eq!(app_name(" \"C:\\Games\\CS2.exe\" "), "cs2.exe");
        assert_eq!(app_name("Valorant"), "valorant.exe");
        assert_eq!(app_name("  "), "");
        assert_eq!([minutes("7:05"), minutes("22"), minutes("24:00"), minutes("x")], [Some(425), Some(1320), None, None]);
        assert_eq!(clock(425), "07:05");
    }

    #[test]
    fn a_low_battery_is_told_once_per_step() {
        let mut b = Batteries::default();
        let said: Vec<bool> = [30, 21, 20, 19, 20, 10, 9, 11].map(|l| b.check("h", l, false)).into();
        assert_eq!(said, [false, false, true, false, false, true, false, false]);
        assert!(!b.check("h", 9, true));
        assert!(b.check("h", 9, false));
        assert!(b.check("mouse", 15, false));
    }

    #[test]
    fn only_what_the_scene_changed_is_put_back() {
        use crate::model::{DeskDevice, Paint, Profile};
        let sound = |gain| Some(Profile { eq: EqState::from_gains("x", &[gain; 10]), ..Profile::default() });
        let device = |id: &str| Some(DeskDevice { id: id.into(), name: id.into(), volume: Some(40) });
        let before = DeskScene { sound: sound(1.), output: device("pebble"), input: device("orb"), voice_on: Some(true), light: Some(Paint::Own), ..DeskScene::default() };
        let scene = DeskScene { sound: sound(5.), output: device("g733"), light: Some(Paint::Color([9; 3])), ..DeskScene::default() };
        let now = over(before.clone(), scene.clone());
        assert_eq!((&now.output, &now.input), (&scene.output, &before.input));
        let back = undo(&before, &scene, &now);
        assert_eq!((&back.sound, &back.output, back.light), (&before.sound, &before.output, before.light));
        assert_eq!((&back.input, back.voice_on), (&None, None), "the scene never touched these");
        // The user picked other speakers and moved a band meanwhile.
        let changed = DeskScene { output: device("tv"), sound: sound(3.), ..now };
        let back = undo(&before, &scene, &changed);
        assert_eq!((back.sound, back.output, back.light), (None, None, before.light));
    }

    #[test]
    fn a_theme_goes_back_only_if_nobody_chose_another() {
        use crate::model::Look;
        let look = |palette| Some(Look { palette, ..Look::default() });
        let (before, scene) = (DeskScene { look: look(1), ..DeskScene::default() }, DeskScene { look: look(2), ..DeskScene::default() });
        assert_eq!(undo(&before, &scene, &scene.clone()).look, look(1));
        assert_eq!(undo(&before, &scene, &DeskScene { look: look(3), ..DeskScene::default() }).look, None);
        assert_eq!(undo(&before, &DeskScene::default(), &before.clone()).look, None);
    }

    #[test]
    fn codes_bring_a_whole_profile() {
        let p = Profile { name: "Night".into(), eq: EqState { on: true, ..EqState::from_gains("Soft", &[1.; 10]) }, sidetone: Some(30), pitch: -2, ..Profile::default() };
        let code = profile_code(&p);
        let got = from_profile_code(&format!("here: {code}\r\n")).unwrap();
        assert_eq!((got.name.as_str(), got.sidetone, got.pitch, &got.eq.bands), ("Night", Some(30), -2, &p.eq.bands));
        assert!(from_profile_code(&code[..30]).is_none() && from_profile_code("OPP1-").is_none());
        assert!(from_code(&code).is_some(), "its equalizer alone can be taken too");
    }

    #[test]
    fn codes_bring_the_same_equalizer() {
        let mut e = EqState::from_gains("Mine · ü", &[6., -3.5, 0., 0., 1., 0., 0., 12., -12., 0.]);
        e.bands[2] = Band { on: false, kind: BandKind::HighShelf, freq: 5500., gain: 2., q: 0.71 };
        let code = to_code(&e);
        assert!(code.len() < 160, "{}", code.len());
        assert_eq!(from_code(&format!("try this: {code} !")).unwrap(), e);
        // One letter wrong, cut off, or something else.
        let wrong = code.replacen(&code[20..21], if &code[20..21] == "A" { "B" } else { "A" }, 1);
        for bad in [wrong.as_str(), &code[..code.len() - 3], "OPEQ1-", "OPEQ1-A", "hello"] {
            assert!(from_code(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn sensitivity_keeps_the_distance() {
        // 0.022 / 0.07 is the well known factor between the two.
        let v = same_turn(0, 1., 800., 1, 800.).unwrap();
        assert!((v - 0.3143).abs() < 0.001, "{v}");
        assert!((turn_cm(0, 1., 800.).unwrap() - 51.95).abs() < 0.05);
        assert!((same_turn(0, 1., 800., 0, 1600.).unwrap() - 0.5).abs() < 1e-9);
        assert!(same_turn(0, 0., 800., 1, 800.).is_none() && turn_cm(9, 1., 800.).is_none());
    }
}
