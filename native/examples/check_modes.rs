//! Which kinds of microphone stream carry the soundboard. Plays a quiet tone into the microphone,
//! and only while no other program listens to it. Also how long the controls of a device take.
use openperipherals::{board::Player, ring, sound};
use std::{thread, time::{Duration, Instant}};
use windows::{
    Win32::{Media::Audio::*, System::Com::*},
    core::{HSTRING, Interface},
};

fn main() {
    let s = sound::read().expect("sound");
    for d in s.outputs.iter().chain(&s.inputs) {
        let t = Instant::now();
        let v = sound::Volume::open(&d.id);
        let a = t.elapsed();
        let m = sound::Meter::new(&d.id);
        println!("{}: volume {a:?}, meter {:?}, {}", d.label(), t.elapsed() - a, v.is_ok() && m.is_some());
    }
    let mic = s.speaking().expect("microphone").clone();
    println!("microphone: {} equalizer {}", mic.label(), mic.equalizer);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
        let device = all.GetDevice(&HSTRING::from(mic.id.as_str())).unwrap();
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).unwrap();
        let list = manager.GetSessionEnumerator().unwrap();
        for i in 0..list.GetCount().unwrap() {
            if list.GetSession(i).unwrap().GetState().unwrap() == AudioSessionStateActive {
                return println!("Another program is listening. Nothing was played.");
            }
        }
        let player = Player::new(ring::path(), |e| println!("{e}"));
        let tone: std::sync::Arc<[f32]> = (0..200_000).map(|i| 0.03 * (i as f32 * 3000. * std::f32::consts::TAU / 48000.).sin()).collect();
        for (name, category, raw) in [
            ("default", AudioCategory_Other, false), ("communications", AudioCategory_Communications, false),
            ("raw", AudioCategory_Other, true),
        ] {
            let client: IAudioClient2 = device.Activate(CLSCTX_ALL, None).unwrap();
            let p = AudioClientProperties {
                cbSize: size_of::<AudioClientProperties>() as u32, bIsOffload: false.into(), eCategory: category,
                Options: if raw { AUDCLNT_STREAMOPTIONS_RAW } else { AUDCLNT_STREAMOPTIONS_NONE },
            };
            if let Err(e) = client.SetClientProperties(&p) {
                println!("{name}: not offered ({e})");
                continue;
            }
            let format = client.GetMixFormat().unwrap();
            let (channels, rate) = ((*format).nChannels as usize, (*format).nSamplesPerSec as f32);
            if let Err(e) = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None) {
                println!("{name}: {e}");
                continue;
            }
            if let Ok(m) = client.GetService::<IAudioEffectsManager>() {
                let (mut at, mut n) = (std::ptr::null_mut(), 0);
                if m.GetAudioEffects(&mut at, &mut n).is_ok() && n > 0 {
                    for e in std::slice::from_raw_parts(at, n as usize) {
                        println!("  Windows adds {:?} state {}", e.id, e.state.0);
                    }
                }
            }
            let capture: IAudioCaptureClient = client.GetService().unwrap();
            client.Start().unwrap();
            let mut x: Vec<f32> = vec![];
            let (start, mut played) = (Instant::now(), false);
            while start.elapsed() < Duration::from_millis(5000) {
                if !played && start.elapsed() > Duration::from_millis(300) {
                    played = true;
                    player.play(tone.clone(), 100, true, false);
                }
                while capture.GetNextPacketSize().unwrap_or(0) > 0 {
                    let (mut data, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                    capture.GetBuffer(&mut data, &mut n, &mut flags, None, None).unwrap();
                    let all = std::slice::from_raw_parts(data.cast::<f32>(), n as usize * channels);
                    x.extend(all.chunks(channels).map(|f| f[0]));
                    capture.ReleaseBuffer(n).unwrap();
                    if flags & 1 != 0 { println!("  Windows lost samples at {:.3} s", x.len() as f32 / rate); }
                }
                thread::sleep(Duration::from_millis(8));
            }
            client.Stop().unwrap();
            print!("{name}: {channels} channels at {rate}, tone of 0.03 by half second:");
            for part in x.chunks((rate / 2.) as usize) {
            let (mut a, mut b) = (0f32, 0f32);
            for (i, v) in part.iter().enumerate() {
                let w = i as f32 * 3000. * std::f32::consts::TAU / rate;
                a += v * w.cos();
                b += v * w.sin();
            }
            print!(" {:.4}", (a * a + b * b).sqrt() * 2. / part.len().max(1) as f32);
            }
            println!();
            let mut last: Option<(f32, f32)> = None;
            for (i, part) in x.chunks_exact(480).enumerate() {
                let (mut a, mut b) = (0f32, 0f32);
                for (j, v) in part.iter().enumerate() {
                    let w = j as f32 * 3000. * std::f32::consts::TAU / rate;
                    a += v * w.cos();
                    b += v * w.sin();
                }
                let now = ((a * a + b * b).sqrt() / 240., b.atan2(a) * 16. / std::f32::consts::TAU);
                if let Some(l) = last {
                    let d = (now.1 - l.1).rem_euclid(16.);
                    if (now.0 - l.0).abs() > 0.004 || (now.0 > 0.02 && d > 0.5 && d < 15.5) {
                        println!("  {:.2} s: level {:.4} to {:.4}, moved {d:.1} samples (of 16)", i as f32 / 100., l.0, now.0);
                    }
                }
                last = Some(now);
            }
            thread::sleep(Duration::from_millis(400));
        }
        let _ = device.cast::<windows::core::IUnknown>();
    }
}
