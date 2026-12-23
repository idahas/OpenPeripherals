//! The sound processing of the voice changer: mono, 48 kHz, in blocks of 10 ms.
use crate::{
    eq,
    model::{Band, BandKind, Parts, VoicePreset, VoiceSettings},
};
use nnnoiseless::DenoiseState;
use std::f32::consts::TAU;

pub const RATE: u32 = 48000;
pub const BLOCK: usize = DenoiseState::FRAME_SIZE;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub preset: VoicePreset,
    /// A voice of one's own, on top of the preset.
    pub parts: Parts,
    pub pitch: i8,
    pub level: u8,
    pub denoise: bool,
    /// Evening out and a softer S, 0 to 100.
    pub compress: u8,
    pub deess: u8,
}

impl From<&VoiceSettings> for Params {
    fn from(v: &VoiceSettings) -> Self {
        Params { preset: v.preset, parts: v.parts(), pitch: v.pitch, level: v.level, denoise: v.denoise,
            compress: v.tools.compress, deess: v.tools.deess }
    }
}

struct Filter {
    k: [f32; 5],
    z: [f32; 2],
}

impl Filter {
    fn new(kind: BandKind, freq: f32) -> Self {
        Self::with_gain(kind, freq, 0.)
    }
    fn with_gain(kind: BandKind, freq: f32, gain: f32) -> Self {
        let q = if kind.has_gain() { 0.71 } else { 1.1 };
        Filter { k: eq::coefficients(&Band { on: true, kind, freq, gain, q }), z: [0.; 2] }
    }
    fn run(&mut self, x: f32) -> f32 {
        let [b0, b1, b2, a1, a2] = self.k;
        let y = b0 * x + self.z[0];
        // Fading out to nearly nothing would make the processor slow.
        let small = |v: f32| if v.abs() < 1e-15 { 0. } else { v };
        self.z = [small(b1 * x - a1 * y + self.z[1]), small(b2 * x - a2 * y)];
        y
    }
}

/// A delay line whose output can be fed back into itself.
struct Delay {
    buf: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Delay { buf: vec![0.; len], at: 0 }
    }
    fn out(&self) -> f32 {
        self.buf[self.at]
    }
    fn push(&mut self, x: f32) {
        // Values this small are silence, and slow to calculate with.
        self.buf[self.at] = if x.abs() < 1e-15 { 0. } else { x };
        self.at = (self.at + 1) % self.buf.len();
    }
}

/// Shifts pitch by reading a short buffer at another speed through two crossfaded windows.
struct Shifter {
    buf: Vec<f32>,
    at: usize,
    phase: f32,
}

const GRAIN: f32 = 2048.;

impl Shifter {
    fn new() -> Self {
        Shifter { buf: vec![0.; 8192], at: 0, phase: 0. }
    }
    fn read(&self, delay: f32) -> f32 {
        let n = self.buf.len();
        let p = (self.at + n) as f32 - delay;
        let i = p as usize;
        let f = p - i as f32;
        self.buf[i % n] * (1. - f) + self.buf[(i + 1) % n] * f
    }
    fn run(&mut self, x: f32, ratio: f32) -> f32 {
        self.buf[self.at] = x;
        let (a, b) = (self.phase, (self.phase + 0.5).fract());
        // At least one sample of delay, so the reader never overtakes the writer.
        let y = self.read(1. + a * GRAIN) * (0.5 - 0.5 * (TAU * a).cos())
            + self.read(1. + b * GRAIN) * (0.5 - 0.5 * (TAU * b).cos());
        self.at = (self.at + 1) % self.buf.len();
        self.phase = (self.phase + (1. - ratio) / GRAIN).rem_euclid(1.);
        if self.phase >= 1. {
            self.phase = 0.;
        }
        y
    }
}

/// A Schroeder reverb: parallel echoes of unrelated lengths, then diffusion.
struct Reverb {
    combs: Vec<(Delay, f32)>,
    all_pass: Vec<Delay>,
}

