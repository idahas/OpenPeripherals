//! The microphone test: a few seconds are recorded and played back, with one line on how it was.
//! The recording stays in memory and is gone afterwards.
use super::State;
use crate::MicTest;
use openperipherals::{
    engine,
    sound,
    tuning::{self, RATE, Verdict},
    voice,
};
use slint::Global;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
};

const LENGTH: usize = 5 * RATE;

enum Event {
    Recorded(usize),
    Judged(Verdict),
    Over(Result<(), String>),
}

pub(super) struct Session {
    stop: Arc<AtomicBool>,
    events: Receiver<Event>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl State {
    /// Start, or stop what runs. Without a name it is the microphone Windows uses.
    pub(super) fn test_microphone(&mut self, id: &str) {
        let ui = MicTest::get(&self.ui);
        ui.set_part(0.);
        ui.set_phase(0);
        if self.mic_test.take().is_some() {
            return;
        }
        let used = self.windows.as_ref().and_then(|w| w.input.clone());
        let Some(id) = Some(id.to_string()).filter(|i| !i.is_empty()).or(used) else {
            return ui.set_note("Connect a microphone first.".into());
        };
        ui.set_id(id.as_str().into());
        ui.set_good(false);
        if engine::demo() {
            ui.set_good(true);
            return ui.set_note(Verdict::Good.text().into());
        }
        if sound::muted(&id) == Some(true) {
            return ui.set_note("This microphone is muted. Unmute it first.".into());
        }
        ui.set_note("".into());
        ui.set_phase(1);
        let stop: Arc<AtomicBool> = Arc::default();
        let (tx, events) = channel();
        self.mic_test = Some(Session { stop: stop.clone(), events });
        thread::spawn(move || {
            let result = voice::record(&id, LENGTH, &stop, |n| _ = tx.send(Event::Recorded(n))).and_then(|samples| {
                let _ = tx.send(Event::Judged(tuning::judge(&samples)));
                voice::audition(samples.into(), &stop)
            });
            let _ = tx.send(Event::Over(result));
        });
    }

    pub(super) fn poll_mic_test(&mut self) {
        let Some(session) = &self.mic_test else { return };
        let ui = MicTest::get(&self.ui);
        let mut over = false;
        for event in session.events.try_iter() {
            match event {
                Event::Recorded(n) => ui.set_part(n as f32 / LENGTH as f32),
                Event::Judged(v) => {
                    ui.set_phase(2);
                    ui.set_good(v == Verdict::Good);
                    ui.set_note(v.text().into());
                }
                Event::Over(result) => {
                    over = true;
                    if let Err(e) = result {
                        ui.set_good(false);
                        ui.set_note(e.into());
                    }
                }
            }
        }
        if over {
            self.mic_test = None;
            ui.set_phase(0);
            ui.set_part(0.);
        }
    }
}
