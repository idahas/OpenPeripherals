//! Short-lived controls for the selected Windows audio endpoint.
use crate::{Endpoint, MainWindow};
use openperipherals::{
    model::EndpointFx,
    sound::{Device, Kind, Meter, Sound, Volume},
};
use slint::Global;
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::Duration,
};

pub fn selected<'a>(ui: &MainWindow, sound: &'a Sound) -> Option<&'a Device> {
    if ui.get_default_view() {
        return sound.listening();
    }
    if !ui.get_audio_view() {
        return None;
    }
    let id = ui.get_selected_id();
    sound
        .outputs
        .iter()
        .chain(&sound.inputs)
        .find(|d| matches!(d.kind, Kind::Microphone | Kind::Speakers | Kind::Headphones | Kind::Screen) && d.id == id.as_str())
}

/// What the device said last, or was told since.
#[derive(Default)]
struct Now {
    read: Option<(i32, bool)>,
    peak: f32,
    has_meter: bool,
    /// It has been read at all.
    known: bool,
    /// Something was asked for that Windows has not done yet, so what it says is old.
    asked: u32,
    /// The window looked since the last reading.
    looked: bool,
}

type Ask = (Option<i32>, Option<bool>);

/// Windows can take several milliseconds to answer, so it is asked on a thread of its own and
/// the window never waits for it.
pub struct Controls {
    pub id: String,
    now: Arc<Mutex<Now>>,
    ask: Sender<Ask>,
}

impl Controls {
    /// `failed` is told what Windows did not allow.
    pub fn new(id: &str, failed: impl Fn(String) + Send + 'static) -> Self {
        let now = Arc::new(Mutex::new(Now { looked: true, ..Now::default() }));
        let (ask, asked) = channel();
        let (name, shared) = (id.to_string(), now.clone());
        thread::spawn(move || watch(&name, &shared, &asked, failed));
        Self { id: id.into(), now, ask }
    }

    pub fn refresh(&self, ui: &MainWindow, sound: &Sound) {
        let endpoint = Endpoint::get(ui);
        let Ok(mut now) = self.now.lock() else { return };
        now.looked = true;
        if !now.known {
            return;
        }
        endpoint.set_ready(now.read.is_some());
        if let Some((value, muted)) = now.read {
            endpoint.set_level(value);
            endpoint.set_muted(muted);
        }
        endpoint.set_current(sound.input.as_ref() == Some(&self.id) || sound.output.as_ref() == Some(&self.id));
        endpoint.set_has_meter(now.has_meter);
        endpoint.set_peak(now.peak);
        endpoint.set_id(self.id.as_str().into());
    }

    pub fn change(&self, level: Option<i32>, muted: Option<bool>) {
        if let Ok(mut now) = self.now.lock() {
            now.asked += 1;
            if let Some(r) = &mut now.read {
                *r = (level.unwrap_or(r.0), muted.unwrap_or(r.1));
            }
        }
        let _ = self.ask.send((level, muted));
    }
}

/// Runs until the window looks at another device.
fn watch(id: &str, shared: &Mutex<Now>, asked: &Receiver<Ask>, failed: impl Fn(String)) {
    let open = || (Volume::open(id).ok(), Meter::new(id));
    let (mut volume, mut meter) = open();
    let mut wait = Duration::ZERO;
    loop {
        let (mut todo, mut count): (Ask, u32) = ((None, None), 0);
        match asked.recv_timeout(wait) {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
            // Of a slider that moved on, only the last place matters.
            Ok(first) => {
                for a in std::iter::once(first).chain(asked.try_iter()) {
                    todo = (a.0.or(todo.0), a.1.or(todo.1));
                    count += 1;
                }
            }
        }
        if count > 0 {
            let done = match &volume {
                None => Err("The device is not available.".to_string()),
                Some(v) => todo.0.map_or(Ok(()), |l| v.level(l)).and_then(|_| todo.1.map_or(Ok(()), |m| v.mute(m)))
                    .map_err(|e| format!("Windows could not change this device’s level or mute setting. {e}")),
            };
            if let Err(e) = done {
                failed(e);
            }
        } else if !shared.lock().is_ok_and(|mut n| std::mem::take(&mut n.looked)) {
            // Nobody looks.
            wait = Duration::from_millis(200);
            continue;
        }
        let read = volume.as_ref().and_then(|v| v.read().ok());
        let peak = meter.as_ref().map_or(0., Meter::level).clamp(0., 1.);
        if let Ok(mut n) = shared.lock() {
            n.asked = n.asked.saturating_sub(count);
            if n.asked == 0 {
                n.read = read;
            }
            (n.peak, n.has_meter, n.known) = (peak, meter.is_some(), true);
        }
        wait = Duration::from_millis(50);
        if read.is_none() {
            // The device or Windows' sound service came back.
            wait = Duration::from_secs(1);
            (volume, meter) = open();
        }
    }
}

pub fn show_fx(ui: &MainWindow, fx: Option<&EndpointFx>) {
    let endpoint = Endpoint::get(ui);
    endpoint.set_mode(match fx {
        None => 0,
        Some(f) if f.shared => 0,
        Some(f) if f.bypass => 1,
        Some(_) => 2,
    });
    endpoint.set_flat(fx.is_some_and(EndpointFx::is_flat));
    endpoint.set_voicing(fx.and_then(|f| f.listening_preset).map_or(-1, i32::from));
    let defaults = EndpointFx::default();
    let fx = fx.unwrap_or(&defaults);
    endpoint.set_character(openperipherals::model::VoicePreset::ALL.iter().position(|v| *v == fx.character).unwrap_or(0) as i32);
    endpoint.set_trim(fx.voice_level.map_or(0, i32::from));
    endpoint.set_imported(fx.imported.is_some());
    endpoint.set_bass(fx.tone[0] as i32);
    endpoint.set_mids(fx.tone[1] as i32);
    endpoint.set_treble(fx.tone[2] as i32);
    endpoint.set_pitch(fx.pitch as i32);
    endpoint.set_denoise(fx.denoise);
}