impl Reverb {
    fn new() -> Self {
        let comb = |n| (Delay::new(n), 0.);
        Reverb {
            combs: [1693, 1811, 1949, 2053, 2203, 2309, 2437, 2551].map(comb).into(),
            all_pass: [241, 373, 479, 607].map(Delay::new).into(),
        }
    }
    fn run(&mut self, x: f32) -> f32 {
        let mut y = 0.;
        for (d, low) in &mut self.combs {
            let o = d.out();
            *low = o * 0.7 + *low * 0.3;
            d.push(x * 0.05 + *low * 0.88);
            y += o;
        }
        for d in &mut self.all_pass {
            let o = d.out();
            d.push(y + o * 0.5);
            y = o - y * 0.5;
        }
        y
    }
}

enum Effect {
    None,
    Robot(f32),
    Radio(Filter, Filter),
    Megaphone(Filter, Filter),
    Echo(Delay),
    Cave(Box<Reverb>),
}

fn distort(x: f32, k: f32) -> f32 {
    let x = x.clamp(-1., 1.);
    (1. + k) * x / (1. + k * x.abs())
}

/// Leaves normal levels alone and rounds off peaks instead of cutting them.
pub fn limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 { x } else { (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh()).copysign(x) }
}

impl Effect {
    fn new(p: VoicePreset) -> Self {
        match p {
            VoicePreset::Robot => Self::Robot(0.),
            VoicePreset::Radio => {
                Self::Radio(Filter::new(BandKind::HighPass, 500.), Filter::new(BandKind::LowPass, 3200.))
            }
            VoicePreset::Megaphone => {
                Self::Megaphone(Filter::new(BandKind::HighPass, 700.), Filter::new(BandKind::LowPass, 3800.))
            }
            VoicePreset::Echo => Self::Echo(Delay::new((RATE as f32 * 0.28) as usize)),
            VoicePreset::Cave => Self::Cave(Box::new(Reverb::new())),
            _ => Self::None,
        }
    }
    fn run(&mut self, x: f32) -> f32 {
        match self {
            Self::None => x,
            Self::Robot(phase) => {
                *phase = (*phase + 55. / RATE as f32).fract();
                x * (TAU * *phase).sin() * 1.4
            }
            Self::Radio(high, low) => distort(low.run(high.run(x)), 8.) * 0.7,
            Self::Megaphone(high, low) => low.run(distort(high.run(x), 60.)) * 0.6,
            Self::Echo(d) => {
                let y = x + d.out();
                d.push(x + d.out() * 0.4);
                y
            }
            Self::Cave(r) => x + r.run(x) * 0.6,
        }
    }
}

/// The pieces of a voice of one's own. Each is left out while it is at zero.
struct Mix {
    /// 0 to 1, in the order of `model::PARTS`.
    a: [f32; crate::model::PARTS.len()],
    hum: f32,
    band: (Filter, Filter),
    sway: f32,
    line: Delay,
    echo: Delay,
    cave: Box<Reverb>,
    warm: Filter,
    clear: Filter,
    /// How loud the voice is, how open the gate is, and for how long it stays so.
    heard: f32,
    open: f32,
    hold: u32,
    /// For evening out: the level, slowly followed.
    level: f32,
}

const SWAY: usize = 480;

impl Mix {
    fn new(parts: Parts) -> Mix {
        let a = parts.map(|p| p.min(100) as f32 / 100.);
        Mix {
            a,
            hum: 0.,
            band: (Filter::new(BandKind::HighPass, 500.), Filter::new(BandKind::LowPass, 3200.)),
            sway: 0.,
            line: Delay::new(SWAY),
            echo: Delay::new((RATE as f32 * 0.28) as usize),
            cave: Box::new(Reverb::new()),
            warm: Filter::with_gain(BandKind::LowShelf, 220., a[6] * 9.),
            clear: Filter::with_gain(BandKind::HighShelf, 4000., a[7] * 9.),
            heard: 0.,
            open: 0.,
            hold: 0,
            level: 0.,
        }
    }

