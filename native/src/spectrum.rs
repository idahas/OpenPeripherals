//! What is playing right now, by frequency. Listens to the output only, never to a microphone, and
//! keeps nothing.
use cpal::{
    SampleFormat, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

pub const BARS: usize = 48;
const SIZE: usize = 2048;

struct Shared {
    recent: VecDeque<f32>,
    /// Samples since the last look. Windows sends none while nothing plays.
    fresh: usize,
    failed: bool,
}

pub struct Spectrum {
    _stream: Stream,
    shared: Arc<Mutex<Shared>>,
    rate: f32,
    bars: [f32; BARS],
}

/// In place, for a length that is a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (angle * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        len *= 2;
    }
}

/// The middle of a bar: 32 Hz to 16 kHz, evenly spaced as the ten bands are.
pub fn bar_freq(i: usize) -> f32 {
    32. * 500f32.powf(i as f32 / (BARS - 1) as f32)
}

/// How high each bar is, 0 to 1, over 60 dB.
fn bars(samples: &[f32], rate: f32) -> [f32; BARS] {
    let n = samples.len();
    let mut re: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(i, x)| x * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()))
        .collect();
    let mut im = vec![0.; n];
    fft(&mut re, &mut im);
    let half = 500f32.powf(0.5 / (BARS - 1) as f32);
    std::array::from_fn(|i| {
        let bin = |f: f32| (f * n as f32 / rate).round() as usize;
        let (from, to) = (bin(bar_freq(i) / half).clamp(1, n / 2 - 1), bin(bar_freq(i) * half).clamp(1, n / 2 - 1));
        let peak = (from..=to).map(|k| re[k].hypot(im[k])).fold(0f32, f32::max) / (n as f32 / 4.);
        // Music has less in the treble; lift it so the whole range moves.
        let db = 20. * peak.max(1e-6).log10() + 3. * (bar_freq(i) / 1000.).log2();
        ((db + 62.) / 60.).clamp(0., 1.)
    })
}

impl Spectrum {
    pub fn start() -> Option<Spectrum> {
        let d = cpal::default_host().default_output_device()?;
        let config = d.default_output_config().ok()?;
        if config.sample_format() != SampleFormat::F32 {
            return None;
        }
        let (channels, rate) = (config.channels().max(1) as usize, config.sample_rate() as f32);
        let shared = Arc::new(Mutex::new(Shared { recent: VecDeque::from(vec![0.; SIZE]), fresh: 0, failed: false }));
        let (to, failed) = (shared.clone(), shared.clone());
        // An input made from an output device is what that device plays.
        let stream = d
            .build_input_stream(
                config.config(),
                move |data: &[f32], _: &_| {
                    let Ok(mut s) = to.lock() else { return };
                    for f in data.chunks_exact(channels) {
                        s.recent.push_back(f.iter().sum::<f32>() / channels as f32);
                    }
                    s.fresh += data.len() / channels;
                    let extra = s.recent.len().saturating_sub(SIZE);
                    s.recent.drain(..extra);
                },
                move |e| {
                    // Windows also reports things here that end nothing.
                    if crate::voice::fatal(&e)
                        && let Ok(mut s) = failed.lock()
                    {
                        s.failed = true;
                    }
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Spectrum { _stream: stream, shared, rate, bars: [0.; BARS] })
    }

    /// The bars as they are now, falling slowly. `None` if the output went away.
    pub fn look(&mut self) -> Option<&[f32; BARS]> {
        let samples = {
            let mut s = self.shared.lock().ok()?;
            if s.failed {
                return None;
            }
            (std::mem::take(&mut s.fresh) > 0).then(|| s.recent.iter().copied().collect::<Vec<_>>())
        };
        let now = samples.map_or([0.; BARS], |s| bars(&s, self.rate));
        for (old, new) in self.bars.iter_mut().zip(now) {
            *old = if new > *old { *old + (new - *old) * 0.6 } else { (*old - 0.035).max(new) };
        }
        Some(&self.bars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "listens to what this computer plays"]
    fn hears_the_output() {
        let mut s = Spectrum::start().expect("no output to listen to");
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let fresh = s.shared.lock().unwrap().fresh;
            let top = s.look().unwrap().iter().copied().fold(0f32, f32::max);
            println!("{fresh} samples, highest bar {top:.2}");
        }
    }

    #[test]
    fn a_tone_is_the_highest_bar() {
        for hz in [100., 1000., 8000.] {
            let s: Vec<f32> = (0..SIZE).map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / 48000.).sin()).collect();
            let b = bars(&s, 48000.);
            let top = (0..BARS).max_by(|&x, &y| b[x].total_cmp(&b[y])).unwrap();
            assert!((bar_freq(top) / hz).log2().abs() < 0.25, "{hz}: {}", bar_freq(top));
        }
        assert_eq!(bars(&[0.; SIZE], 48000.), [0.; BARS]);
    }
}
