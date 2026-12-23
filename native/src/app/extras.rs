//! The lights of the mouse, the microphone and the keyboard, and the keyboard's triggers. One
//! thread talks to them, so that a device which is slow or asleep never holds up the window.
use super::{State, engine, period_of, post, speed_of, win, with};
use crate::Extras;
use openperipherals::{
    hid::lamps::{Lamp, Model},
    model::{Effect, Light, RAINBOW},
};
use slint::Global;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};
mod qk;

pub(super) const MOUSE: i32 = 1;
pub(super) const ORB: i32 = 2;
pub(super) const KEYBOARD: i32 = 3;
/// How often the lights are looked after.
const LOOK: Duration = Duration::from_secs(2);
/// A keyboard stores its light, so it gets only the colour someone stops at.
const SETTLE: Duration = Duration::from_millis(450);

pub(super) enum Job {
    /// Read the keyboard's lights, or its triggers.
    Inspect(bool),
    /// Set the keyboard's triggers: what, and three numbers.
    Keys(String, [i32; 3]),
    /// Effect, brightness, rainbow and colour of the keyboard.
    Board(i32, i32, i32, bool, [u8; 3]),
    /// The own light of a device, or whatever it does by itself.
    Choose(i32, Option<Light>),
    /// A light for the whole desk, or the own one again. Nobody waits for the answer.
    Paint(i32, Option<Light>),
    /// A colour for this moment. True: also look for devices that were missing.
    Pulse(bool, [u8; 3]),
    /// The device has come back and may have forgotten its light.
    Again(i32),
}
/// One is on its way. The next waits for it, so that they never pile up.
pub(super) static PULSING: AtomicBool = AtomicBool::new(false);

/// The name a light is saved under.
fn key(kind: i32) -> &'static str {
    if kind == MOUSE { "g502" } else { "yeti-orb" }
}

/// What a device shows before someone chooses.
fn first() -> Light {
    Light { color: [82, 218, 218], effect: Effect::Solid, ..Light::default() }
}

const EFFECTS: [Effect; 4] = [Effect::Solid, Effect::Breathing, Effect::Cycle, Effect::Off];

/// The lights of one device and what they should be.
struct Holder {
    kind: i32,
    lamp: Option<Lamp>,
    own: Option<Light>,
    painted: Option<Light>,
    next: Instant,
    /// When another program last changed the light, how often it has lately, and that it is not
    /// put back yet.
    touched: Option<Instant>,
    fights: u32,
    undo: bool,
}

impl Holder {
    fn new(kind: i32) -> Self {
        Holder { kind, lamp: None, own: None, painted: None, next: Instant::now(), touched: None, fights: 0, undo: false }
    }
    fn wish(&self) -> Option<Light> {
        self.painted.or(self.own)
    }
    fn lamp(&mut self) -> Result<&mut Lamp, String> {
        if self.lamp.is_none() {
            self.lamp = Some(Lamp::open(if self.kind == MOUSE { Model::G502 } else { Model::YetiOrb })?);
        }
        Ok(self.lamp.as_mut().unwrap())
    }
    fn show(&mut self, light: &Light, passing: bool) -> Result<(), String> {
        let known = self.lamp.is_some();
        let mut done = self.lamp().and_then(|l| l.set(light, passing));
        if done.is_err() && known {
            // It may have been away and come back.
            self.lamp = None;
            done = self.lamp().and_then(|l| l.set(light, passing));
        }
        if done.is_err() {
            self.lamp = None;
        }
        done
    }
    fn apply(&mut self) -> Result<(), String> {
        self.undo = false;
        match self.wish() {
            Some(l) => self.show(&l, false),
            None => match self.lamp().and_then(Lamp::release) {
                Ok(true) => Ok(()),
                // Without lights of its own it would keep the last colour of the desk.
                Ok(false) => self.show(&first(), false),
                Err(e) => {
                    self.lamp = None;
                    Err(e)
                }
            },
        }
    }
    /// Put the light back when the device was away or another program has changed it.
    fn look_after(&mut self) {
        if self.wish().is_none() {
            return;
        }
        let touched = match self.lamp.as_mut().map(Lamp::touched) {
            Some(Ok(t)) => t,
            Some(Err(_)) => {
                self.lamp = None;
                false
            }
            None => false,
        };
        let now = Instant::now();
        if touched {
            // Two programs must not race for the same light.
            let calm = self.touched.replace(now).is_none_or(|t| now - t > Duration::from_secs(60));
            self.fights = if calm { 0 } else { (self.fights + 1).min(7) };
            self.next = now + Duration::from_millis(500) * (1 << self.fights);
            self.undo = true;
        }
        // The mouse says itself when it is back.
        if now >= self.next && (self.undo || self.lamp.is_none() && self.kind == ORB) {
            let _ = self.apply();
            self.next = Instant::now() + Duration::from_secs(15);
        }
    }
}

