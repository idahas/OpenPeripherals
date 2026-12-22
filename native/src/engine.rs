//! The worker that owns the headset: finds it, watches it and sends settings to it.
use crate::{
    eq,
    hid::{
        Caps, Headset, HidError, Status,
        registry::{Finder, UsbFinder},
    },
    model::{DeviceSettings, EqState, FREQS, Output},
};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

const SCAN: Duration = Duration::from_secs(3);
/// Short enough to notice a headset that is switched off and on again: it forgets its lighting.
const POLL_ON: Duration = Duration::from_secs(5);
/// Models that cannot say whether they are in use. The time is for finding another headset.
const POLL_BLIND: Duration = Duration::from_secs(15);
const POLL_OFF: Duration = Duration::from_secs(5);
/// The G733 stores its equalizer in permanent memory, so wait until the user has finished.
const EQ_DELAY: Duration = Duration::from_millis(600);
const DELAY: Duration = Duration::from_millis(60);
const RETRY: Duration = Duration::from_secs(2);
const TRIES: u8 = 3;

pub enum Command {
    /// Everything saved for the headset with this key.
    Apply(String, DeviceSettings),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Connected { key: String, name: String, caps: Caps },
    /// `current` is what the headset had stored, read when it came online.
    Status { status: Status, caps: Caps, current: Option<Box<DeviceSettings>> },
    Disconnected,
    Error(String),
}

struct Active {
    h: Box<dyn Headset>,
    status: Status,
    want: DeviceSettings,
    sent_eq: Option<Vec<i8>>,
    sent: DeviceSettings,
    due_eq: Option<Instant>,
    due: Option<Instant>,
    /// How often sending has failed in a row.
    tries: u8,
    /// One poll went unanswered. Only the second in a row counts as switched off.
    missed: bool,
}

/// The gains the headset should play: flat while the equalizer runs system-wide, so it is
/// never applied twice.
fn headset_eq(e: &EqState) -> EqState {
    EqState { on: e.on && e.output == Output::Headset, ..e.clone() }
}

impl Active {
    /// Returns what went wrong for good. A headset that is only busy is tried again.
    fn send(&mut self, now: Instant) -> Vec<HidError> {
        if !self.status.online {
            return vec![];
        }
        let (mut errors, mut errors_eq) = (vec![], vec![]);
        let had_work = self.due.is_some_and(|t| t <= now) || self.due_eq.is_some_and(|t| t <= now);
        let caps = self.h.caps();
        if self.due.is_some_and(|t| t <= now) {
            self.due = None;
            if let Some(v) = self.want.sidetone.filter(|_| caps.sidetone != Default::default())
                && self.sent.sidetone != Some(v)
            {
                match self.h.set_sidetone(v) {
                    Ok(()) => self.sent.sidetone = Some(v),
                    Err(e) => errors.push(e),
                }
            }
            if let Some(v) = self.want.auto_off.filter(|_| caps.auto_off)
                && self.sent.auto_off != Some(v)
            {
                match self.h.set_auto_off(v) {
                    Ok(()) => self.sent.auto_off = Some(v),
                    Err(e) => errors.push(e),
                }
            }
            if let Some(v) = self.want.light.filter(|_| caps.light)
                && self.sent.light != Some(v)
            {
                match self.h.set_light(&v) {
                    Ok(()) => self.sent.light = Some(v),
                    Err(e) => errors.push(e),
                }
            }
        }
        if self.due_eq.is_some_and(|t| t <= now) {
            self.due_eq = None;
            if let Some(e) = self.want.eq.as_ref().filter(|_| caps.eq) {
                let e = headset_eq(e);
                let gains = eq::gains_at(&e, &FREQS);
                if self.sent_eq.as_ref() != Some(&gains) {
                    match self.h.set_eq(&e) {
                        Ok(()) => self.sent_eq = Some(gains),
                        Err(e) => errors_eq.push(e),
                    }
                }
            }
        }
        let passing = |l: &[HidError]| l.iter().any(|e| matches!(e, HidError::Timeout | HidError::Device(_)));
        let again = (passing(&errors), passing(&errors_eq));
        errors.append(&mut errors_eq);
        if errors.is_empty() {
            if had_work {
                self.tries = 0;
            }
        } else if (again.0 || again.1) && self.tries < TRIES {
            self.tries += 1;
            if again.0 {
                self.due.get_or_insert(now + RETRY);
            }
            if again.1 {
                self.due_eq.get_or_insert(now + RETRY);
            }
            errors.retain(|e| !matches!(e, HidError::Timeout | HidError::Device(_)));
        }
        errors
    }
}

