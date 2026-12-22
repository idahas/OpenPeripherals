//! Changing the sample rate, for the voice add-on and for hearing yourself.
/// Converts between sample rates, one sample at a time, by straight lines between samples.
pub struct Resampler {
    step: f64,
    pos: f64,
    last: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Resampler { step: from as f64 / to as f64, pos: 0., last: 0. }
    }
    pub fn push(&mut self, x: f32, mut out: impl FnMut(f32)) {
        while self.pos < 1. {
            out(self.last + (x - self.last) * self.pos as f32);
            self.pos += self.step;
        }
        self.pos -= 1.;
        self.last = x;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn resampling_keeps_length_and_tone() {
        for (from, to) in [(44100, 48000), (48000, 44100), (48000, 48000), (16000, 48000)] {
            let mut r = Resampler::new(from, to);
            let mut out = vec![];
            for i in 0..from {
                r.push((TAU * 440. * i as f32 / from as f32).sin(), |y| out.push(y));
            }
            assert!(out.len().abs_diff(to as usize) <= 2, "{from} to {to}: {}", out.len());
            let crossings = out.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
            assert!(crossings.abs_diff(440) <= 2);
        }
    }
}
