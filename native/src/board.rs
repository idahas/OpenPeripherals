//! The soundboard: reads sound files and plays them to the user and into the microphone.
use crate::{resample::Resampler, ring::{self, Ring}, sound, voice};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::{
    Win32::Media::MediaFoundation::{
        IMFSample, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
        MFAudioFormat_Float, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFSTARTUP_LITE, MFShutdown, MFStartup,
    },
    core::HSTRING,
};

pub const RATE: u32 = 48000;
/// Longer files are cut here.
pub const LONGEST: usize = 60;
pub const KINDS: [&str; 6] = ["wav", "mp3", "m4a", "aac", "wma", "flac"];
const TICK: Duration = Duration::from_millis(10);

pub type Sound = Arc<[f32]>;

/// Any sound file Windows can play, as mono at 48 kHz. Not for the window's thread.
pub fn decode(path: &Path) -> Result<Sound, String> {
    let _com = sound::Com::new();
    let read = || -> windows::core::Result<Vec<f32>> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let out = frames(path);
            let _ = MFShutdown();
            out
        }
    };
    let mut x = read().map_err(|_| "Windows cannot play this file.")?;
    // Quiet recordings are raised, loud ones kept as they are.
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak < 0.001 {
        return Err("This file has no sound in it.".into());
    }
    let gain = (0.8 / peak).clamp(0.5, 4.);
    x.iter_mut().for_each(|v| *v *= gain);
    Ok(x.into())
}

unsafe fn frames(path: &Path) -> windows::core::Result<Vec<f32>> {
    unsafe {
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(stream, true)?;
        let want = MFCreateMediaType()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(stream, None, &want)?;
        let got = reader.GetCurrentMediaType(stream)?;
        let channels = got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1) as usize;
        let rate = got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?.clamp(8000, 384000);
        let mut out: Vec<f32> = vec![];
        while out.len() < LONGEST * rate as usize {
            let (mut flags, mut sample) = (0u32, None::<IMFSample>);
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(s) = sample {
                let b = s.ConvertToContiguousBuffer()?;
                let (mut at, mut len) = (std::ptr::null_mut(), 0);
                b.Lock(&mut at, None, Some(&mut len))?;
                let data = std::slice::from_raw_parts(at.cast_const(), len as usize);
                for frame in data.chunks_exact(4 * channels) {
                    let sum: f32 = frame.chunks_exact(4).map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]])).sum();
                    let x = sum / channels as f32;
                    out.push(if x.is_finite() { x } else { 0. });
                }
                b.Unlock()?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let mut out = at_our_rate(&out, rate);
        out.truncate(LONGEST * RATE as usize);
        Ok(out)
    }
}

/// Files are changed to 48 kHz with care: straight lines between samples would dull the high
/// tones and add some that were never there.
fn at_our_rate(x: &[f32], rate: u32) -> Vec<f32> {
    if rate == RATE {
        return x.to_vec();
    }
    const PHASES: usize = 256;
    let step = rate as f64 / RATE as f64;
    let cut = 0.96 / step.max(1.);
    let half = (24. / cut).ceil() as i64;
    let taps = 2 * half as usize;
    // The weight of every sample around a place, for 256 places between two samples.
    let weights: Vec<f32> = (0..=PHASES)
        .flat_map(|p| {
            let row: Vec<f64> = (1 - half..=half)
                .map(|k| {
                    let t = k as f64 - p as f64 / PHASES as f64;
                    let (a, w) = (std::f64::consts::PI * t * cut, std::f64::consts::PI * t / half as f64);
                    let sinc = if a.abs() < 1e-9 { 1. } else { a.sin() / a };
                    sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2. * w).cos())
                })
                .collect();
            let sum: f64 = row.iter().sum();
            row.into_iter().map(move |v| (v / sum) as f32)
        })
        .collect();
    (0..(x.len() as f64 / step) as usize)
        .map(|n| {
            let at = n as f64 * step;
            let first = at as i64 + 1 - half;
            let place = at.fract() * PHASES as f64;
            let (p, between) = (place as usize, place.fract() as f32);
            let (a, b) = (&weights[p * taps..][..taps], &weights[(p + 1) * taps..][..taps]);
            let from = (-first).max(0) as usize;
            let to = (x.len() as i64 - first).clamp(0, taps as i64) as usize;
            (from..to).map(|i| x[(first + i as i64) as usize] * (a[i] + (b[i] - a[i]) * between)).sum()
        })
        .collect()
}

/// Everything that is playing at one of the two places.
#[derive(Default)]
struct Playing(Vec<(Sound, usize, f32)>);

