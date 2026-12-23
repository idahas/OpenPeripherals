//! Sound this app plays itself: your own microphone, to hear how you sound, and a test sound.
//! The voice itself is changed inside the microphone by the add-on in `addon`.
use crate::resample::Resampler;
use cpal::{
    Data, Device, ErrorKind, SampleFormat, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

/// Your own microphone on your headphones. Dropping it stops the sound.
pub struct Monitor {
    stop: Arc<AtomicBool>,
}

impl Monitor {
    /// `ended` gets the reason if it stops without being asked to.
    pub fn start(ended: impl Fn(String) + Send + 'static) -> Monitor {
        let m = Monitor { stop: Arc::default() };
        let stop = m.stop.clone();
        let worker = move || {
            if let Err(e) = run(&stop) {
                ended(e);
            }
        };
        thread::Builder::new().name("monitor".into()).spawn(worker).expect("thread");
        m
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

enum Message {
    Sound(Vec<f32>),
    Failed(String),
}

fn explain(what: &str, e: &cpal::Error) -> String {
    match e.kind() {
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => format!("The {what} was disconnected or changed."),
        ErrorKind::DeviceBusy => format!("Another program is using the {what} alone."),
        ErrorKind::PermissionDenied => {
            format!("Windows blocked the {what}. Allow it in Settings, Privacy & security, Microphone.")
        }
        _ => format!("The {what} could not be used: {e}"),
    }
}

/// Glitches and reroutes are reported through the same callback but end nothing.
pub(crate) fn fatal(e: &cpal::Error) -> bool {
    !matches!(e.kind(), ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied)
}

fn samples(d: &Data) -> Vec<f32> {
    match d.sample_format() {
        SampleFormat::F32 => d.as_slice::<f32>().unwrap_or_default().to_vec(),
        SampleFormat::I16 => d.as_slice::<i16>().unwrap_or_default().iter().map(|&v| v as f32 / 32768.).collect(),
        SampleFormat::I32 => d.as_slice::<i32>().unwrap_or_default().iter().map(|&v| v as f32 / 2147483648.).collect(),
        _ => vec![],
    }
}

fn usable(f: SampleFormat) -> bool {
    matches!(f, SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I32)
}

fn listen(d: &Device, tx: SyncSender<Message>) -> Result<(Stream, u32), String> {
    let what = "microphone";
    let c = d.default_input_config().map_err(|e| explain(what, &e))?;
    if !usable(c.sample_format()) {
        return Err(format!("The {what} uses a sound format this app cannot read."));
    }
    let channels = c.channels().max(1) as usize;
    let fail = tx.clone();
    let stream = d
        .build_input_stream_raw(
            c.config(),
            c.sample_format(),
            move |data, _| {
                let mono = samples(data).chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
                // If processing falls behind, losing a moment beats adding delay.
                let _ = tx.try_send(Message::Sound(mono));
            },
            move |e| {
                if fatal(&e) {
                    let _ = fail.try_send(Message::Failed(explain(what, &e)));
                }
            },
            Some(Duration::from_secs(5)),
        )
        .map_err(|e| explain(what, &e))?;
    stream.play().map_err(|e| explain(what, &e))?;
    Ok((stream, c.sample_rate()))
}

/// Sound waiting to be played. The two devices run on different clocks, so it starts with a
/// little in reserve and drops the excess when too much piles up.
struct Queue {
    buf: VecDeque<f32>,
    ready: bool,
    reserve: usize,
}

impl Queue {
    fn new(rate: u32) -> Self {
        Queue { buf: VecDeque::new(), ready: false, reserve: rate as usize / 40 }
    }
    fn push(&mut self, x: f32) {
        self.buf.push_back(x);
        if self.buf.len() > self.reserve * 4 {
            self.buf.drain(..self.reserve * 2);
        }
    }
    fn pop(&mut self) -> f32 {
        if !self.ready && self.buf.len() >= self.reserve {
            self.ready = true;
        }
        if !self.ready {
            return 0.;
        }
        self.buf.pop_front().unwrap_or_else(|| {
            self.ready = false;
            0.
        })
    }
}

/// Play mono sound from `next` on every channel of a device.
fn play(
    d: &Device,
    what: &'static str,
    mut next: impl FnMut() -> f32 + Send + 'static,
    failed: impl Fn(String) + Send + 'static,
) -> Result<Stream, String> {
    let c = d.default_output_config().map_err(|e| explain(what, &e))?;
    if !usable(c.sample_format()) {
        return Err(format!("The {what} uses a sound format this app cannot write."));
    }
    let channels = c.channels().max(1) as usize;
    let stream = d
        .build_output_stream_raw(
            c.config(),
            c.sample_format(),
            move |data: &mut Data, _| {
                macro_rules! fill {
                    ($t:ty, $f:expr) => {
                        for frame in data.as_slice_mut::<$t>().unwrap_or_default().chunks_mut(channels) {
                            let x: f32 = next();
                            frame.fill($f(x.clamp(-1., 1.)));
                        }
                    };
                }
                match data.sample_format() {
                    SampleFormat::I16 => fill!(i16, |x: f32| (x * 32767.) as i16),
                    SampleFormat::I32 => fill!(i32, |x: f32| (x as f64 * 2147483647.) as i32),
                    _ => fill!(f32, |x: f32| x),
                }
            },
            move |e| {
                if fatal(&e) {
                    failed(explain(what, &e));
                }
            },
            Some(Duration::from_secs(5)),
        )
        .map_err(|e| explain(what, &e))?;
    stream.play().map_err(|e| explain(what, &e))?;
    Ok(stream)
}

fn run(stop: &AtomicBool) -> Result<(), String> {
    let host = cpal::default_host();
    let microphone = host.default_input_device().ok_or("No microphone found.")?;
    let speakers = host.default_output_device().ok_or("No speakers or headphones found.")?;
    let what = "headphones";
    let to = speakers.default_output_config().map_err(|e| explain(what, &e))?.sample_rate();
    let q = Arc::new(Mutex::new(Queue::new(to)));
    let (tx, rx) = sync_channel(64);
    let (from, failed) = (q.clone(), tx.clone());
    let _speakers = play(&speakers, what, move || from.lock().unwrap().pop(), move |e| {
        let _ = failed.try_send(Message::Failed(e));
    })?;
    let (_microphone, rate) = listen(&microphone, tx)?;
    let mut convert = Resampler::new(rate, to);
    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Message::Sound(s)) => {
                let mut q = q.lock().unwrap();
                s.iter().for_each(|&x| convert.push(x, |y| q.push(y)));
            }
            Ok(Message::Failed(e)) => return Err(e),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("The microphone stopped.".into()),
        }
    }
    Ok(())
}