    /// Before anything else: silence between the words, and an even level.
    fn clean(&mut self, mut x: f32) -> f32 {
        let loud = x.abs();
        self.heard += (loud - self.heard) * if loud > self.heard { 0.01 } else { 0.0005 };
        if self.a[8] > 0. {
            if self.heard > 10f32.powf((-62. + self.a[8] * 32.) / 20.) {
                self.hold = RATE / 5;
            }
            self.hold = self.hold.saturating_sub(1);
            let to = if self.hold > 0 { 1. } else { 0. };
            self.open += (to - self.open) * if to > self.open { 0.01 } else { 0.0008 };
            x *= self.open;
        }
        if self.a[9] > 0. {
            self.level += (loud - self.level) * if loud > self.level { 0.004 } else { 0.0001 };
            let db = 20. * self.level.max(1e-4).log10();
            // Above -30 dB louder is held back, and all of it is raised to make up for that.
            let gain = self.a[9] * (12. - (db + 30.).max(0.) * 0.7);
            x *= 10f32.powf(gain / 20.);
        }
        x
    }

    fn colour(&mut self, mut x: f32) -> f32 {
        let blend = |dry: f32, wet: f32, a: f32| dry + (wet - dry) * a;
        let [robot, radio, grit, wobble, echo, cave, warm, clear, ..] = self.a;
        if warm > 0. {
            x = self.warm.run(x);
        }
        if clear > 0. {
            x = self.clear.run(x);
        }
        if wobble > 0. {
            self.sway = (self.sway + 5.5 / RATE as f32).fract();
            let back = 2. + (SWAY as f32 - 6.) * 0.5 * wobble * (1. - (TAU * self.sway).cos());
            self.line.push(x);
            let (whole, part) = (back as usize, back.fract());
            let read = |n: usize| self.line.buf[(self.line.at + SWAY - n) % SWAY];
            x = blend(read(whole), read(whole + 1), part);
        }
        if robot > 0. {
            self.hum = (self.hum + 55. / RATE as f32).fract();
            x = blend(x, x * (TAU * self.hum).sin() * 1.4, robot);
        }
        if radio > 0. {
            let narrow = self.band.1.run(self.band.0.run(x));
            x = blend(x, distort(narrow, 8.) * 0.7, radio);
        }
        if grit > 0. {
            x = blend(x, distort(x, 25.) * 0.5, grit);
        }
        if echo > 0. {
            let back = self.echo.out();
            self.echo.push(x + back * 0.45);
            x += back * echo;
        }
        if cave > 0. {
            x += self.cave.run(x) * cave;
        }
        x
    }
}

/// Holds back loud words and a sharp S.
struct Tools {
    high: Filter,
    low: f32,
    all: f32,
    sharp: f32,
    soft: f32,
    level: f32,
}

impl Tools {
    fn new() -> Tools {
        Tools { high: Filter::new(BandKind::HighPass, 5200.), low: 0., all: 0., sharp: 0., soft: 1., level: 0. }
    }
    fn run(&mut self, mut x: f32, compress: f32, deess: f32) -> f32 {
        if deess > 0. {
            let high = self.high.run(x);
            // The voice as a whole is followed slower, so that a sudden S stands out.
            self.all += (x.abs() - self.all) * if x.abs() > self.all { 0.004 } else { 0.0004 };
            self.sharp += (high.abs() - self.sharp) * if high.abs() > self.sharp { 0.03 } else { 0.002 };
            let over = self.sharp / (self.all * 0.35 + 0.004);
            let to = if over > 1. { 1. - deess * 0.95 * (1. - 1. / (over * over)) } else { 1. };
            self.soft += (to - self.soft) * if to < self.soft { 0.02 } else { 0.002 };
            // Split so that both halves together are exactly the voice.
            self.low += (x - self.low) * 0.367;
            if self.low.abs() < 1e-15 {
                self.low = 0.;
            }
            x = self.low + (x - self.low) * self.soft;
        }
        if compress > 0. {
            let loud = x.abs();
            // About 4 ms to react and 150 ms to let go.
            self.level += (loud - self.level) * if loud > self.level { 0.005 } else { 0.00014 };
            let db = 20. * self.level.max(1e-5).log10();
            let gain = compress * (7. - (db + 32.).max(0.) * 0.6);
            // A quiet room is not raised.
            let gain = if db < -55. { gain * ((db + 75.) / 20.).clamp(0., 1.) } else { gain };
            x *= 10f32.powf(gain / 20.);
        }
        x
    }
}