impl Playing {
    /// The same sound starts again instead of twice at once.
    fn start(&mut self, s: Sound, gain: f32) {
        self.0.retain(|p| !Arc::ptr_eq(&p.0, &s));
        self.0.push((s, 0, gain));
    }
    fn next(&mut self) -> f32 {
        let mut y = 0.;
        for (s, at, gain) in &mut self.0 {
            y += s.get(*at).copied().unwrap_or(0.) * *gain;
            *at += 1;
        }
        self.0.retain(|(s, at, _)| *at < s.len());
        y.clamp(-1., 1.)
    }
}

enum Command {
    Play { sound: Sound, gain: f32, mic: bool, ear: bool },
    Stop,
}

/// Plays on a thread of its own, which rests while nothing plays.
pub struct Player(Sender<Command>);

impl Player {
    /// `failed` hears why something could not be played.
    pub fn new(file: PathBuf, failed: impl Fn(String) + Send + 'static) -> Player {
        let (tx, rx) = channel();
        thread::spawn(move || run(&rx, &file, &failed));
        Player(tx)
    }
    pub fn play(&self, sound: Sound, volume: u8, mic: bool, ear: bool) {
        let _ = self.0.send(Command::Play { sound, gain: volume as f32 / 100., mic, ear });
    }
    pub fn stop(&self) {
        let _ = self.0.send(Command::Stop);
    }
}