pub fn capture_take(id: &str, stop: &AtomicBool, progress: impl FnMut(usize)) -> Result<crate::tuning::Take, String> {
    crate::tuning::analyze(&record(id, crate::tuning::TOTAL, stop, progress)?)
}

/// So many samples from one microphone. Only opened when the user asks for it. CPAL's WASAPI
/// identifier is the same IMMDevice ID that was selected in the picker.
pub fn record(id: &str, count: usize, stop: &AtomicBool, mut progress: impl FnMut(usize)) -> Result<Vec<f32>, String> {
    use crate::tuning::RATE;
    let longest = Duration::from_secs((count / RATE) as u64 + 4);
    let host = cpal::default_host();
    let target = cpal::DeviceId::new(cpal::HostId::Wasapi, id);
    let device = host.device_by_id(&target).ok_or("The selected microphone is no longer available.")?;
    let (tx, rx) = sync_channel(64);
    if stop.load(Ordering::Relaxed) { return Err("Cancelled".into()); }
    let (stream, rate) = listen(&device, tx)?;
    let mut resampler = Resampler::new(rate, RATE as u32);
    let mut samples = Vec::with_capacity(count);
    let mut last = 0;
    let start = std::time::Instant::now();
    while samples.len() < count {
        if stop.load(Ordering::Relaxed) { return Err("Cancelled".into()); }
        if start.elapsed() > longest { return Err("The microphone stopped sending audio.".into()); }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Message::Sound(chunk)) => {
                for x in chunk { resampler.push(x, |sample| samples.push(sample)); }
                if samples.len() - last >= RATE / 12 {
                    progress(samples.len().min(count));
                    last = samples.len();
                }
            }
            Ok(Message::Failed(e)) => return Err(e),
            Err(RecvTimeoutError::Disconnected) => return Err("The microphone disconnected.".into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    drop(stream);
    progress(count);
    samples.truncate(count);
    Ok(samples)
}

pub fn audition(samples: Arc<[f32]>, stop: &AtomicBool) -> Result<(), String> {
    let output = cpal::default_host().default_output_device().ok_or("No audio output is available.")?;
    let rate = output.default_output_config().map_err(|e| explain("output", &e))?.sample_rate();
    let mut resampler = Resampler::new(crate::tuning::RATE as u32, rate);
    let mut data = Vec::new();
    for &x in samples.iter() { resampler.push(x, |y| data.push(y)); }
    let mut iter = data.into_iter();
    let (tx, rx) = sync_channel(1);
    let end = tx.clone();
    let mut finished = false;
    if stop.load(Ordering::Relaxed) { return Ok(()); }
    let _stream = play(&output, "output", move || {
        if let Some(sample) = iter.next() { return sample; }
        if !finished { let _ = end.try_send(Ok(())); finished = true; }
        0.
    }, move |e| { let _ = tx.try_send(Err(e)); })?;
    let start = std::time::Instant::now();
    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(result) => { thread::sleep(Duration::from_millis(100)); return result; }
            Err(RecvTimeoutError::Disconnected) => return Err("Playback was interrupted.".into()),
            Err(RecvTimeoutError::Timeout) if start.elapsed() > Duration::from_secs(12) => return Err("Playback timed out.".into()),
            _ => {}
        }
    }
    Ok(())
}

