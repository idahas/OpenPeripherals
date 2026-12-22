//! Equalizer maths. Filters are the usual RBJ biquads, the same ones Equalizer APO uses.
use crate::model::{Band, BandKind, DEFAULT_Q, EqState, FREQS, MAX_GAIN};
use std::f32::consts::PI;

const RATE: f32 = 48000.;

/// True if the bands are a plain ten-band graphic equalizer, which headsets can store as is.
/// A band with a width of its own needs real filters.
pub fn is_graphic(eq: &EqState) -> bool {
    !eq.filters
        && eq.bands.len() == 10
        && eq.bands.iter().zip(FREQS).all(|(b, f)| {
            b.kind == BandKind::Peak && (b.freq / f - 1.).abs() < 0.05 && (b.q - DEFAULT_Q).abs() < 0.005
        })
}

pub(crate) fn coefficients(b: &Band) -> [f32; 5] {
    let a = 10f32.powf(b.gain / 40.);
    let w = 2. * PI * b.freq / RATE;
    let (c, al) = (w.cos(), w.sin() / (2. * b.q.max(0.05)));
    let sq = 2. * a.sqrt() * al;
    let (b0, b1, b2, a0, a1, a2) = match b.kind {
        BandKind::Peak => (1. + al * a, -2. * c, 1. - al * a, 1. + al / a, -2. * c, 1. - al / a),
        BandKind::LowShelf => (
            a * ((a + 1.) - (a - 1.) * c + sq),
            2. * a * ((a - 1.) - (a + 1.) * c),
            a * ((a + 1.) - (a - 1.) * c - sq),
            (a + 1.) + (a - 1.) * c + sq,
            -2. * ((a - 1.) + (a + 1.) * c),
            (a + 1.) + (a - 1.) * c - sq,
        ),
        BandKind::HighShelf => (
            a * ((a + 1.) + (a - 1.) * c + sq),
            -2. * a * ((a - 1.) + (a + 1.) * c),
            a * ((a + 1.) + (a - 1.) * c - sq),
            (a + 1.) - (a - 1.) * c + sq,
            2. * ((a - 1.) - (a + 1.) * c),
            (a + 1.) - (a - 1.) * c - sq,
        ),
        BandKind::LowPass => ((1. - c) / 2., 1. - c, (1. - c) / 2., 1. + al, -2. * c, 1. - al),
        BandKind::HighPass => ((1. + c) / 2., -(1. + c), (1. + c) / 2., 1. + al, -2. * c, 1. - al),
        BandKind::Notch => (1., -2. * c, 1., 1. + al, -2. * c, 1. - al),
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

fn magnitude(k: &[f32; 5], f: f32) -> f32 {
    // f64: at low frequencies the terms nearly cancel and f32 is visibly noisy.
    let w = 2. * std::f64::consts::PI * f as f64 / RATE as f64;
    let (c1, c2) = (w.cos(), (2. * w).cos());
    let [b0, b1, b2, a1, a2] = k.map(f64::from);
    let n = b0 * b0 + b1 * b1 + b2 * b2 + 2. * (b0 * b1 + b1 * b2) * c1 + 2. * b0 * b2 * c2;
    let d = 1. + a1 * a1 + a2 * a2 + 2. * (a1 + a1 * a2) * c1 + 2. * a2 * c2;
    (10. * (n.max(1e-9) / d.max(1e-9)).log10()) as f32
}

/// Place of a frequency on the scale where the ten bands are evenly spaced, 0 to 9.
/// Below and above the bands it goes on in octaves.
pub fn position(f: f32) -> f32 {
    let i = FREQS.iter().rposition(|&x| x <= f).unwrap_or(0);
    if i == 9 || f < FREQS[0] { i as f32 + (f / FREQS[i]).log2() } else { i as f32 + (f / FREQS[i]).ln() / (FREQS[i + 1] / FREQS[i]).ln() }
}

/// The frequency at such a place.
pub fn freq_at(x: f32) -> f32 {
    if x <= 0. {
        return FREQS[0] * 2f32.powf(x);
    }
    if x >= 9. {
        return FREQS[9] * 2f32.powf(x - 9.);
    }
    let i = x as usize;
    FREQS[i] * (FREQS[i + 1] / FREQS[i]).powf(x - i as f32)
}

/// A smooth curve through ten gains; `x` runs from 0 (first band) to 9 (last band).
pub fn spline(g: &[f32; 10], x: f32) -> f32 {
    if x <= 0. {
        return g[0];
    }
    if x >= 9. {
        return g[9];
    }
    let i = (x as usize).min(8);
    let t = x - i as f32;
    let at = |j: isize| g[j.clamp(0, 9) as usize];
    let (a, p, q, z) = (at(i as isize - 1), g[i], g[i + 1], at(i as isize + 2));
    0.5 * (2. * p + (q - a) * t + (2. * a - 5. * p + 4. * q - z) * t * t + (3. * p - a - 3. * q + z) * t * t * t)
}

/// Gain in dB at a frequency, without the preamp and whether or not the equalizer is on.
pub fn response(eq: &EqState, f: f32) -> f32 {
    if is_graphic(eq) {
        let mut g = [0.; 10];
        for (g, b) in g.iter_mut().zip(&eq.bands) {
            *g = if b.on { b.gain } else { 0. };
        }
        let x = position(f);
        return spline(&g, x);
    }
    eq.bands
        .iter()
        .filter(|b| b.on && (!b.kind.has_gain() || b.gain != 0.))
        .map(|b| magnitude(&coefficients(b), f))
        .sum()
}

/// The preamp that keeps the loudest point at 0 dB, so boosts do not distort.
pub fn auto_preamp(eq: &EqState) -> f32 {
    let max = (0..=300).map(|i| response(eq, 20. * 1000f32.powf(i as f32 / 300.))).fold(0f32, f32::max);
    0. - (max * 10.).ceil() / 10.
}

pub fn preamp(eq: &EqState) -> f32 {
    if eq.auto_preamp { auto_preamp(eq) } else { eq.preamp }
}

/// Whole-dB gains for the bands a headset has. Zero while the equalizer is off.
pub fn gains_at(eq: &EqState, freqs: &[f32]) -> Vec<i8> {
    freqs
        .iter()
        .map(|&f| if eq.on { response(eq, f).clamp(-MAX_GAIN, MAX_GAIN).round() as i8 } else { 0 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(bands: Vec<Band>) -> EqState {
        let mut e = EqState { bands, ..EqState::default() };
        e.sanitize();
        e
    }

    #[test]
    fn peak_reaches_its_gain_at_its_centre() {
        let e = with(vec![Band { freq: 900., gain: 6., q: 1., ..Band::default() }]);
        assert!((response(&e, 900.) - 6.).abs() < 0.05);
        assert!(response(&e, 12000.).abs() < 0.3);
    }

    #[test]
    fn shelves_and_passes_go_the_right_way() {
        let low = with(vec![Band { kind: BandKind::LowShelf, freq: 100., gain: 6., q: 0.7, ..Band::default() }]);
        assert!(response(&low, 20.) > 5.5 && response(&low, 5000.).abs() < 0.1);
        let high = with(vec![Band { kind: BandKind::HighShelf, freq: 5000., gain: -6., q: 0.7, ..Band::default() }]);
        assert!(response(&high, 18000.) < -5.5 && response(&high, 100.).abs() < 0.1);
        let hp = with(vec![Band { kind: BandKind::HighPass, freq: 200., q: 0.7, ..Band::default() }]);
        assert!(response(&hp, 30.) < -25.);
    }

    #[test]
    fn auto_preamp_cancels_the_loudest_point() {
        let e = EqState::from_gains("x", &[0., 0., 8., 0., 0., 0., 0., 0., 0., 0.]);
        let p = auto_preamp(&e);
        assert!((-9.0..=-8.0).contains(&p), "{p}");
        assert_eq!(auto_preamp(&EqState::default()), 0.);
    }

    #[test]
    fn graphic_gains_reach_the_headset_unchanged() {
        let e = EqState::from_gains("x", &[-12., -4., -2., 0., 1., 2., 4., 6., 4., 12.]);
        assert_eq!(gains_at(&e, &FREQS), [-12, -4, -2, 0, 1, 2, 4, 6, 4, 12]);
        assert_eq!(gains_at(&EqState { on: false, ..e }, &FREQS), [0; 10]);
    }

    #[test]
    fn width_changes_the_curve_of_a_standard_band() {
        let at = |q| {
            let mut e = EqState::from_gains("x", &[0., 0., 0., 0., 0., 6., 0., 0., 0., 0.]);
            e.bands[5].q = q;
            assert!((response(&e, 1000.) - 6.).abs() < 0.05);
            response(&e, 1400.)
        };
        assert!(at(0.3) > at(DEFAULT_Q) + 1. && at(DEFAULT_Q) > at(10.) + 1.);
    }

    #[test]
    fn other_filters_are_sampled_and_limited() {
        let shelf = |freq| Band { kind: BandKind::LowShelf, freq, gain: 12., q: 0.7, ..Band::default() };
        let g = gains_at(&with(vec![shelf(200.), shelf(220.)]), &FREQS);
        assert_eq!((g[0], g[9]), (12, 0));
    }
}
