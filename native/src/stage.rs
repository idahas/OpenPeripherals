//! Everything that moves on the Stage: the curve, its points, the light and the voice wave.
use crate::{
    eq,
    model::{Effect, EqState, Light, VoicePreset},
};
use std::fmt::Write;

pub const WIDTH: f32 = 1080.;
/// Height of 0 dB, and pixels per dB.
pub const BASE: f32 = 330.;
/// How far the line goes on beside the stage.
const BEYOND: f32 = 4000.;
pub const SCALE: f32 = 14.;
const FIRST: f32 = 90.;
const STEP: f32 = 100.;
const POINTS: usize = 136;
/// Light of a headset without lighting.
const NEUTRAL: ([f32; 3], f32) = ([143., 208., 205.], 0.6);

pub fn x_of(freq: f32) -> f32 {
    FIRST + STEP * eq::position(freq)
}

pub fn freq_at(x: f32) -> f32 {
    eq::freq_at((x - FIRST) / STEP)
}

pub struct Target<'a> {
    pub eq: &'a EqState,
    pub light: Option<Light>,
    /// Set on the Voice page: the preset, and the microphone level while it is running.
    pub voice: Option<(VoicePreset, Option<f32>)>,
    pub still: bool,
}

/// How often the scene needs a new picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Still,
    /// Only the light changes, slowly.
    Slow,
    Fast,
}

#[derive(Clone, Copy, Default)]
struct Spring {
    at: f32,
    speed: f32,
}

impl Spring {
    fn step(&mut self, target: f32, still: bool) {
        if still {
            *self = Spring { at: target, speed: 0. };
            return;
        }
        self.speed = (self.speed + (target - self.at) * 0.09) * 0.76;
        self.at += self.speed;
        if (target - self.at).abs() < 0.004 && self.speed.abs() < 0.004 {
            *self = Spring { at: target, speed: 0. };
        }
    }
}

pub struct Scene {
    curve: [Spring; POINTS],
    nodes: [(Spring, Spring); 10],
    light: [f32; 3],
    glow: f32,
    wave: f32,
    level: f32,
    time: f32,
    goal: [f32; POINTS],
    shown: Option<EqState>,
    trim: [i8;10],
}

impl Default for Scene {
    fn default() -> Self {
        Scene {
            curve: [Spring::default(); POINTS],
            nodes: std::array::from_fn(|i| (Spring { at: FIRST + STEP * i as f32, speed: 0. }, Spring::default())),
            light: NEUTRAL.0,
            glow: 0.,
            wave: 0.,
            level: 0.,
            time: 0.,
            goal: [0.; POINTS],
            shown: None,
            trim: [0;10],
        }
    }
}

fn hue(h: f32) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h / 30.) % 12.;
        255. * (0.66 - 0.34 * (k - 3.).min(9. - k).clamp(-1., 1.))
    };
    [f(0.), f(8.), f(4.)]
}

impl Scene {
    /// Advance by a number of 60 Hz frames.
    pub fn step(&mut self, frames: u32, t: &Target) -> Pace {
        self.step_trimmed(frames, t, [0;10])
    }

    pub fn step_trimmed(&mut self, frames: u32, t: &Target, trim:[i8;10]) -> Pace {
        let mut pace = Pace::Still;
        if self.shown.as_ref() != Some(t.eq) || trim != self.trim {
            self.trim = trim;
            let extra = trim.map(f32::from);
            self.goal = std::array::from_fn(|i| {
                let x = i as f32 * 8.;
                (eq::response(t.eq, freq_at(x)) + eq::spline(&extra,(x-FIRST)/STEP)).clamp(-15.,15.)
            });
            self.shown = Some(t.eq.clone());
        }
        for _ in 0..frames {
            self.time = (self.time + 1. / 60.) % 3600.;
            let s = self.time;
            for (c, &g) in self.curve.iter_mut().zip(&self.goal) {
                c.step(g, t.still);
            }
            for ((x, y), b) in self.nodes.iter_mut().zip(&t.eq.bands) {
                x.step(x_of(b.freq), t.still);
                y.step(if b.kind.has_gain() { b.gain } else { 0. }, t.still);
            }
            let (colour, glow) = match t.light {
                None => NEUTRAL,
                Some(l) => {
                    let bright = 0.35 + 0.65 * l.brightness as f32 / 100.;
                    // The demo breathes at the speed the headset was given.
                    let rate = std::f32::consts::TAU * 1000. / l.period_ms.max(500) as f32;
                    match l.effect {
                        Effect::Off => (l.color.map(f32::from), 0.),
                        Effect::Cycle if !t.still => (hue(s * rate.to_degrees() % 360.), bright),
                        Effect::Breathing if !t.still => {
                            (l.color.map(f32::from), bright * (0.62 + 0.38 * (s * rate).sin()))
                        }
                        _ => (l.color.map(f32::from), bright),
                    }
                }
            };
            let toward = |from: &mut f32, to: f32, speed: f32| *from += (to - *from) * if t.still { 1. } else { speed };
            for (a, b) in self.light.iter_mut().zip(colour) {
                toward(a, b, 0.1);
            }
            toward(&mut self.glow, glow, 0.12);
            toward(&mut self.wave, t.voice.is_some() as u8 as f32, 0.08);
            toward(&mut self.level, t.voice.and_then(|v| v.1).unwrap_or(0.), 0.3);
            let shifting = self.light.iter().zip(colour).any(|(a, b)| (a - b).abs() > 0.5) || (self.glow - glow).abs() > 0.002;
            let alive = !t.still && t.light.is_some_and(|l| matches!(l.effect, Effect::Breathing | Effect::Cycle));
            let springs = self.curve.iter().chain(self.nodes.iter().flat_map(|(x, y)| [x, y]));
            let moving = springs.into_iter().any(|s| s.speed != 0.);
            let wave = self.wave > 0.002 && !(t.still && t.voice.is_none_or(|v| v.1.is_none()));
            pace = match () {
                _ if moving || wave || (shifting && !alive) => Pace::Fast,
                _ if alive => Pace::Slow,
                _ => Pace::Still,
            };
        }
        pace
    }

