use super::State;
use crate::Endpoint;
use openperipherals::{
    engine,
    sound::Kind,
    tuning::{RATE, Take},
    voice,
};
use slint::{ComponentHandle, Global};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
};

enum Event {
    Progress(usize),
    Take(Result<Take, String>),
    Played(Result<(), String>),
}

pub(super) struct Session {
    id: String,
    stop: Arc<AtomicBool>,
    events: Option<Receiver<Event>>,
    take: Option<Take>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl State {
    pub(super) fn calibration(&mut self, action: &str) {
        let panel = Endpoint::get(&self.ui);
        if action == "cancel" {
            self.calibration = None;
            self.ui().set_sheet("".into());
            return;
        }
        let Some(d) = self.selected_audio() else {
            return;
        };
        if d.kind != Kind::Microphone || engine::demo() {
            return;
        }
        let id = d.id.clone();
        if action == "open" {
            self.calibration = Some(Session {
                id,
                stop: Arc::default(),
                events: None,
                take: None,
            });
            panel.set_phase(0);
            panel.set_playing("".into());
            panel.set_problem("".into());
            self.ui().set_sheet("find-voice".into());
            return;
        }
        if self.ui().get_sheet() != "find-voice" {
            return;
        }
        let Some(session) = self.calibration.as_mut().filter(|s| s.id == id) else {
            return;
        };
        if action == "stop" {
            session.stop.store(true, Ordering::Relaxed);
            session.events = None;
            panel.set_playing("".into());
            return;
        }
        if session.events.is_some() {
            return;
        }
        session.stop = Arc::default();
        let stop = session.stop.clone();
        let (tx, rx) = channel();
        panel.set_problem("".into());
        if action == "record" {
            if self.monitor.is_some() || self.noise.is_some() {
                panel.set_problem("Stop monitoring and test sounds before recording.".into());
                return;
            }
            if panel.get_ready() && panel.get_muted() {
                panel.set_problem("Unmute this microphone before recording.".into());
                return;
            }
            session.take = None;
            session.events = Some(rx);
            panel.set_elapsed(0.);
            panel.set_phase(1);
            thread::spawn(move || {
                let result = voice::capture_take(&id, &stop, |count| {
                    let _ = tx.send(Event::Progress(count));
                });
                let _ = tx.send(Event::Take(result));
            });
            return;
        }
        let Some(take) = &session.take else { return };
        match action {
            "apply" => {
                let fx = take.fx.clone();
                self.calibration = None;
                self.store_effects(id, fx);
                self.ui().set_sheet("".into());
            }
            "original" | "preview" => {
                let samples = if action == "original" {
                    take.original.clone()
                } else {
                    take.preview.clone()
                };
                panel.set_playing(action.into());
                session.events = Some(rx);
                thread::spawn(move || {
                    let _ = tx.send(Event::Played(voice::audition(samples, &stop)));
                });
            }
            _ => {}
        }
    }

    pub(super) fn poll_calibration(&mut self) {
        let Some(session) = &self.calibration else {
            return;
        };
        if self.ui().get_sheet() != "find-voice"
            || self.ui.window().is_minimized()
            || self.selected_audio().is_none_or(|d| d.id != session.id)
        {
            self.calibration = None;
            if self.ui().get_sheet() == "find-voice" {
                self.ui().set_sheet("".into());
            }
            return;
        }
        let panel = Endpoint::get(&self.ui);
        let session = self.calibration.as_mut().unwrap();
        while let Some(event) = session.events.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match event {
                Event::Progress(n) => panel.set_elapsed(n as f32 / RATE as f32),
                Event::Take(result) => {
                    session.events = None;
                    match result {
                        Err(e) => {
                            panel.set_problem(e.into());
                            panel.set_phase(0);
                        }
                        Ok(take) => {
                            let [lo, mid, hi] = take.fx.tone;
                            panel.set_readings(
                                format!(
                                    "Room {} dBFS   ·   Speech {} dBFS",
                                    take.noise_db, take.voice_db
                                )
                                .into(),
                            );
                            panel.set_recommendation(
                                format!("Bass {lo:+} dB     Mids {mid:+} dB     Treble {hi:+} dB")
                                    .into(),
                            );
                            panel.set_processing(
                                format!(
                                    "Noise reduction {}   ·   Output gain {}%",
                                    if take.fx.denoise { "on" } else { "off" },
                                    take.fx.voice_level.unwrap_or(100)
                                )
                                .into(),
                            );
                            session.take = Some(take);
                            panel.set_phase(2);
                        }
                    }
                }
                Event::Played(result) => {
                    session.events = None;
                    panel.set_playing("".into());
                    if let Err(e) = result {
                        panel.set_problem(e.into());
                    }
                }
            }
        }
    }
}