pub struct Chain {
    p: Params,
    tools: Tools,
    mix: Option<Mix>,
    denoise: Box<DenoiseState<'static>>,
    shift: Shifter,
    effect: Effect,
}

impl Chain {
    pub fn new(p: Params) -> Self {
        Chain { p, tools: Tools::new(), mix: Self::mix(p.parts), denoise: DenoiseState::new(), shift: Shifter::new(), effect: Effect::new(p.preset) }
    }

    fn mix(parts: Parts) -> Option<Mix> {
        parts.iter().any(|p| *p > 0).then(|| Mix::new(parts))
    }

    pub fn set(&mut self, p: Params) {
        if p.parts != self.p.parts {
            self.mix = Self::mix(p.parts);
        }
        if p.preset != self.p.preset {
            self.effect = Effect::new(p.preset);
        }
        self.p = p;
    }

    pub fn process(&mut self, block: &mut [f32; BLOCK]) {
        for x in block.iter_mut() {
            *x = if x.is_finite() { x.clamp(-1., 1.) } else { 0. };
        }
        if self.p.denoise {
            // This library works in the range of 16-bit audio.
            let input = block.map(|x| x * 32767.);
            self.denoise.process_frame(block, &input);
            block.iter_mut().for_each(|x| *x /= 32767.);
        }
        let (compress, deess) = (self.p.compress.min(100) as f32 / 100., self.p.deess.min(100) as f32 / 100.);
        let gain = self.p.level as f32 / 100.;
        let ratio = 2f32.powf(self.p.pitch as f32 / 12.);
        for x in block.iter_mut() {
            let mut y = self.mix.as_mut().map_or(*x, |m| m.clean(*x));
            y = self.tools.run(y, compress, deess) * gain;
            if self.p.pitch != 0 {
                y = self.shift.run(y, ratio);
            }
            y = self.effect.run(y);
            *x = limit(self.mix.as_mut().map_or(y, |m| m.colour(y)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: Params, seconds: f32, input: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut c = Chain::new(p);
        let mut out = vec![];
        for b in 0..(seconds * 100.) as usize {
            let mut block: [f32; BLOCK] = std::array::from_fn(|i| input((b * BLOCK + i) as f32 / RATE as f32));
            c.process(&mut block);
            out.extend(block);
        }
        out
    }

    fn plain(preset: VoicePreset, pitch: i8) -> Params {
        Params { preset, pitch, level: 100, denoise: false, parts: Default::default(), compress: 0, deess: 0 }
    }

    /// How strongly a frequency is present.
    fn tone(x: &[f32], f: f32) -> f32 {
        let (mut a, mut b) = (0f64, 0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = std::f64::consts::TAU * f as f64 * i as f64 / RATE as f64;
            a += v as f64 * w.cos();
            b += v as f64 * w.sin();
        }
        ((a * a + b * b).sqrt() / x.len() as f64) as f32
    }

    fn sine(f: f32) -> impl Fn(f32) -> f32 {
        move |t| 0.4 * (TAU * f * t).sin()
    }

    #[test]
    fn normal_voice_is_untouched() {
        let out = run(plain(VoicePreset::Normal, 0), 0.1, sine(300.));
        for (i, &y) in out.iter().enumerate() {
            assert!((y - sine(300.)(i as f32 / RATE as f32)).abs() < 1e-5);
        }
    }

    #[test]
    fn pitch_moves_by_an_octave() {
        for (pitch, target) in [(12, 600.), (-12, 150.)] {
            let out = run(plain(VoicePreset::Normal, pitch), 1., sine(300.));
            let near = (-25..=25).map(|d| tone(&out[9600..], target + d as f32)).fold(0., f32::max);
            assert!(near > 4. * tone(&out[9600..], 300.), "{pitch}: {near} vs {}", tone(&out[9600..], 300.));
        }
    }

    #[test]
    fn echo_repeats_after_280_ms() {
        let click = |t: f32| if t < 0.001 { 0.5 } else { 0. };
        let out = run(plain(VoicePreset::Echo, 0), 0.7, click);
        let at = (0.28 * RATE as f32) as usize;
        assert!((out[at + 10] - 0.5).abs() < 0.01);
        assert!((out[2 * at + 10] - 0.2).abs() < 0.01);
        assert!(out[at / 2].abs() < 1e-6);
    }

    #[test]
    fn every_preset_stays_in_range_and_fades_to_silence() {
        for preset in VoicePreset::ALL {
            let p = Params { level: 200, denoise: true, ..plain(preset, preset.pitch()) };
            let loud = |t: f32| if t < 1. { (TAU * 180. * t).sin().signum() } else { 0. };
            let out = run(p, 8., loud);
            assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.), "{preset:?}");
            let tail = out[out.len() - 4800..].iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 0.01, "{preset:?} still at {tail}");
        }
    }