    pub fn colour(&self) -> [u8; 3] {
        self.light.map(|v| v.round().clamp(0., 255.) as u8)
    }

    /// Rounded, so that tiny steps do not redraw the window.
    pub fn glow(&self) -> f32 {
        (self.glow * 200.).round() / 200.
    }

    pub fn node(&self, i: usize) -> (f32, f32) {
        let (x, y) = &self.nodes[i];
        (x.at, BASE - y.at * SCALE)
    }

    pub fn speaker_node(&self, i:usize) -> (f32,f32) {
        let x = FIRST + STEP * i as f32;
        let idx = (x / 8.) as usize;
        let db = self.curve[idx].at + (x / 8.).fract() * (self.curve[idx+1].at-self.curve[idx].at);
        (x,BASE-db*SCALE)
    }

    /// The curve as path commands: the line, and the filled shape below it. Both go on past the
    /// stage, so that they reach the edges of a window with another shape.
    pub fn paths(&self, t: &Target) -> (String, String) {
        let mut line = String::with_capacity(POINTS * 12);
        let s = self.time;
        let level = |c: Option<&Spring>| BASE - c.map_or(0., |c| c.at) * SCALE * (1. - self.wave);
        let _ = write!(line, "M{} {:.1}", -BEYOND, level(self.curve.first()));
        for (i, c) in self.curve.iter().enumerate() {
            let x = i as f32 * 8.;
            let mut y = BASE - c.at * SCALE * (1. - self.wave);
            if self.wave > 0.002 {
                let (preset, level) = t.voice.unwrap_or_default();
                let shape = match preset {
                    VoicePreset::Robot => (x * 0.05 + s * 4.).sin().signum() * 0.6,
                    p => {
                        let k = match p {
                            VoicePreset::Deep => -0.014,
                            VoicePreset::Chipmunk => 0.04,
                            VoicePreset::Radio => 0.02,
                            VoicePreset::Megaphone => 0.01,
                            VoicePreset::Cave => -0.01,
                            _ => 0.,
                        };
                        (x * (0.03 + k) + s * 5.).sin() * 0.7 + (x * 0.071 - s * 3.2).sin() * 0.4
                    }
                };
                let strength = match level {
                    Some(_) => 0.08 + 1.1 * self.level.sqrt(),
                    None if t.still => 0.6,
                    None => 0.6 + 0.4 * (s * 2.3).sin(),
                };
                y -= shape * strength * 95. * (-((x - 540.) / 260.).powi(2)).exp() * self.wave;
            }
            let _ = write!(line, "L{x} {y:.1}");
        }
        let _ = write!(line, "L{} {:.1}", WIDTH + BEYOND, level(self.curve.last()));
        let area = format!("{line}L{} {BASE}L{} {BASE}Z", WIDTH + BEYOND, -BEYOND);
        (line, area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(t: &Target) -> Scene {
        let mut s = Scene::default();
        s.step(400, t);
        s
    }

    #[test]
    fn curve_and_points_settle_on_the_equalizer() {
        let e = EqState::from_gains("x", &[-5., -4., -2., 0., 1., 2., 4., 6., 4., 2.]);
        let s = settle(&Target { eq: &e, light: None, voice: None, still: false });
        assert_eq!(s.node(0), (90., BASE + 70.));
        let (x, y) = s.node(7);
        assert_eq!((x, y), (790., BASE - 84.));
        // The line passes through the point.
        let near = s.curve[(790f32 / 8.).round() as usize].at;
        assert!((near - 6.).abs() < 0.15, "{near}");
    }

    #[test]
    fn x_and_frequency_agree() {
        for f in [20., 32., 100., 125., 1000., 3333., 16000., 20000.] {
            assert!((freq_at(x_of(f)) / f - 1.).abs() < 0.001, "{f}");
        }
    }

    #[test]
    fn rests_when_nothing_moves() {
        let e = EqState::from_gains("x", &[6.; 10]);
        let mut t = Target { eq: &e, light: None, voice: None, still: false };
        let mut s = Scene::default();
        assert_eq!(s.step(1, &t), Pace::Fast);
        assert_eq!(s.step(600, &t), Pace::Still);
        t.light = Some(Light::default());
        s.step(600, &t);
        assert_eq!(s.step(1, &t), Pace::Slow);
        t.voice = Some((VoicePreset::Normal, None));
        assert_eq!(s.step(1, &t), Pace::Fast);
        t.still = true;
        assert_eq!(s.step(2, &t), Pace::Still);
    }

    #[test]
    fn reduced_motion_stands_still() {
        let e = EqState::default();
        let t = Target { eq: &e, light: Some(Light::default()), voice: None, still: true };
        let mut s = Scene::default();
        s.step(1, &t);
        let before = (s.glow(), s.colour(), s.paths(&t));
        s.step(30, &t);
        assert_eq!(before, (s.glow(), s.colour(), s.paths(&t)));
        assert_eq!(s.colour(), [0xff, 0xb0, 0x2e]);
    }
}