pub struct Core {
    finder: Box<dyn Finder>,
    emit: Box<dyn Fn(Event) + Send>,
    active: Option<Active>,
    next_check: Instant,
    /// Where and when a command was last refused as if the receiver were gone.
    refused: Option<(String, Instant)>,
}

impl Core {
    pub fn new(finder: Box<dyn Finder>, emit: Box<dyn Fn(Event) + Send>, now: Instant) -> Self {
        Core { finder, emit, active: None, next_check: now, refused: None }
    }

    pub fn command(&mut self, c: Command, now: Instant) {
        let Some(a) = &mut self.active else { return };
        match c {
            Command::Apply(key, want) => {
                if key != a.h.key() {
                    return;
                }
                if want.eq != a.want.eq {
                    a.due_eq = Some(now + EQ_DELAY);
                }
                if (want.light, want.sidetone, want.auto_off) != (a.want.light, a.want.sidetone, a.want.auto_off) {
                    // Keep the earlier deadline so a slider is heard while it moves.
                    a.due.get_or_insert(now + DELAY);
                }
                a.tries = 0;
                a.want = want;
            }
        }
    }

    fn adopt(&mut self, h: Box<dyn Headset>, status: Status, now: Instant) {
        (self.emit)(Event::Connected { key: h.key().into(), name: h.name().into(), caps: h.caps() });
        self.active = Some(Active {
            h,
            status: Status::default(),
            want: DeviceSettings::default(),
            sent_eq: None,
            sent: DeviceSettings::default(),
            due_eq: None,
            due: None,
            tries: 0,
            missed: false,
        });
        self.update(status, true, now);
    }

    fn update(&mut self, status: Status, first: bool, now: Instant) {
        let Some(a) = &mut self.active else { return };
        let came_online = status.online && !a.status.online;
        let changed = first || status != a.status;
        a.status = status;
        let current = came_online.then(|| Box::new(a.h.read_current()));
        if came_online {
            // The headset may have been reset or used elsewhere while it was away.
            a.sent = DeviceSettings::default();
            a.sent_eq = None;
            a.due = Some(now);
            a.due_eq = Some(now);
            a.tries = 0;
        }
        let blind = !a.h.caps().battery;
        if changed {
            (self.emit)(Event::Status { status, caps: a.h.caps(), current });
        }
        self.next_check = now + if status.online && blind { POLL_BLIND } else if status.online { POLL_ON } else { POLL_OFF };
    }

    /// Do whatever is due. Returns how long nothing else will be.
    pub fn step(&mut self, now: Instant) -> Duration {
        if now >= self.next_check {
            self.check(now);
        }
        let mut next = self.next_check;
        if let Some(a) = &mut self.active {
            let errors = a.send(now);
            if errors.iter().any(|e| matches!(e, HidError::Lost(_))) {
                // The old connection is dead, even if the same receiver is already back. If a new
                // one is refused as well, the headset just does not take the command.
                let path = a.h.path().to_string();
                let again = self.refused.take().is_some_and(|(p, t)| p == path && now < t + Duration::from_secs(30));
                self.refused = Some((path, now));
                if !again {
                    self.lost(now);
                    return SCAN;
                }
            }
            if !errors.is_empty() {
                // Find out soon whether the headset is still there.
                self.next_check = now + Duration::from_secs(1);
                next = self.next_check;
                errors.iter().for_each(|e| (self.emit)(Event::Error(e.to_string())));
            }
            if a.status.online {
                next = [a.due, a.due_eq].into_iter().flatten().fold(next, Instant::min);
            }
        }
        next.saturating_duration_since(now)
    }

