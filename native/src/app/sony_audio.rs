//! Game-only playback for the H9 II. Read Sony's old curve once for migration.
//! The live signal path uses Equalizer APO and Perimate's stereo processor.
use openperipherals::{apo, apo_device, setup, store};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
const HZ: [f64; 10] = [
    31.5, 63., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
pub const PRESETS: [[i32; 10]; 15] = [
    [0; 10],
    [-6, -2, 2, 3, 2, 0, 2, 3, 1, -2],
    [-6, -3, -1, 0, 1, 2, 3, 1, -1, -3],
    [-6, -1, 1, 2, 1, 0, -1, -5, -9, -9],
    [0; 10],
    [12, 12, 8, 0, 0, 0, 0, 0, 0, 0],
    [3, 2, 2, 1, 0, -1, -2, -2, -9, -9],
    // H9 II community settings, in frequency order. See README for the source.
    // https://shi-blogdayo.com/inzone-h9-ii/ (PC and lighter Sound Connect curve)
    [12, 12, 5, -5, -5, -3, -1, 0, -2, 2],
    [6, 6, 3, -3, -3, -2, -1, 0, -2, 1],
    // Hitohashi Majika, https://note.com/hitohashimajika/n/n1c9c7cbd5a41
    // 2026 general, competitive FPS and EDM, then 2025 general and FPS.
    [2, 1, -1, -2, -1, 0, 1, 3, 2, 1],
    [3, 3, 1, -3, -3, -3, 0, 4, 3, 2],
    [5, 4, 2, 0, -1, 0, 2, 3, 2, 1],
    [-1, -2, -3, 0, 1, 1, 0, 1, 2, 1],
    [-3, -4, -5, -2, 0, 1, 2, 3, 2, 1],
    // GadgetryTech gains transcribed at https://www.reddit.com/r/playstation/comments/1rdvcao/
    [4, 3, -3, -4, 1, 2, 3, 3, -3, 1],
];

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub gains: [i32; 10],
    pub immersive: bool,
    pub spatial: bool,
    #[serde(default = "width")]
    pub width: i32,
    pub drc: i32,
}
fn width() -> i32 {
    70
}
impl Curve {
    pub fn valid(&self) -> bool {
        self.gains.iter().all(|v| (-12..=12).contains(v))
            && (0..=100).contains(&self.width)
            && (0..=2).contains(&self.drc)
    }
    pub fn preset(&mut self, i: usize) {
        self.gains = PRESETS[i];
        self.immersive = i == 4;
    }
    pub fn preset_index(&self) -> Option<usize> {
        PRESETS
            .iter()
            .enumerate()
            .position(|(i, g)| *g == self.gains && self.immersive == (i == 4))
    }
}
pub struct Audio {
    path: PathBuf,
    id: String,
    pub curve: Curve,
}
fn field<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.lines()
        .find_map(|l| l.trim_start().strip_prefix(key))
        .map(str::trim)
}
fn parse(s: &str) -> Option<Curve> {
    let (_, mode) = s.split_once("\nmode_equalizer:")?;
    let (mode, eq) = mode.split_once("\nequalizer:")?;
    let (eq, drc) = eq.split_once("\ndrc:")?;
    if !eq.contains("[31.5, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000, 0, 0]")
        || !mode.contains("[50, 84, 150, 800, 1000, 1650, 1800, 4100, 6500, 9500, 0, 0]")
    {
        return None;
    }
    let values = field(eq, "- gain:")?.strip_prefix('[')?.strip_suffix(']')?;
    let gains = values
        .split(',')
        .take(10)
        .map(|x| x.trim().parse::<i32>().ok())
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()?;
    let c = Curve {
        gains,
        immersive: field(mode, "enable:")?.parse().ok()?,
        width: width(),
        spatial: field(s, "- cef_name_hki:")? == "standard_hrtf.hki",
        drc: if field(drc, "- enable:")? == "false" {
            0
        } else if field(drc, "- uratio:")?.parse::<f64>().ok()? > 3.0 {
            2
        } else {
            1
        },
    };
    c.valid().then_some(c)
}
fn filter(f: f64, g: i32) -> [f64; 6] {
    let q = [
        1., 1.35, 1.56, 1.80, 1.98, 2.19, 2.4, 2.55, 2.70, 2.85, 3., 3.1, 3.2,
    ][g.unsigned_abs() as usize];
    let w = std::f64::consts::TAU * f / 48000.;
    let a = 10f64.powf(g as f64 / 40.);
    let alpha = w.sin() / (2. * q);
    let z = 1. + alpha / a;
    let a1 = -2. * w.cos() / z;
    [
        a1,
        (1. - alpha / a) / z,
        (1. + alpha * a) / z,
        a1,
        (1. - alpha * a) / z,
        q,
    ]
}