/// Play sound at 48 kHz on the normal output until dropped.
pub(crate) fn play_mixed(next: impl FnMut() -> f32 + Send + 'static) -> Result<Stream, String> {
    let d = cpal::default_host().default_output_device().ok_or("No speakers or headphones found.")?;
    let rate = d.default_output_config().map_err(|e| explain("output", &e))?.sample_rate();
    play(&d, "output", crate::board::converted(rate, next), |_| {})
}

/// Quiet pink noise on the normal speakers, to hear what the equalizer does. Plays until dropped.
pub fn pink_noise() -> Result<Stream, String> {
    let d = cpal::default_host().default_output_device().ok_or("No speakers or headphones found.")?;
    let mut seed = 0x2545_f491u32;
    let mut b = [0f32; 7];
    play(
        &d,
        "headphones",
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let w = seed as f32 / u32::MAX as f32 * 2. - 1.;
            // Paul Kellet's filter, the same as in the first version of the app.
            b[0] = 0.99886 * b[0] + w * 0.0555179;
            b[1] = 0.99332 * b[1] + w * 0.0750759;
            b[2] = 0.96900 * b[2] + w * 0.153852;
            b[3] = 0.86650 * b[3] + w * 0.3104856;
            b[4] = 0.55000 * b[4] + w * 0.5329522;
            b[5] = -0.7616 * b[5] - w * 0.016898;
            let y = b.iter().sum::<f32>() + w * 0.5362;
            b[6] = w * 0.115926;
            y * 0.03
        },
        |_| {},
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_waits_for_a_reserve_and_never_grows_without_end() {
        let mut q = Queue::new(48000);
        (0..1199).for_each(|_| q.push(1.));
        assert_eq!(q.pop(), 0.);
        q.push(1.);
        assert_eq!(q.pop(), 1.);
        (0..100_000).for_each(|_| q.push(1.));
        assert!(q.buf.len() <= 4800);
        while q.buf.pop_front().is_some() {}
        assert_eq!(q.pop(), 0.);
        q.push(1.);
        assert_eq!(q.pop(), 0., "builds its reserve again after running dry");
    }
}