    fn only(part: usize, amount: u8) -> Params {
        let mut p = plain(VoicePreset::Normal, 0);
        p.parts[part] = amount;
        p
    }

    fn loudness(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn every_part_does_something_and_stays_in_range() {
        let dry = run(plain(VoicePreset::Normal, 0), 1., sine(300.));
        for part in 0..crate::model::PARTS.len() {
            let out = run(only(part, 100), 1., sine(300.));
            assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.), "{part}");
            let voice = out.iter().zip(&dry).any(|(a, b)| (a - b).abs() > 0.02);
            assert!(voice, "{part} changes nothing");
        }
        let all = Params { parts: [100; 10], level: 200, denoise: true, ..plain(VoicePreset::Cave, 5) };
        let loud = |t: f32| if t < 1. { (TAU * 180. * t).sin().signum() } else { 0. };
        let out = run(all, 9., loud);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.));
        assert!(loudness(&out[out.len() - 4800..]) < 0.01);
    }

    #[test]
    fn the_gate_closes_on_a_quiet_room_only() {
        let quiet = |t: f32| 0.003 * (TAU * 200. * t).sin();
        let out = run(only(8, 60), 2., quiet);
        assert!(loudness(&out[48000..]) < 0.0001);
        let out = run(only(8, 60), 2., sine(200.));
        assert!(loudness(&out[48000..]) > 0.27);
    }

    #[test]
    fn even_brings_whispers_and_shouts_together() {
        let at = |level: f32| {
            let out = run(only(9, 100), 2., move |t| level * (TAU * 200. * t).sin());
            loudness(&out[48000..])
        };
        let (whisper, shout) = (at(0.03), at(0.8));
        assert!(shout / whisper < 8., "{} instead of 27", shout / whisper);
        assert!(whisper > 0.04, "{whisper}");
    }

    #[test]
    fn evening_out_brings_loud_and_quiet_closer() {
        let at = |level: f32| {
            let p = Params { compress: 100, ..plain(VoicePreset::Normal, 0) };
            loudness(&run(p, 2., move |t| level * (TAU * 200. * t).sin())[48000..])
        };
        let (quiet, loud, room) = (at(0.05), at(0.7), at(0.0002));
        assert!(loud / quiet < 9., "{} instead of 14", loud / quiet);
        assert!(quiet > 0.05 * 0.71 && room < 0.0003, "{quiet} {room}");
    }

    #[test]
    fn a_sharp_s_gets_softer_and_a_vowel_does_not() {
        let p = Params { deess: 100, ..plain(VoicePreset::Normal, 0) };
        let s = |t: f32| 0.3 * (TAU * 7000. * t).sin();
        let after = |f: fn(f32) -> f32| loudness(&run(p, 1., f)[24000..]) / loudness(&run(plain(VoicePreset::Normal, 0), 1., f)[24000..]);
        assert!(after(s) < 0.6, "{}", after(s));
        let vowel = after(|t| 0.3 * (TAU * 300. * t).sin());
        assert!((0.97..1.03).contains(&vowel), "{vowel}");
    }

    #[test]
    fn broken_samples_do_not_stick() {
        let mut c = Chain::new(plain(VoicePreset::Cave, 3));
        c.process(&mut [f32::NAN; BLOCK]);
        let mut block = [0.1; BLOCK];
        c.process(&mut block);
        assert!(block.iter().all(|x| x.is_finite()));
    }
}