fn work(rx: Receiver<Job>) {
    let mut lamps = [Holder::new(MOUSE), Holder::new(ORB)];
    // A keyboard can fail to answer. The panel then shows what was last read or applied.
    let mut known: [qk::Settings; 2] = Default::default();
    let mut board: Option<(Instant, Job)> = None;
    let mut waiting = VecDeque::new();
    loop {
        if waiting.is_empty() {
            let idle = if lamps.iter().any(|l| l.wish().is_some()) { LOOK } else { Duration::from_secs(3600) };
            let wait = board.as_ref().map_or(idle, |(at, _)| at.saturating_duration_since(Instant::now()));
            match rx.recv_timeout(wait) {
                Ok(j) => waiting.push_back(j),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        waiting.extend(rx.try_iter());
        if let Some((_, j)) = board.take_if(|(at, _)| *at <= Instant::now()) {
            keyboard(j, &mut known);
        }
        for l in &mut lamps {
            l.look_after();
        }
        let Some(job) = waiting.pop_front() else { continue };
        match job {
            // While someone moves a slider only the last colour counts.
            Job::Choose(kind, _) if waiting.iter().any(|j| matches!(j, Job::Choose(k, _) if *k == kind)) => {}
            Job::Choose(kind, light) => {
                let Some(l) = lamps.iter_mut().find(|l| l.kind == kind) else { continue };
                (l.own, l.painted) = (light, None);
                let done = l.apply();
                tell(kind, match done {
                    Ok(()) => "",
                    Err(_) if kind == MOUSE => "Your mouse does not answer. Move it to wake it, and it gets this light.",
                    Err(_) => "Your Yeti Orb does not answer. Plug it in again, and it gets this light.",
                });
            }
            Job::Paint(KEYBOARD, light) => {
                board=None;
                if let Some(l) = light {
                    let rainbow = l.effect == Effect::Cycle;
                    let _ = qk::light(if rainbow { 2 } else { 0 }, l.brightness.into(), 50, rainbow, l.color);
                }
            }
            Job::Paint(kind, light) => {
                let Some(l) = lamps.iter_mut().find(|l| l.kind == kind) else { continue };
                l.painted = light;
                let _ = l.apply();
            }
            Job::Pulse(find, color) => {
                for l in &mut lamps {
                    let beat = Light { color, ..first() };
                    l.painted = Some(beat);
                    if l.lamp.is_some() || find {
                        let _ = l.show(&beat, true);
                    }
                }
                PULSING.store(false, Ordering::Relaxed);
            }
            Job::Again(kind) => {
                if let Some(l) = lamps.iter_mut().find(|l| l.kind == kind && l.wish().is_some()) {
                    l.lamp = None;
                    let _ = l.apply();
                }
            }
            Job::Board(..) => board = Some((Instant::now() + SETTLE, job)),
            Job::Keys(..) | Job::Inspect(_) => {
                if let Some((_, j)) = board.take() {
                    keyboard(j, &mut known);
                }
                keyboard(job, &mut known);
            }
        }
    }
}

fn tell(kind: i32, text: &'static str) {
    post(move |s| {
        if s.ui.get_light_kind() == kind {
            Extras::get(&s.ui).set_status(text.into());
        }
    });
}

/// `known`: the lights and the triggers.
fn keyboard(job: Job, known: &mut [qk::Settings; 2]) {
    let (place, read, result) = match job {
        Job::Inspect(triggers) => {
            let place = triggers as usize;
            let result = qk::inspect(triggers).map(|mut s| {
                let status = std::mem::take(&mut s.status);
                known[place] = s;
                status
            });
            (place, true, result)
        }
        Job::Board(mode, level, speed, rainbow, rgb) => {
            let result = qk::light(mode,level,speed,rainbow,rgb);
            if result.is_ok() {
                known[0].applied("light", mode, level, rainbow as i32, rgb);
                known[0].speed=speed;
            }
            (0, false, result)
        }
        Job::Keys(op, [a, b, c]) => {
            let result = qk::run(&op, a, b, c);
            if result.is_ok() {
                known[1].applied(&op, a, b, c, [0; 3]);
            }
            (1, false, result)
        }
        _ => return,
    };
    let settings = known[place].clone();
    post(move |s| {
        let panel = Extras::get(&s.ui);
        if s.ui.get_light_kind() != KEYBOARD || (s.ui.get_trigger_view() != (place==1)) {
            return;
        }
        if read {
            panel.set_mode(settings.mode);
            panel.set_pair(settings.pair);
            panel.set_travel(settings.travel);
            panel.set_sensitivity(settings.reset);
            panel.set_level(settings.level);
            panel.set_speed(settings.speed);
            panel.set_rainbow(settings.rainbow);
            let [r, g, b] = settings.rgb;
            panel.set_tint(slint::Color::from_rgb_u8(r, g, b));
        }
        panel.set_busy(false);
        panel.set_status(result.unwrap_or_else(String::from).into());
    });
}

/// For trying the window without touching real devices.
fn pretend(rx: Receiver<Job>) {
    for job in rx {
        match job {
            Job::Inspect(_) | Job::Keys(..) => post(|s| {
                let panel = Extras::get(&s.ui);
                panel.set_busy(false);
                panel.set_status("Pretend device.".into());
            }),
            Job::Pulse(..) => PULSING.store(false, Ordering::Relaxed),
            _ => {}
        }
    }
}

impl State {
    pub(super) fn connect_extras(&self) -> Sender<Job> {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::spawn(move || if engine::demo() { pretend(rx) } else { work(rx) });
        for kind in [MOUSE, ORB] {
            if let Some(l) = self.s.lamps.get(key(kind)) {
                let _ = tx.send(Job::Choose(kind, Some(*l)));
            }
        }
        let panel = Extras::get(&self.ui);
        panel.on_link(|| win::open("https://he.qwertykey.eu/"));
        panel.on_open(|triggers| {
            with(|s| s.show_extras(triggers));
        });
        panel.on_run(|op, a, b, c| {
            with(|s| {
                let panel = Extras::get(&s.ui);
                if !panel.get_busy() {
                    panel.set_busy(true);
                    panel.set_status("Working…".into());
                    s.light_job(Job::Keys(op.into(), [a, b, c]));
                }
            });
        });
        panel.on_light(|| {
            with(State::choose_light);
        });
        panel.on_release(|| {
            with(|s| {
                let kind = s.ui.get_light_kind();
                s.s.lamps.remove(key(kind));
                s.keep_own(kind);
                s.light_job(Job::Choose(kind, None));
                s.show_extras(false);
            });
        });
        tx
    }

    /// The device leaves the colour of the desk.
    fn keep_own(&mut self, kind: i32) {
        self.s.desk.own_lights[(kind == ORB) as usize] = true;
        self.dirty();
    }

    pub(super) fn light_job(&self, job: Job) {
        if let Some(t) = &self.desk.lights {
            let _ = t.send(job);
        }
    }

    /// Fill the page with what the selected device shows.
    fn show_extras(&self, triggers: bool) {
        let kind = self.ui.get_light_kind();
        let panel = Extras::get(&self.ui);
        if kind == KEYBOARD {
            panel.set_busy(true);
            panel.set_status("Checking device…".into());
            return self.light_job(Job::Inspect(triggers));
        }
        let own = self.s.lamps.get(key(kind));
        let l = own.copied().unwrap_or_else(first);
        panel.set_busy(false);
        panel.set_status("".into());
        panel.set_chosen(own.is_some());
        panel.set_rainbow(false);
        panel.set_mode(EFFECTS.iter().position(|e| *e == l.effect).unwrap_or(0) as i32);
        panel.set_level(l.brightness as i32);
        panel.set_speed(speed_of(l.period_ms) as i32);
        let [r, g, b] = l.color;
        panel.set_tint(slint::Color::from_rgb_u8(r, g, b));
    }

    /// The page has a new light for the selected device.
    fn choose_light(&mut self) {
        let kind = self.ui.get_light_kind();
        let panel = Extras::get(&self.ui);
        let (mode, level, tint) = (panel.get_mode(), panel.get_level(), panel.get_tint());
        let color = [tint.red(), tint.green(), tint.blue()];
        if kind == KEYBOARD {
            if panel.get_busy() {return}
            let speed=panel.get_speed();
            let rainbow=panel.get_rainbow();
            panel.set_status("Saving lighting…".into());
            if self.s.desk.keyboard_light {
                // A manual keyboard choice should survive reconnect and restart.
                self.s.desk.keyboard_light=false;
                self.dirty();
                self.sync_desk();
            }
            return self.light_job(Job::Board(mode, level, speed, rainbow, color));
        }
        if !matches!(kind, MOUSE | ORB) {
            return;
        }
        let light = Light {
            color,
            effect: EFFECTS.get(mode as usize).copied().unwrap_or(Effect::Solid),
            brightness: level.clamp(1, 100) as u8,
            period_ms: period_of(panel.get_speed() as f32),
        };
        panel.set_chosen(true);
        self.s.lamps.insert(key(kind).into(), light);
        self.keep_own(kind);
        self.light_job(Job::Choose(kind, Some(light)));
    }
}

/// The light for a colour of the desk.
pub(super) fn light_of(color: [u8; 3], like: Light) -> Light {
    Light { color, effect: if color == RAINBOW { Effect::Cycle } else { Effect::Solid }, ..like }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_desk_goes_before_the_own_light() {
        let mut h = Holder::new(ORB);
        assert_eq!(h.wish(), None);
        h.own = Some(first());
        h.painted = Some(light_of([255, 0, 0], first()));
        assert_eq!(h.wish().unwrap().color, [255, 0, 0]);
        h.painted = None;
        assert_eq!(h.wish(), Some(first()));
    }
    #[test]
    fn rainbow_is_a_colour_of_the_desk() {
        assert_eq!(light_of(RAINBOW, first()).effect, Effect::Cycle);
        assert_eq!(light_of([1, 0, 0], first()).effect, Effect::Solid);
    }
    #[test]
    fn lights_and_triggers_are_remembered_apart() {
        let mut known: [qk::Settings; 2] = Default::default();
        known[0].applied("light", 2, 50, 1, [1, 2, 3]);
        known[1].applied("keys", 1, 12, 5, [0; 3]);
        assert_eq!((known[0].mode, known[0].level, known[0].rainbow, known[0].rgb), (2, 50, true, [1, 2, 3]));
        assert_eq!((known[1].mode, known[1].travel, known[1].reset), (1, 12, 5));
    }
}
