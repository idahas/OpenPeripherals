//! The sound processing of the voice changer: mono, 48 kHz, in blocks of 10 ms.
use crate::{
    eq,
    model::{Band, BandKind, VoicePreset, VoiceSettings},
};
use nnnoiseless::DenoiseState;
use std::f32::consts::TAU;

pub const RATE: u32 = 48000;
pub const BLOCK: usize = DenoiseState::FRAME_SIZE;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub preset: VoicePreset,
    pub pitch: i8,
    pub level: u8,
    pub denoise: bool,
}

impl From<&VoiceSettings> for Params {
    fn from(v: &VoiceSettings) -> Self {
        Params { preset: v.preset, pitch: v.pitch, level: v.level, denoise: v.denoise }
    }
}

struct Filter {
    k: [f32; 5],
    z: [f32; 2],
}

impl Filter {
    fn new(kind: BandKind, freq: f32) -> Self {
        Filter { k: eq::coefficients(&Band { on: true, kind, freq, gain: 0., q: 1.1 }), z: [0.; 2] }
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
fn limit(x: f32) -> f32 {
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

pub struct Chain {
    p: Params,
    denoise: Box<DenoiseState<'static>>,
    shift: Shifter,
    effect: Effect,
}

impl Chain {
    pub fn new(p: Params) -> Self {
        Chain { p, denoise: DenoiseState::new(), shift: Shifter::new(), effect: Effect::new(p.preset) }
    }

    pub fn set(&mut self, p: Params) {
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
        let gain = self.p.level as f32 / 100.;
        let ratio = 2f32.powf(self.p.pitch as f32 / 12.);
        for x in block.iter_mut() {
            let mut y = *x * gain;
            if self.p.pitch != 0 {
                y = self.shift.run(y, ratio);
            }
            *x = limit(self.effect.run(y));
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
        Params { preset, pitch, level: 100, denoise: false }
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

    #[test]
    fn broken_samples_do_not_stick() {
        let mut c = Chain::new(plain(VoicePreset::Cave, 3));
        c.process(&mut [f32::NAN; BLOCK]);
        let mut block = [0.1; BLOCK];
        c.process(&mut block);
        assert!(block.iter().all(|x| x.is_finite()));
    }
}
