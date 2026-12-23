//! Light that follows the sound: brighter with the bass, and slowly through the colours unless one
//! is chosen.
use crate::spectrum::{BARS, bar_freq};

/// The light between two beats. Bright enough that a lamp never seems to be off.
const REST: f32 = 0.35;
/// So many looks without any sound, and the light is steady again.
const QUIET: u32 = 30;

#[derive(Default)]
pub struct Pulse {
    /// The bass of the last seconds. What stands out from it is a beat.
    usual: f32,
    level: f32,
    quiet: u32,
    /// 0 to 1.
    hue: f32,
}

fn rainbow(hue: f32) -> [f32; 3] {
    [0., 1. / 3., 2. / 3.].map(|at| {
        let far = ((hue - at + 0.5).rem_euclid(1.) - 0.5).abs() * 6.;
        (2. - far).clamp(0., 1.) * 255.
    })
}

impl Pulse {
    /// Twenty times a second.
    pub fn step(&mut self, bars: &[f32; BARS], colour: Option<[u8; 3]>) -> [u8; 3] {
        let bass: Vec<f32> = bars.iter().enumerate().filter(|(i, _)| bar_freq(*i) < 160.).map(|(_, b)| *b).collect();
        let bass = bass.iter().sum::<f32>() / bass.len().max(1) as f32;
        let beat = ((bass - self.usual) * 5. + bass * 0.45).clamp(0., 1.);
        self.usual += (bass - self.usual) * 0.05;
        self.level = beat.max(self.level * 0.82);
        if self.level < 0.01 {
            self.level = 0.;
        }
        if bars.iter().any(|b| *b > 0.) {
            self.hue = (self.hue + 0.002 + self.level * 0.008).fract();
        }
        self.quiet = if bars.iter().any(|b| *b > 0.01) { 0 } else { self.quiet + 1 };
        let light = if self.quiet > QUIET { 1. } else { REST + (1. - REST) * self.level };
        colour.map_or_else(|| rainbow(self.hue), |c| c.map(f32::from)).map(|v| (v * light).round() as u8)
    }
}

/// Coarser, for a headset that gets every change by radio.
pub fn coarse(c: [u8; 3]) -> [u8; 3] {
    c.map(|v| ((v as u16 + 12) / 24 * 24).min(255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_flash_and_silence_rests() {
        let mut p = Pulse::default();
        let at = |bass: f32| std::array::from_fn(|i| if bar_freq(i) < 160. { bass } else { 0.2 * bass });
        let red = Some([200, 0, 0]);
        (0..100).for_each(|_| { p.step(&at(0.4), red); });
        let steady = p.step(&at(0.4), red)[0];
        let beat = p.step(&at(0.7), red)[0];
        assert!(beat > 190 && (70..120).contains(&steady), "{steady} {beat}");
        (0..100).for_each(|_| { p.step(&at(0.), red); });
        assert_eq!(p.step(&at(0.), red), [200, 0, 0], "without sound the light is steady");
        let a = p.step(&at(0.), None);
        assert_eq!(p.step(&at(0.), None), a, "nothing moves in silence");
        (0..60).for_each(|_| { p.step(&at(0.5), None); });
        assert_ne!(p.step(&at(0.), None), a);
    }

    #[test]
    fn the_rainbow_goes_round() {
        assert_eq!(rainbow(0.).map(f32::round), [255., 0., 0.]);
        assert!(rainbow(1. / 3.)[1] > 254. && rainbow(2. / 3.)[2] > 254.);
        assert_eq!(coarse([255, 11, 12]), [255, 0, 24]);
    }
}
