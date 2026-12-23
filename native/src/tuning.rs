//! Offline speech calibration and audition. Audio is owned by the open dialog.
use crate::{
    dsp, endpoint_fx, eq,
    model::{EndpointFx, VoicePreset},
};
use std::sync::Arc;

pub const RATE: usize = 48000;
pub const QUIET: usize = 5 * RATE;
pub const TOTAL: usize = QUIET + 8 * RATE;

pub struct Take {
    pub fx: EndpointFx,
    pub original: Arc<[f32]>,
    pub preview: Arc<[f32]>,
    pub noise_db: i32,
    pub voice_db: i32,
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
}

fn db(x: f32) -> i32 {
    (20. * x.max(0.00001).log10()).round() as i32
}

fn render(voice: &[f32], fx: &EndpointFx) -> Vec<f32> {
    let curve = endpoint_fx::voice_eq(fx.tone);
    let scale = 10f32.powf(eq::preamp(&curve) / 20.);
    let mut samples: Vec<_> = voice.iter().map(|x| x * scale).collect();
    for band in &curve.bands {
        let [b0, b1, b2, a1, a2] = eq::coefficients(band);
        let (mut z1, mut z2) = (0., 0.);
        for x in &mut samples {
            let y = b0 * *x + z1;
            z1 = b1 * *x - a1 * y + z2;
            z2 = b2 * *x - a2 * y;
            *x = y;
        }
    }
    let mut chain = dsp::Chain::new(dsp::Params {
        preset: VoicePreset::Normal,
        parts: Default::default(),
        compress: 0,
        deess: 0,
        pitch: 0,
        denoise: fx.denoise,
        level: fx.voice_level.unwrap_or(100),
    });
    for block in samples.chunks_exact_mut(dsp::BLOCK) {
        chain.process(block.try_into().unwrap());
    }
    samples
}

/// How a short recording of someone talking was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Silent,
    Distorted,
    Quiet,
    Noisy,
    Good,
}

impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Verdict::Silent => "Nothing was heard. Check the mute button of the microphone and talk during the test.",
            Verdict::Distorted => "Too loud: it distorts. Turn the level down a little.",
            Verdict::Quiet => "Rather quiet. Turn the level up or move closer.",
            Verdict::Noisy => "Good level, but the room is loud. Try the noise gate.",
            Verdict::Good => "Sounds good: clear, and loud enough.",
        }
    }
}

/// The loudest fifth counts as talking and the quietest tenth as the room, so pauses do no harm.
pub fn judge(samples: &[f32]) -> Verdict {
    // The first moment is the device starting.
    let samples = samples.get(RATE / 4..).unwrap_or_default();
    let mut frames: Vec<f32> = samples.chunks_exact(960).map(rms).collect();
    frames.sort_by(f32::total_cmp);
    let at = |part: usize| frames.get(frames.len() * part / 10).copied().map_or(-100, db);
    let (room, voice) = (at(1), at(8));
    if samples.iter().filter(|x| x.abs() >= 0.995).count() > 10 {
        Verdict::Distorted
    } else if voice < -55 {
        Verdict::Silent
    } else if voice < -36 {
        Verdict::Quiet
    } else if room > -50 && voice - room < 15 {
        Verdict::Noisy
    } else {
        Verdict::Good
    }
}