fn run(rx: &Receiver<Command>, file: &Path, failed: &dyn Fn(String)) {
    // A game that needs the whole computer must not make gaps. This thread hardly works at all.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
    let mut ring: Option<Ring> = None;
    let mut mic = Playing::default();
    let ear = Arc::new(Mutex::new(Playing::default()));
    let mut speakers = None;
    // When the microphone's sound began, and how much of it is written.
    let mut clock = (Instant::now(), 0u64);
    let mut quiet = Instant::now();
    loop {
        let busy = !mic.0.is_empty();
        let command = if busy {
            rx.recv_timeout(TICK)
        } else if speakers.is_some() {
            rx.recv_timeout(Duration::from_millis(200))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match command {
            Ok(Command::Play { sound, gain, mic: to_mic, ear: to_ear }) => {
                if to_mic {
                    if ring.is_none() {
                        ring = Ring::create(file).map_err(|e| failed(format!("The soundboard could not reach the microphone: {e}"))).ok();
                    }
                    // What is written of the last sound may still be waiting. Going on after it
                    // keeps the delay from growing with every sound.
                    if mic.0.is_empty() && played(&clock) >= clock.1 {
                        clock = (Instant::now(), 0);
                    }
                    if ring.is_some() {
                        mic.start(sound.clone(), gain);
                    }
                }
                if to_ear {
                    if let Ok(mut e) = ear.lock() {
                        e.start(sound, gain);
                    }
                    if speakers.is_none() {
                        let from = ear.clone();
                        speakers = voice::play_mixed(move || from.lock().map_or(0., |mut p| p.next())).map_err(failed).ok();
                    }
                }
            }
            Ok(Command::Stop) => {
                mic.0.clear();
                if let Ok(mut e) = ear.lock() {
                    e.0.clear();
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(r) = ring.as_ref().filter(|_| !mic.0.is_empty()) {
            let due = played(&clock) + ring::LEAD;
            // After a pause of the computer there is no need to catch up.
            let n = due.saturating_sub(clock.1).min(RATE as u64 / 4);
            let x: Vec<f32> = (0..n).map(|_| mic.next()).collect();
            r.write(&x);
            clock.1 = due.max(clock.1);
        }
        if ear.lock().is_ok_and(|e| !e.0.is_empty()) {
            quiet = Instant::now();
        } else if quiet.elapsed() > Duration::from_secs(2) {
            speakers = None;
        }
    }
}

fn played(clock: &(Instant, u64)) -> u64 {
    (clock.0.elapsed().as_secs_f64() * RATE as f64) as u64
}

/// Sound from `next` at 48 kHz, for a device that wants another rate.
pub(crate) fn converted(to: u32, mut next: impl FnMut() -> f32 + Send + 'static) -> impl FnMut() -> f32 + Send + 'static {
    let mut change = Resampler::new(RATE, to);
    let mut ready = VecDeque::new();
    move || {
        while ready.is_empty() {
            change.push(next(), |y| ready.push_back(y));
        }
        ready.pop_front().unwrap_or(0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ring::Reader, store::temp_dir};

    fn wav(rate: u32, channels: u16, x: &[i16]) -> Vec<u8> {
        let bytes = x.len() as u32 * 2;
        let mut w = b"RIFF".to_vec();
        w.extend((36 + bytes).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(channels.to_le_bytes());
        w.extend(rate.to_le_bytes());
        w.extend((rate * channels as u32 * 2).to_le_bytes());
        w.extend((channels * 2).to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend(bytes.to_le_bytes());
        w.extend(x.iter().flat_map(|v| v.to_le_bytes()));
        w
    }

    #[test]
    fn files_are_read_at_our_rate() {
        let d = temp_dir("board-decode");
        let tone: Vec<i16> = (0..44100).flat_map(|i| [((i as f32 * 440. * std::f32::consts::TAU / 44100.).sin() * 8000.) as i16; 2]).collect();
        let f = d.join("ä tone.wav");
        std::fs::write(&f, wav(44100, 2, &tone)).unwrap();
        let s = decode(&f).unwrap();
        assert!(s.len().abs_diff(48000) < 100, "{}", s.len());
        assert!((s.iter().fold(0f32, |m, v| m.max(*v)) - 0.8).abs() < 0.02);
        let ups = s.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        assert!(ups.abs_diff(440) < 4, "{ups}");
        std::fs::write(&f, wav(44100, 1, &[0; 4410])).unwrap();
        assert!(decode(&f).unwrap_err().contains("no sound"));
        std::fs::write(&f, "text").unwrap();
        assert!(decode(&f).is_err() && decode(&d.join("missing.mp3")).is_err());
    }

    #[test]
    fn high_tones_stay_and_none_are_added() {
        for rate in [44100u32, 22050, 96000] {
            let of = |f: f32| {
                let x: Vec<f32> = (0..rate / 5).map(|i| (i as f32 * f * std::f32::consts::TAU / rate as f32).sin() * 0.5).collect();
                at_our_rate(&x, rate)
            };
            let f = if rate == 22050 { 9000. } else { 15000. };
            let y = of(f);
            assert!(y.len().abs_diff(9600) <= 1);
            // What is left without the tone itself.
            let (mut a, mut b) = (0f32, 0f32);
            let part = &y[2400..7200];
            let w = |i: usize| i as f32 * f * std::f32::consts::TAU / RATE as f32;
            for (i, v) in part.iter().enumerate() {
                a += v * w(i).cos() / 2400.;
                b += v * w(i).sin() / 2400.;
            }
            let rest = part.iter().enumerate().map(|(i, v)| (v - a * w(i).cos() - b * w(i).sin()).powi(2)).sum::<f32>() / 4800.;
            assert!((a.hypot(b) - 0.5).abs() < 0.01, "{rate}: {}", a.hypot(b));
            assert!(rest.sqrt() < 0.001, "{rate}: {}", rest.sqrt());
        }
        // Too high for our rate: gone instead of folded down.
        let x: Vec<f32> = (0..19200).map(|i| (i as f64 * 30000. * std::f64::consts::TAU / 96000.).sin() as f32).collect();
        assert!(at_our_rate(&x, 96000)[1000..8000].iter().all(|v| v.abs() < 0.001));
    }

    #[test]
    fn a_sound_arrives_whole_and_in_time() {
        let f = temp_dir("board-play").join("board.bin");
        let mut r = Reader::new(Ring::create(&f).unwrap());
        let p = Player::new(f, |e| panic!("{e}"));
        let (start, mut got) = (Instant::now(), vec![]);
        p.play(vec![0.5; 14400].into(), 100, true, false);
        // As a microphone would: ten milliseconds at a time.
        while start.elapsed() < Duration::from_millis(700) {
            thread::sleep(TICK);
            while got.len() < (start.elapsed().as_secs_f32() * 48000.) as usize {
                let mut b = [0.; 480];
                r.mix(&mut b);
                got.extend(b);
            }
        }
        let on: Vec<usize> = (0..got.len()).filter(|i| got[*i] > 0.1).collect();
        assert_eq!(on.len(), 14400);
        assert!(on[0] < 9600, "started after {} samples", on[0]);
    }

    #[test]
    fn the_same_sound_starts_again() {
        let (a, b): (Sound, Sound) = (vec![0.25; 4].into(), vec![0.5; 2].into());
        let mut p = Playing::default();
        p.start(a.clone(), 1.);
        p.start(b, 0.5);
        assert_eq!(p.next(), 0.5);
        p.start(a, 1.);
        assert_eq!([p.next(), p.next(), p.next(), p.next(), p.next()], [0.5, 0.25, 0.25, 0.25, 0.]);
    }
}