    fn lost(&mut self, now: Instant) {
        self.active = None;
        (self.emit)(Event::Disconnected);
        self.next_check = now + SCAN;
    }

    fn check(&mut self, now: Instant) {
        self.next_check = now + SCAN;
        let Some(a) = &mut self.active else {
            if let Some((h, status)) = self.finder.find(None) {
                self.adopt(h, status, now);
            }
            return;
        };
        let path = a.h.path().to_string();
        let polled = if self.finder.present(&path) { a.h.poll() } else { Err(HidError::Lost("unplugged".into())) };
        match polled {
            Ok(status) => {
                if !status.online && a.status.online && !a.missed {
                    a.missed = true;
                    self.next_check = now + Duration::from_secs(1);
                    return;
                }
                if std::mem::take(&mut a.missed) && status.online {
                    // Perhaps off and on again: lighting and sidetone may be gone. The equalizer
                    // is in permanent memory.
                    a.sent = DeviceSettings::default();
                    a.due = Some(now);
                }
                let blind = !a.h.caps().battery;
                self.update(status, false, now);
                // This one is off or cannot say: another headset may be in use.
                let better = |h: &dyn Headset, s: &Status| s.online && (!status.online || h.caps().battery);
                if (!status.online || blind)
                    && let Some((h, s)) = self.finder.find(Some(&path)).filter(|(h, s)| better(&**h, s))
                {
                    self.adopt(h, s, now);
                }
            }
            Err(_) => {
                self.lost(now);
                self.next_check = now + Duration::from_secs(1);
            }
        }
    }
}

pub struct Engine {
    tx: Sender<Command>,
}

impl Engine {
    pub fn spawn(emit: impl Fn(Event) + Send + 'static) -> Engine {
        let (tx, rx) = channel();
        thread::Builder::new().name("headset".into()).spawn(move || run(rx, Box::new(emit))).expect("thread");
        Engine { tx }
    }

    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
}

/// With a pretend headset nothing on the PC is changed either.
pub fn demo() -> bool {
    cfg!(debug_assertions) && std::env::var_os("OPENPERIPHERALS_DEMO").is_some()
}

fn run(rx: Receiver<Command>, emit: Box<dyn Fn(Event) + Send>) {
    #[cfg(debug_assertions)]
    if demo() {
        return serve(rx, Box::new(crate::hid::demo::Demo), emit);
    }
    let finder = match UsbFinder::new() {
        Ok(f) => f,
        Err(e) => return emit(Event::Error(format!("Windows did not allow access to USB devices: {e}"))),
    };
    serve(rx, Box::new(finder), emit)
}