pub fn analyze(samples: &[f32]) -> Result<Take, String> {
    if samples.len() != TOTAL || !samples.iter().all(|v| v.is_finite()) {
        return Err("The recording was interrupted. Try again.".into());
    }
    // Ignore device start-up and use a robust room baseline. Allow one second
    // for the change of prompt before measuring speech.
    let mut noise: Vec<_> = samples[RATE / 2..QUIET]
        .chunks_exact(960)
        .map(rms)
        .collect();
    noise.sort_by(f32::total_cmp);
    let floor = noise[noise.len() / 2];
    let speech = &samples[QUIET + RATE..];
    if speech.iter().filter(|x| x.abs() >= 0.995).count() > 10 {
        return Err("The microphone clipped. Lower the input level and try again.".into());
    }
    let mut active = Vec::new();
    let mut energy = [0f64; 3];
    let (mut low, mut body) = (0f32, 0f32);
    for frame in speech.chunks_exact(960) {
        let power = rms(frame);
        let loud = power > (floor * 3.).max(0.003);
        if loud {
            active.push(power);
        }
        for &v in frame {
            // One-pole splits at approximately 180 Hz and 3.5 kHz at 48 kHz.
            low += 0.0233 * (v - low);
            body += 0.3675 * (v - body);
            if loud {
                for (e, x) in energy.iter_mut().zip([low, body - low, v - body]) {
                    *e += (x as f64).powi(2);
                }
            }
        }
    }
    if active.len() < 60 {
        return Err(
            "Too little clear speech. Check mute, move closer and read the full sentence.".into(),
        );
    }
    active.sort_by(f32::total_cmp);
    let typical = active[active.len() * 3 / 4];
    let [bass, mid, air] = energy;
    let ratio = bass / mid.max(1e-10);
    let brightness = air / mid.max(1e-10);
    let tone = [
        if ratio > 1.0 {
            -3
        } else if ratio < 0.08 {
            1
        } else {
            -1
        },
        if ratio > 0.6 { 2 } else { 1 },
        if brightness < 0.035 {
            2
        } else if brightness > 0.35 {
            -2
        } else {
            0
        },
    ];
    let peak = speech.iter().fold(0f32, |p, x| p.max(x.abs()));
    let gain = (0.1 / typical).min(0.8 / peak).clamp(0.6, 1.5);
    let fx = EndpointFx {
        tone,
        voice_level: Some((gain * 100.).round() as u8),
        denoise: floor > 0.001 && typical / floor < 32.,
        ..Default::default()
    };
    Ok(Take {
        preview: render(speech, &fx).into(),
        original: speech.into(),
        fx,
        noise_db: db(floor),
        voice_db: db(typical),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_test_recording_gets_the_right_advice() {
        // Half a second of talking, half a second of pause.
        let talk = |noise: f32, volume: f32| -> Vec<f32> {
            (0..5 * RATE)
                .map(|i| {
                    let t = i as f32 * std::f32::consts::TAU / RATE as f32;
                    let on = if i / (RATE / 2) % 2 == 0 { volume } else { 0. };
                    (noise * (t * 120.).sin() + on * (t * 300.).sin()).clamp(-1., 1.)
                })
                .collect()
        };
        for (noise, volume, want) in [
            (0.0005, 0.2, Verdict::Good),
            (0., 0.2, Verdict::Good),
            (0.0005, 0.01, Verdict::Quiet),
            (0.05, 0.1, Verdict::Noisy),
            (0.0005, 1.5, Verdict::Distorted),
            (0.0005, 0., Verdict::Silent),
        ] {
            assert_eq!(judge(&talk(noise, volume)), want, "{noise} {volume}");
        }
        assert_eq!(judge(&[]), Verdict::Silent);
    }

    fn signal(noise: f32, volume: f32, freq: f32) -> Vec<f32> {
        (0..TOTAL)
            .map(|i| {
                let t = i as f32 * std::f32::consts::TAU / RATE as f32;
                noise * (t * 120.).sin()
                    + if i >= QUIET {
                        volume * (t * freq).sin()
                    } else {
                        0.
                    }
            })
            .collect()
    }
    #[test]
    fn rejects_bad_takes() {
        assert!(analyze(&[]).is_err());
        assert!(analyze(&vec![0.; TOTAL]).is_err());
        assert!(analyze(&signal(0.1, 0., 200.)).is_err());
        assert!(analyze(&signal(0., 1., 300.)).is_err());
    }
    #[test]
    fn output_depends_on_room_and_voice() {
        let a = analyze(&signal(0., 0.04, 120.)).unwrap();
        let b = analyze(&signal(0.02, 0.3, 3000.)).unwrap();
        assert!(!a.fx.denoise && b.fx.denoise);
        assert!(a.fx.voice_level > b.fx.voice_level);
        assert_ne!(a.fx.tone, b.fx.tone);
        assert_eq!(a.original.len(), a.preview.len());
        assert!(b.preview.iter().all(|x| x.is_finite() && x.abs() <= 1.));
        assert_ne!(a.original, a.preview);
    }
}