const FILE: &str = "perimate-h9.txt";
fn guid(id: &str) -> Option<&str> {
    let g = id.strip_prefix("{0.0.0.00000000}.")?;
    apo_device::is_guid(g).then_some(g)
}
fn render(id: &str, c: &Curve) -> Option<String> {
    let g = guid(id)?;
    if !c.valid() {
        return None;
    }
    let mut out = format!(
        "# Perimate H9\r\nStage: pre-mix\r\nDevice: all\r\nIf: sizeof(regexSearch(\"{}\", tolower(deviceGuid))) > 0\r\nChannel: all\r\n",
        g[1..37].to_ascii_lowercase()
    );
    // Windows may expose 7.1 on the USB receiver. Keep center, LFE, rear
    // and side cues in the headphone pair. Stereo streams need no matrix.
    out.push_str("If: inputChannelCount == 8\r\nCopy: L=L+0.707*C+0.35*SUB+0.5*RL+0.5*SL R=R+0.707*C+0.35*SUB+0.5*RR+0.5*SR C=0*C SUB=0*SUB RL=0*RL RR=0*RR SL=0*SL SR=0*SR\r\nElseIf: inputChannelCount == 6\r\nCopy: L=L+0.707*C+0.35*SUB+0.707*RL R=R+0.707*C+0.35*SUB+0.707*RR C=0*C SUB=0*SUB RL=0*RL RR=0*RR\r\nEndIf:\r\n");
    let mut peak = |hz: f64, gain: f64, q: f64| {
        if gain != 0. {
            out += &format!("Filter: ON PK Fc {hz} Hz Gain {gain} dB Q {q}\r\n");
        }
    };
    if c.immersive {
        for (hz, gain, q) in [
            (50., 6.5, 2.3),
            (84., -11., 1.5),
            (150., 5.3, 0.45),
            (800., -5.5, 2.5),
            (1000., 4.2, 0.9),
            (1650., -4.5, 2.),
            (1800., 3., 1.8),
            (4100., -8., 4.),
            (9500., -8., 3.),
        ] {
            peak(hz, gain, q)
        }
    }
    for (hz, gain) in HZ.into_iter().zip(c.gains) {
        peak(hz, gain as f64, filter(hz, gain)[5])
    }
    let space = if c.spatial { c.width as f64 / 100. } else { 0. };
    let range = c.drc as f64 / 2.;
    out += &format!(
        "If: inputChannelCount >= 2\r\nChannel: L R\r\nVSTPlugin: Library {} Space {space} Range {range}\r\nChannel: all\r\nEndIf:\r\nEndIf:\r\nStage: post-mix capture\r\n",
        setup::PLAYBACK
    );
    Some(out)
}
fn save(id: &str, c: &Curve) -> Option<()> {
    let config = apo::config_dir();
    let main = config.join("config.txt");
    let text = fs::read_to_string(&main).ok()?;
    let output = render(id, c)?;
    let file = config.join(FILE);
    if fs::read_to_string(&file).ok().as_deref() != Some(&output) {
        store::write_atomic(&file, output.as_bytes()).ok()?;
    }
    if !text
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case(&format!("Include: {FILE}")))
    {
        use std::io::Write;
        fs::OpenOptions::new()
            .append(true)
            .open(main)
            .ok()?
            .write_all(format!("\r\nDevice: all\r\nInclude: {FILE}\r\n").as_bytes())
            .ok()?;
    }
    Some(())
}
impl Audio {
    pub fn load(id: &str) -> Option<Self> {
        let g = guid(id)?;
        if !apo_device::is_on(g) || !setup::playback_ready() {
            return None;
        }
        let path = store::default_dir().join("inzone-sound.json");
        let curve = if path.exists() {
            serde_json::from_slice::<Curve>(&fs::read(&path).ok()?).ok()?
        } else {
            let imported = std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .and_then(|p| {
                    fs::read_to_string(p.join("Sony/INZONE Hub/APO").join(format!("{g}.yaml"))).ok()
                })
                .and_then(|s| parse(&s));
            let c = imported.unwrap_or(Curve {
                width: width(),
                ..Default::default()
            });
            store::write_atomic(&path, &serde_json::to_vec_pretty(&c).ok()?).ok()?;
            c
        };
        save(id, &curve)?;
        Some(Self {
            id: id.into(),
            path,
            curve,
        })
    }
    pub fn apply(&mut self, c: &Curve) -> Result<(), &'static str> {
        if !c.valid() {
            return Err("Invalid playback settings.");
        }
        if !apo_device::is_on(guid(&self.id).ok_or("Select the Game output.")?)
            || !setup::playback_ready()
        {
            return Err("Set up the Game output again.");
        }
        save(&self.id, c).ok_or("Could not write the Game output configuration.")?;
        if store::write_atomic(&self.path, &serde_json::to_vec_pretty(c).unwrap()).is_err() {
            let _ = save(&self.id, &self.curve);
            return Err("Could not save your H9 II sound settings.");
        }
        self.curve = c.clone();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_keep_playback_preferences() {
        let mut c = Curve {
            spatial: true,
            drc: 2,
            ..Default::default()
        };
        for i in 0..PRESETS.len() {
            c.preset(i);
            assert_eq!(c.preset_index(), Some(i));
            assert!(c.valid() && c.spatial && c.drc == 2);
            assert_eq!(c.immersive, i == 4);
        }
        c.gains[9] = 13;
        assert!(!c.valid());
    }
    #[test]
    fn community_curves_only_match_in_standard_mode() {
        for i in 7..PRESETS.len() {
            let mut c = Curve::default();
            c.preset(i);
            c.immersive = true;
            assert_eq!(c.preset_index(), None);
        }
    }
    #[test]
    fn playback_scope() {
        let id = "{0.0.0.00000000}.{12345678-0000-0000-0000-000000000000}";
        let mut c = Curve {
            width: 70,
            spatial: true,
            drc: 1,
            ..Default::default()
        };
        c.gains[5] = 4;
        let t = render(id, &c).unwrap();
        assert!(t.contains("1000 Hz Gain 4 dB Q 1.98") && t.contains("Space 0.7 Range 0.5"));
        assert!(!t.contains("Sony") && !t.contains("INZONE Hub"));
        assert!(render(&id.replace("0.0.0.", "0.0.1."), &c).is_none());
        c.gains[0] = 127;
        assert!(render(id, &c).is_none());
    }
    #[test]
    fn sony_bands() {
        for (f, g, b) in [
            (31.5, 4, 1.00048336),
            (1000., 2, 1.00930721),
            (16000., 1, 1.02836038),
        ] {
            assert!((filter(f, g)[2] - b).abs() < 1e-8)
        }
        assert!(parse("wrong model").is_none());
        assert!(Audio::load("{0.0.1.00000000}.{00000000-0000-0000-0000-000000000000}").is_none());
    }
}