fn serve(rx: Receiver<Command>, finder: Box<dyn Finder>, emit: Box<dyn Fn(Event) + Send>) {
    let mut core = Core::new(finder, emit, Instant::now());
    loop {
        let wait = core.step(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(c) => core.command(c, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::{Result, Sidetone};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct World {
        online: bool,
        plugged: bool,
        /// Errors the next commands end with.
        fail: Vec<HidError>,
        calls: Vec<String>,
        events: Vec<Event>,
    }
    type Shared = Arc<Mutex<World>>;

    struct Dummy(Shared);
    impl Headset for Dummy {
        fn name(&self) -> &str {
            "Dummy"
        }
        fn key(&self) -> &str {
            "dummy"
        }
        fn path(&self) -> &str {
            "path"
        }
        fn caps(&self) -> Caps {
            Caps { battery: true, sidetone: Sidetone::Levels, auto_off: true, eq: true, light: true }
        }
        fn poll(&mut self) -> Result<Status> {
            let online = self.0.lock().unwrap().online;
            Ok(Status { online, battery: online.then_some(50), charging: false })
        }
        fn set_sidetone(&mut self, v: u8) -> Result<()> {
            let mut w = self.0.lock().unwrap();
            w.calls.push(format!("sidetone {v}"));
            w.fail.pop().map_or(Ok(()), Err)
        }
        fn set_eq(&mut self, e: &EqState) -> Result<()> {
            self.0.lock().unwrap().calls.push(format!("eq {:?}", eq::gains_at(e, &FREQS)[0]));
            Ok(())
        }
    }

    struct DummyFinder(Shared);
    impl Finder for DummyFinder {
        fn find(&mut self, skip: Option<&str>) -> Option<(Box<dyn Headset>, Status)> {
            if skip.is_some() || !self.0.lock().unwrap().plugged {
                return None;
            }
            let mut h = Dummy(self.0.clone());
            let s = h.poll().unwrap();
            Some((Box::new(h), s))
        }
        fn present(&mut self, _: &str) -> bool {
            self.0.lock().unwrap().plugged
        }
    }

    fn start(online: bool) -> (Core, Shared, Instant) {
        let w: Shared = Arc::new(Mutex::new(World { online, plugged: true, ..World::default() }));
        let (e, t) = (w.clone(), Instant::now());
        let mut core =
            Core::new(Box::new(DummyFinder(w.clone())), Box::new(move |ev| e.lock().unwrap().events.push(ev)), t);
        core.step(t);
        (core, w, t)
    }

    fn eq(first: f32) -> EqState {
        let mut g = [0.; 10];
        g[0] = first;
        EqState { output: Output::Headset, ..EqState::from_gains("x", &g) }
    }

    fn apply(eq: Option<EqState>, sidetone: Option<u8>) -> Command {
        Command::Apply("dummy".into(), DeviceSettings { eq, sidetone, ..Default::default() })
    }

    fn calls(w: &Shared) -> Vec<String> {
        std::mem::take(&mut w.lock().unwrap().calls)
    }

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_new_headset_is_left_alone() {
        let (mut core, w, t) = start(true);
        core.command(apply(None, None), t);
        core.step(t + MS(5000));
        assert!(calls(&w).is_empty());
        assert!(matches!(w.lock().unwrap().events[..], [Event::Connected { .. }, Event::Status { .. }]));
    }

    #[test]
    fn dragging_the_equalizer_writes_once() {
        let (mut core, w, t) = start(true);
        for i in 0..5 {
            core.command(apply(Some(eq(i as f32)), None), t + MS(i * 100));
            core.step(t + MS(i * 100));
        }
        core.step(t + MS(900));
        assert!(calls(&w).is_empty(), "still within 600 ms of the last change");
        core.step(t + MS(1001));
        assert_eq!(calls(&w), ["eq 4"]);
        // Renaming a preset changes no sound, so nothing is written.
        core.command(apply(Some(EqState { preset: "y".into(), ..eq(4.) }), None), t + MS(1100));
        core.step(t + MS(2000));
        assert!(calls(&w).is_empty());
    }

    #[test]
    fn system_wide_equalizer_keeps_the_headset_flat() {
        let (mut core, w, t) = start(true);
        core.command(apply(Some(EqState { output: Output::System, ..eq(6.) }), None), t);
        core.step(t + MS(700));
        assert_eq!(calls(&w), ["eq 0"]);
    }

    #[test]
    fn saved_values_are_sent_again_after_switching_off_and_on() {
        let (mut core, w, t) = start(true);
        core.command(apply(Some(eq(3.)), Some(40)), t);
        core.step(t + MS(700));
        assert_eq!(calls(&w), ["sidetone 40", "eq 3"]);
        w.lock().unwrap().online = false;
        core.step(t + MS(20_000));
        assert!(!matches!(w.lock().unwrap().events.last(), Some(Event::Status { status, .. }) if !status.online));
        core.step(t + MS(21_000));
        assert!(matches!(w.lock().unwrap().events.last(), Some(Event::Status { status, .. }) if !status.online));
        core.command(apply(Some(eq(3.)), Some(60)), t + MS(21_100));
        core.step(t + MS(22_000));
        assert!(calls(&w).is_empty(), "nothing is sent to a headset that is off");
        w.lock().unwrap().online = true;
        core.step(t + MS(27_000));
        assert_eq!(calls(&w), ["sidetone 60", "eq 3"]);
    }

    #[test]
    fn unplugging_is_noticed() {
        let (mut core, w, t) = start(true);
        w.lock().unwrap().plugged = false;
        core.step(t + MS(21_000));
        assert_eq!(w.lock().unwrap().events.last(), Some(&Event::Disconnected));
        w.lock().unwrap().plugged = true;
        core.step(t + MS(23_000));
        assert!(matches!(w.lock().unwrap().events.last(), Some(Event::Status { .. })));
    }

    #[test]
    fn a_busy_headset_is_tried_again() {
        let (mut core, w, t) = start(true);
        w.lock().unwrap().fail = vec![HidError::Timeout];
        core.command(apply(None, Some(40)), t);
        core.step(t + MS(100));
        core.step(t + MS(2200));
        core.step(t + MS(4900));
        assert_eq!(calls(&w), ["sidetone 40", "sidetone 40"]);
        assert!(!w.lock().unwrap().events.iter().any(|e| matches!(e, Event::Error(_))));
        // It gives up and says so if it never works.
        w.lock().unwrap().fail = vec![HidError::Device(5); 9];
        core.command(apply(None, Some(50)), t + MS(4900));
        for i in 0..20 {
            core.step(t + MS(5000 + i * 1000));
        }
        assert_eq!(calls(&w).len(), 1 + TRIES as usize);
        assert!(w.lock().unwrap().events.iter().any(|e| matches!(e, Event::Error(_))));
    }

    #[test]
    fn a_quick_restart_gets_its_settings_again() {
        let (mut core, w, t) = start(true);
        core.command(apply(Some(eq(3.)), Some(40)), t);
        core.step(t + MS(700));
        calls(&w);
        w.lock().unwrap().online = false;
        core.step(t + MS(5100));
        w.lock().unwrap().online = true;
        core.step(t + MS(6200));
        assert_eq!(calls(&w), ["sidetone 40"]);
    }

    #[test]
    fn a_command_that_is_always_refused_does_not_loop() {
        let (mut core, w, t) = start(true);
        w.lock().unwrap().fail = vec![HidError::Lost("x".into()); 50];
        core.command(apply(None, Some(40)), t);
        for i in 1..30 {
            let connected = matches!(w.lock().unwrap().events.last(), Some(Event::Status { .. }));
            core.step(t + MS(i * 1000));
            if connected {
                // The window answers every new connection with the saved settings.
                core.command(apply(None, Some(40)), t + MS(i * 1000));
            }
        }
        let w = w.lock().unwrap();
        assert_eq!(w.events.iter().filter(|e| matches!(e, Event::Disconnected)).count(), 1);
        assert!(w.events.iter().any(|e| matches!(e, Event::Error(_))));
    }

    #[test]
    fn a_dead_connection_is_opened_again() {
        let (mut core, w, t) = start(true);
        w.lock().unwrap().fail = vec![HidError::Lost("x".into())];
        core.command(apply(None, Some(40)), t);
        core.step(t + MS(100));
        assert_eq!(w.lock().unwrap().events.last(), Some(&Event::Disconnected));
        core.step(t + MS(3200));
        assert!(matches!(w.lock().unwrap().events.last(), Some(Event::Status { status, .. }) if status.online));
    }

    #[test]
    fn settings_for_another_headset_are_ignored() {
        let (mut core, w, t) = start(true);
        core.command(Command::Apply("other".into(), DeviceSettings { sidetone: Some(9), ..Default::default() }), t);
        core.step(t + MS(700));
        assert!(calls(&w).is_empty());
    }
}
