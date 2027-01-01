//! A private playback stream on the selected H9 II Game endpoint. No input
//! device, master volume change or fallback to the Windows default output.
use cpal::{
    ErrorKind, SampleFormat, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
    },
    time::Duration,
};

struct Brown {
    seed: u32,
    sum: f32,
    dc: f32,
    pole: f32,
    scale: f32,
    gain: f32,
    smooth: f32,
}
impl Brown {
    fn new(rate: u32) -> Self {
        let pole = (-std::f32::consts::TAU * 20. / rate as f32).exp();
        Self {
            seed: 0x752ec1a9,
            sum: 0.,
            dc: 0.,
            pole,
            scale: (3. * (1. - pole * pole)).sqrt(),
            gain: 0.,
            smooth: 1. - (-1. / (rate as f32 * 0.015)).exp(),
        }
    }

    fn render(&mut self, data: &mut [f32], channels: usize, volume: u8) {
        let target = 0.018 * (volume.min(100) as f32 / 100.).powi(2);
        for frame in data.chunks_exact_mut(channels) {
            // Integrate white noise for a 6 dB/octave roll-off. Leak and
            // remove DC below the audible range to bound low-frequency drift.
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            let white = (self.seed as i32) as f32 / 2147483648.;
            self.sum = self.pole * self.sum + white * self.scale;
            self.dc += (1. - self.pole) * (self.sum - self.dc);
            self.gain += (target - self.gain) * self.smooth;
            if target == 0. && self.gain < 1e-7 {
                self.gain = 0.;
            }
            let sample = ((self.sum - self.dc) * self.gain).clamp(-0.08, 0.08);
            frame.fill(0.);
            frame[0] = sample;
            frame[1] = sample;
        }
    }
}

pub(super) struct Focus {
    stream: Stream,
    stop: Arc<AtomicBool>,
    pub previous: u8,
}
impl Focus {
    pub fn start(id: &str, volume: Arc<AtomicU8>, previous: u8) -> Option<Self> {
        let id = id.to_ascii_lowercase();
        if !id.starts_with("{0.0.0.") {
            return None;
        }
        let device = cpal::default_host().output_devices().ok()?.find(|d| {
            d.id()
                .is_ok_and(|v| v.to_string().to_ascii_lowercase().ends_with(&id))
                && d.description()
                    .is_ok_and(|v| crate::picker::is_inzone(v.name()))
        })?;
        let cfg = device.default_output_config().ok()?;
        let channels = cfg.channels() as usize;
        if channels < 2 || cfg.sample_format() != SampleFormat::F32 {
            return None;
        }
        let mut brown = Brown::new(cfg.sample_rate());
        let stop = Arc::new(AtomicBool::new(false));
        let mute = stop.clone();
        let error = stop.clone();
        let stream = device
            .build_output_stream(
                cfg.config(),
                move |out: &mut [f32], _| {
                    let level = if mute.load(Relaxed) {
                        0
                    } else {
                        volume.load(Relaxed)
                    };
                    brown.render(out, channels, level);
                },
                move |e| {
                    if !matches!(e.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                        error.store(true, Relaxed);
                    }
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Self {
            stream,
            stop,
            previous,
        })
    }
    pub fn failed(&self) -> bool {
        self.stop.load(Relaxed)
    }
}
impl Drop for Focus {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        std::thread::sleep(Duration::from_millis(115));
        let _ = self.stream.pause();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brown_noise_is_bounded_and_fades_to_silence() {
        let mut b = Brown::new(48000);
        let mut data = vec![0.; 48000 * 2];
        let mut last = 0.;
        for volume in [10, 25, 50, 100] {
            b.render(&mut data, 2, volume);
            assert!(
                data.chunks_exact(2)
                    .all(|f| f[0] == f[1] && f[0].abs() <= 0.08)
            );
            let power = data.iter().map(|x| x * x).sum::<f32>();
            assert!(power > last);
            // The low-frequency energy dominates sample-to-sample changes.
            assert!(data.windows(3).map(|w| (w[2] - w[0]).powi(2)).sum::<f32>() < power * 0.03);
            last = power;
        }
        b.render(&mut data, 2, 0);
        assert!(data[48000..].iter().all(|x| *x == 0.));
    }
}
