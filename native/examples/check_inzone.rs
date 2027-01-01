//! Run with --measure to play very quiet tones on H9 II Game. Measures only
//! tone levels via render loopback. Run without arguments to inspect setup.
//! --meter reports aggregate levels of H9 II Game playback for Deep Focus checks.
#[path = "../src/app/sony_audio.rs"]
#[allow(dead_code)]
mod audio;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    sync::{Arc, Mutex},
    thread::sleep,
    time::Duration,
};
fn pause(t: u64) {
    sleep(Duration::from_millis(t))
}
struct Restore(audio::Audio, audio::Curve);
impl Drop for Restore {
    fn drop(&mut self) {
        println!("restore {:?}", self.0.apply(&self.1));
    }
}
fn main() {
    let sound = openperipherals::sound::read().unwrap();
    let game = sound
        .outputs
        .iter()
        .find(|d| openperipherals::setup::inzone_game(d))
        .expect("Game output missing");
    let id = game.id.to_ascii_lowercase();
    println!("Game APO: {} {}", game.equalizer, id);
    let d = cpal::default_host()
        .output_devices()
        .unwrap()
        .find(|d| d.id().unwrap().to_string().to_lowercase().contains(&id))
        .unwrap();
    let cfg = d.default_output_config().unwrap();
    println!("{:?} {:?}", d.description().unwrap().name(), cfg);
    let Some(arg) = std::env::args().nth(1) else {
        return;
    };
    if arg == "--initialize" {
        let a = audio::Audio::load(&id).unwrap();
        println!("{}", serde_json::to_string(&a.curve).unwrap());
        return;
    }
    if arg == "--meter" {
        // A silent stream keeps WASAPI loopback ticking even with Deep Focus off.
        let silent = d
            .build_output_stream(
                cfg.config(),
                |buf: &mut [f32], _| buf.fill(0.),
                |e| eprintln!("{e}"),
                None,
            )
            .unwrap();
        silent.play().unwrap();
        let stats = Arc::new(Mutex::new((0usize, 0f64, 0f32)));
        let counter = stats.clone();
        let input = d
            .build_input_stream(
                cfg.config(),
                move |buf: &[f32], _| {
                    let mut s = counter.lock().unwrap();
                    s.0 += buf.len();
                    for &x in buf {
                        s.1 += (x as f64).powi(2);
                        s.2 = s.2.max(x.abs());
                    }
                },
                |e| eprintln!("{e}"),
                None,
            )
            .unwrap();
        input.play().unwrap();
        pause(300);
        *stats.lock().unwrap() = Default::default();
        pause(1200);
        let (n, power, peak) = *stats.lock().unwrap();
        assert!(n >= cfg.sample_rate() as usize * cfg.channels() as usize);
        println!(
            "{n} samples, RMS {:.2} dBFS, peak {:.2} dBFS",
            10. * (power / n as f64).log10(),
            20. * peak.log10()
        );
        return;
    }
    if arg != "--measure" {
        return;
    }
    let rate = cfg.sample_rate() as usize;
    let ch = cfg.channels() as usize;
    let freq = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let fin = freq.clone();
    let fout = freq.clone();
    let ws = [
        31.5, 63., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
    ]
    .map(|hz| std::f64::consts::TAU * hz / rate as f64);
    let acc = Arc::new(Mutex::new((0usize, 0f64, 0f64, 0f64, 0f64)));
    let peak = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let pk = peak.clone();
    let a = acc.clone();
    let input = d
        .build_input_stream(
            cfg.config(),
            move |data: &[f32], _: &_| {
                pk.fetch_max(
                    data.iter().fold(0f32, |a, b| a.max(b.abs())).to_bits(),
                    std::sync::atomic::Ordering::Relaxed,
                );
                let w = ws[fin.load(std::sync::atomic::Ordering::Relaxed)];
                let mut s = a.lock().unwrap();
                for f in data.chunks_exact(ch) {
                    let (x, y) = (w * s.0 as f64).sin_cos();
                    s.0 += 1;
                    s.1 += x * f[0] as f64;
                    s.2 += y * f[0] as f64;
                    s.3 += x * f[1] as f64;
                    s.4 += y * f[1] as f64;
                }
            },
            |e| eprintln!("{e}"),
            None,
        )
        .unwrap();
    input.play().unwrap();
    pause(600);
    if f32::from_bits(peak.load(std::sync::atomic::Ordering::Relaxed)) > 0.00001 {
        println!("Output busy. No writes.");
        return;
    }
    let a = audio::Audio::load(&id).unwrap();
    let def = a.curve.clone();
    let mut guard = Restore(a, def.clone());
    let mut i = 0usize;
    let out = d
        .build_output_stream(
            cfg.config(),
            move |data: &mut [f32], _: &_| {
                let w = ws[fout.load(std::sync::atomic::Ordering::Relaxed)];
                for f in data.chunks_exact_mut(ch) {
                    f.fill(0.);
                    let amp = (i as f64 / (rate as f64 * 0.03)).min(1.0);
                    f[0] = (0.0001 * amp * (w * i as f64).sin()) as f32;
                    i += 1;
                }
            },
            |e| eprintln!("{e}"),
            None,
        )
        .unwrap();
    out.play().unwrap();
    pause(500);
    for n in 0..24 {
        if f32::from_bits(peak.swap(0, std::sync::atomic::Ordering::Relaxed)) > 0.003 {
            println!("Playback active; ending sweep");
            break;
        }
        let mut c = audio::Curve::default();
        match n {
            0..=9 => c.gains[n] = -6,
            10 => {}
            11 => c.immersive = true,
            12 => {
                c.spatial = true;
                c.width = 70
            }
            13 => c.drc = 1,
            14 => c.drc = 2,
            15..=21 => c.preset(n - 15),
            22 => c.gains[5] = 6,
            _ => c = def.clone(),
        }
        freq.store(
            if n < 10 { n } else { 5 },
            std::sync::atomic::Ordering::Relaxed,
        );
        guard.0.apply(&c).unwrap();
        pause(330);
        assert!(audio::Audio::load(&id).unwrap().curve == c);
        pause(90);
        *acc.lock().unwrap() = Default::default();
        pause(300);
        let s = *acc.lock().unwrap();
        let db = |v: f64| 20. * (2. * v / s.0 as f64).log10();
        println!(
            "band {n}: frames {} tone dBFS {:.2} {:.2}",
            s.0,
            db(s.1.hypot(s.2)),
            db(s.3.hypot(s.4))
        );
        pause(40);
    }
}
