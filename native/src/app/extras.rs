//! The lights of the mouse, the microphone and the keyboard, and the keyboard's triggers. One
//! thread talks to them, so that a device which is slow or asleep never holds up the window.
use super::{State, engine, period_of, post, speed_of, win, with};
use crate::Extras;
use openperipherals::{
    hid::lamps::{Lamp, Model},
    model::{Effect, KeysBefore, Light, RAINBOW},
};
use slint::Global;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};
pub(super) mod keymap;
pub(super) mod qk;

pub(super) const MOUSE: i32 = 1;
pub(super) const ORB: i32 = 2;
pub(super) const KEYBOARD: i32 = 3;
/// Any other device, see `rig`.
pub(super) const RGB: i32 = 4;
/// How often the lights are looked after.
const LOOK: Duration = Duration::from_secs(2);
/// A keyboard stores its light, so it gets only the colour someone stops at.
const SETTLE: Duration = Duration::from_millis(450);
/// Another program may hold the keyboard. It is asked again, but not forever.
const AGAIN: Duration = Duration::from_secs(15);
const TRIES: u32 = 40;

pub(super) enum Job {
    /// Read the keyboard's lights, or its triggers.
    Inspect(bool),
    /// Set the keyboard's triggers: what, and three numbers.
    Keys(String, [i32; 3], Vec<u8>),
    /// Effect, brightness, rainbow and colour of the keyboard.
    Board(i32, i32, i32, bool, [u8; 3]),
    /// The own light of a device, or whatever it does by itself.
    Choose(i32, Option<Light>),
    /// A light for the whole desk, or the own one again. Nobody waits for the answer.
    Paint(i32, Option<Light>),
    /// A colour for this moment. True: also look for devices that were missing.
    Pulse(i32, bool, [u8; 3]),
    /// Off for now, or as it was again. The last one: the keyboard has been dark since before
    /// the app was started.
    Dark(i32, bool, bool),
    /// The device has come back and may have forgotten its light.
    Again(i32),
    /// Someone looks at the keys, so say how far each one is pressed. See `WATCH`.
    Look,
    /// Read or change what the keys do, paint or measure them.
    Map(keymap::Ask),
    /// Set the triggers for a game, or for none again: how, what to put back first, actuation and
    /// reset of Rapid Trigger, and its keys.
    Game(Option<(String, u8)>, Option<KeysBefore>, (u8, u8), Vec<u8>),
}

/// Someone looks at the keys of the keyboard.
pub(super) static WATCH: AtomicBool = AtomicBool::new(false);
/// How far each key is pressed, in hundredths of a millimetre, while the keyboard says so.
pub(super) static DEPTH: [AtomicU16; 132] = [const { AtomicU16::new(0) }; 132];
/// The keyboard does say so.
pub(super) static LIVE: AtomicBool = AtomicBool::new(false);

/// Lets the keyboard tell about its keys as long as this lives.
struct Listening(qk::Live);
impl Listening {
    fn start() -> Option<Self> {
        let l = qk::Live::open().ok()?;
        LIVE.store(true, Ordering::Relaxed);
        Some(Listening(l))
    }
    /// False: it is gone.
    fn hear(&self) -> bool {
        let mut wait = 8;
        loop {
            match self.0.read(wait) {
                Ok(Some((slot, depth))) => DEPTH[slot as usize].store(depth, Ordering::Relaxed),
                Ok(None) => return true,
                Err(_) => return false,
            }
            wait = 0;
        }
    }
}
impl Drop for Listening {
    fn drop(&mut self) {
        LIVE.store(false, Ordering::Relaxed);
        DEPTH.iter().for_each(|d| d.store(0, Ordering::Relaxed));
    }
}
/// One is on its way. The next waits for it, so that they never pile up.
pub(super) static PULSING: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

/// One thread for each device, so that a slow one holds up none of the others.
#[derive(Clone)]
pub(super) struct Lights {
    mouse: Sender<Job>,
    orb: Sender<Job>,
    keyboard: Sender<Job>,
}

impl Lights {
    pub(super) fn send(&self, job: Job) {
        let to = match job {
            Job::Choose(MOUSE, _) | Job::Paint(MOUSE, _) | Job::Pulse(MOUSE, ..) | Job::Again(MOUSE) | Job::Dark(MOUSE, ..) => &self.mouse,
            Job::Choose(..) | Job::Paint(ORB, _) | Job::Pulse(..) | Job::Again(_) | Job::Dark(ORB, ..) => &self.orb,
            _ => &self.keyboard,
        };
        let _ = to.send(job);
    }
}

/// The name a light is saved under.
pub(super) fn key(kind: i32) -> &'static str {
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
    /// The lights rest for now.
    dark: bool,
}

impl Holder {
    fn new(kind: i32) -> Self {
        Holder { kind, lamp: None, own: None, painted: None, next: Instant::now(), touched: None, fights: 0, undo: false, dark: false }
    }
    fn wish(&self) -> Option<Light> {
        self.painted.or(self.own).map(|l| if self.dark { Light::DARK } else { l })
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
            // The device keeps the light it has stored, not that it is dark now.
            Some(l) => self.show(&l, self.dark),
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
    /// What was there before is still stored in the device, so nothing is written to it.
    fn rest(&mut self, on: bool) {
        if std::mem::replace(&mut self.dark, on) != on && let Some(l) = self.wish() {
            self.undo = false;
            let _ = self.show(&l, true);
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

fn work(rx: Receiver<Job>, kind: i32) {
    let mut lamps: Vec<_> = (kind != KEYBOARD).then(|| Holder::new(kind)).into_iter().collect();
    // A keyboard can fail to answer. The panel then shows what was last read or applied.
    let mut known: [qk::Settings; 2] = Default::default();
    let mut board: Option<(Instant, Job)> = None;
    let mut tries = 0;
    // The keyboard should be dark, it was the app that made it so, and when to try next.
    let (mut dark, mut made, mut due) = (false, false, None::<(Instant, u32)>);
    let mut waiting = VecDeque::new();
    let mut live: Option<Listening> = None;
    let mut live_next = Instant::now();
    loop {
        // A new light for it waits as long as it is dark.
        let next = [board.as_ref().filter(|_| !dark).map(|b| b.0), due.map(|d| d.0)].into_iter().flatten().min();
        let quiet = waiting.is_empty() && next.is_none_or(|at| at > Instant::now());
        if kind == KEYBOARD && quiet && WATCH.load(Ordering::Relaxed) {
            match rx.try_recv() {
                Ok(j) => waiting.push_back(j),
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {
                    if live.is_none() && live_next <= Instant::now() {
                        live = Listening::start();
                        live_next = Instant::now() + Duration::from_secs(5);
                    }
                    match &live {
                        Some(l) if l.hear() => {}
                        Some(_) => live = None,
                        None => std::thread::sleep(Duration::from_millis(50)),
                    }
                    continue;
                }
            }
        }
        // The keyboard does one thing at a time.
        if live.take().is_some() {
            live_next = Instant::now();
        }
        if waiting.is_empty() {
            let idle = if lamps.iter().any(|l| l.wish().is_some()) { LOOK } else { Duration::from_secs(3600) };
            let wait = next.map_or(idle, |at| at.saturating_duration_since(Instant::now()));
            match rx.recv_timeout(wait) {
                Ok(j) => waiting.push_back(j),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        waiting.extend(rx.try_iter());
        if let Some((_, tried)) = due.take_if(|(at, _)| *at <= Instant::now()) && dark != made {
            match qk::dark(dark) {
                Ok(changed) => {
                    made = dark && changed;
                    post(move |s| {
                        if s.s.desk.keyboard_dark != made {
                            s.s.desk.keyboard_dark = made;
                            s.dirty();
                        }
                    });
                }
                Err(_) if tried < TRIES => due = Some((Instant::now() + AGAIN, tried + 1)),
                Err(_) => {}
            }
        }
        if let Some((_, j)) = board.take_if(|(at, _)| !dark && *at <= Instant::now()) {
            match j {
                Job::Paint(_, Some(l)) => {
                    tries += 1;
                    if !paint_keyboard(&l) && tries < TRIES {
                        board = Some((Instant::now() + AGAIN, Job::Paint(KEYBOARD, Some(l))));
                    }
                }
                j => keyboard(j, &mut known),
            }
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
                tries = 0;
                board = light.map(|l| (Instant::now() + SETTLE, Job::Paint(KEYBOARD, Some(l))));
            }
            // A slider that moves: only its last place counts.
            Job::Paint(kind, _) if waiting.iter().any(|j| matches!(j, Job::Paint(k, _) if *k == kind)) => {}
            Job::Paint(kind, light) => {
                let Some(l) = lamps.iter_mut().find(|l| l.kind == kind) else { continue };
                l.painted = light;
                let _ = l.apply();
            }
            Job::Pulse(kind, find, color) => {
                for l in &mut lamps {
                    let beat = Light { color, ..first() };
                    l.painted = Some(beat);
                    if !l.dark && (l.lamp.is_some() || find) {
                        let _ = l.show(&beat, true);
                    }
                }
                PULSING[(kind == ORB) as usize].store(false, Ordering::Relaxed);
            }
            Job::Dark(KEYBOARD, on, before) => {
                (dark, made) = (on, made || before);
                due = Some((Instant::now(), 0));
            }
            Job::Dark(_, on, _) => lamps.iter_mut().for_each(|l| l.rest(on)),
            Job::Again(kind) => {
                if let Some(l) = lamps.iter_mut().find(|l| l.kind == kind && l.wish().is_some()) {
                    l.lamp = None;
                    let _ = l.apply();
                }
            }
            Job::Look => {}
            Job::Map(ask) => {
                let done = keymap::run(ask, |keys| post(move |s| s.on_measured(keys)));
                post(move |s| s.on_map(done));
            }
            Job::Game(wish, mut before, rapid, keys) => {
                let result = game(wish.as_ref().map(|w| w.1), &mut before, rapid, &keys);
                post(move |s| s.on_game_keys(wish, before, result));
            }
            Job::Board(..) => board = Some((Instant::now() + SETTLE, job)),
            Job::Keys(..) | Job::Inspect(_) => {
                if let Some((_, j)) = board.take_if(|(_, j)| matches!(j, Job::Board(..))) {
                    keyboard(j, &mut known);
                }
                keyboard(job, &mut known);
            }
        }
    }
}

/// Returns whether anything was changed. `before` is what still has to be put back.
fn game(plan: Option<u8>, before: &mut Option<KeysBefore>, rapid: (u8, u8), keys: &[u8]) -> Result<bool, &'static str> {
    let mut changed = false;
    if let Some(b) = before {
        changed = b.socd || !b.sets.is_empty();
        qk::restore(b)?;
        *before = None;
    }
    if let Some(p) = plan {
        changed |= qk::game(p, rapid, keys, before)?;
    }
    Ok(changed)
}

/// Give the keyboard the light of the desk. What it showed before is kept for later.
fn paint_keyboard(l: &Light) -> bool {
    let rainbow = l.effect == Effect::Cycle;
    // It knows four steps, and the lowest one is not off.
    let level = i32::from(l.brightness).max(25);
    let mode = if rainbow { 2 } else { 0 };
    let before = qk::inspect(false).ok();
    let same = before.as_ref().is_some_and(|b| {
        (b.mode, b.rainbow, b.level) == (mode, rainbow, (level + 12) / 25 * 25) && (rainbow || b.rgb == l.color)
    });
    let done = same || before.is_some() && qk::light(mode, level, 50, rainbow, l.color).is_ok();
    post(move |s| {
        s.desk.keyboard_lost = !done;
        if let Some(b) = before.filter(|b| done && !same && b.mode >= 0 && s.s.desk.keyboard_before.is_none()) {
            s.s.desk.keyboard_before = Some((b.mode, b.level, b.speed, b.rainbow, b.rgb));
            s.dirty();
        }
        s.sync_desk();
    });
    done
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
        Job::Keys(op, [a, b, c], keys) => {
            let result = qk::run(&op, a, b, c, &keys).map(|(text, done)| {
                known[1].applied(&op, a, b, c, [0; 3]);
                if op == "keys" {
                    known[1].rapid.retain(|k| !done.contains(k));
                    known[1].rapid.extend(done.iter().filter(|_| a == 1));
                    known[1].acts.iter_mut().filter(|k| done.contains(&k.0)).for_each(|k| k.1 = b as u16 * 10);
                }
                text
            });
            (1, false, result)
        }
        _ => return,
    };
    let settings = known[place].clone();
    post(move |s| {
        if place == 1 {
            s.watch_keys();
            s.rapid = settings.rapid.clone();
            s.studio.acts = settings.acts.iter().copied().collect();
            s.show_keys();
        }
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
            Job::Map(_) => post(|s| s.on_map(Ok((Default::default(), "Pretend device.")))),
            _ => {}
        }
    }
}

impl State {
    /// Someone sets the triggers by hand while a game has its own. Those then stay afterwards.
    fn own_triggers(&mut self, op: &str, mode: i32, travel: i32, reset: i32) {
        let t = &mut self.s.triggers;
        if op == "keys" && mode == 1 {
            t.rapid = Some((travel.clamp(1, 33) as u8, reset.clamp(1, 15) as u8));
        }
        if let Some(b) = &mut t.before {
            if op == "pair" { b.socd = false } else { b.sets.clear() }
        }
        self.dirty();
    }

    pub(super) fn connect_extras(&self) -> Lights {
        let start = |kind| {
            let (tx, rx) = std::sync::mpsc::channel::<Job>();
            std::thread::spawn(move || if engine::demo() { pretend(rx) } else { work(rx, kind) });
            tx
        };
        let tx = Lights { mouse: start(MOUSE), orb: start(ORB), keyboard: start(KEYBOARD) };
        for kind in [MOUSE, ORB] {
            if let Some(l) = self.s.lamps.get(key(kind)) {
                tx.send(Job::Choose(kind, Some(*l)));
            }
        }
        if self.s.desk.keyboard_dark {
            tx.send(Job::Dark(KEYBOARD, false, true));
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
                    let keys = s.trigger_keys();
                    s.own_triggers(&op, a, b, c);
                    s.light_job(Job::Keys(op.into(), [a, b, c], keys));
                }
            });
        });
        panel.on_choose_scope(|i| {
            with(|s| {
                s.s.triggers.scope = i.clamp(0, 2) as u8;
                s.dirty();
                s.show_keys();
            });
        });
        panel.on_choose_keys(|what| {
            with(|s| {
                let all = &mut s.s.triggers.keys;
                match what.as_str() {
                    "all" => all.extend(qk::keys().map(|k| k.0)),
                    "letters" => all.extend(qk::keys().filter(|k| k.1.len() == 1 && k.1.as_bytes()[0].is_ascii_uppercase()).map(|k| k.0)),
                    "wasd" => all.extend(qk::WASD),
                    "none" => all.clear(),
                    slot => {
                        let Some(k) = slot.parse().ok().filter(|n| qk::keys().any(|k| k.0 == *n)) else { return };
                        if !all.remove(&k) {
                            all.insert(k);
                        }
                    }
                }
                s.dirty();
                s.show_keys();
            });
        });
        panel.on_light(|| {
            with(State::choose_light);
        });
        panel.on_join(|| {
            with(|s| {
                let kind = s.ui.get_light_kind();
                if kind == RGB {
                    let id = s.lamp_key(kind);
                    s.s.desk.own_rgb.remove(&id);
                } else if matches!(kind, MOUSE | ORB) {
                    s.s.desk.own_lights[(kind == ORB) as usize] = false;
                }
                s.dirty();
                s.repaint();
                s.show_extras(false);
            });
        });
        panel.on_release(|| {
            with(|s| {
                let kind = s.ui.get_light_kind();
                s.s.lamps.remove(&s.lamp_key(kind));
                s.keep_own(kind);
                s.give(kind, None);
                s.show_extras(false);
            });
        });
        tx
    }

    /// The keys that the trigger settings are for.
    pub(super) fn trigger_keys(&self) -> Vec<u8> {
        match self.s.triggers.scope {
            0 => qk::WASD.into(),
            1 => qk::keys().map(|k| k.0).collect(),
            _ => self.s.triggers.keys.iter().copied().filter(|n| qk::keys().any(|k| k.0 == *n)).collect(),
        }
    }

    pub(super) fn show_keys(&self) {
        let panel = Extras::get(&self.ui);
        let mut caps = vec![];
        for (r, row) in qk::ROWS.iter().enumerate() {
            let mut x = 0.;
            for (slot, label, wide) in row.iter().copied() {
                caps.push(crate::KeyCap {
                    slot: slot.into(), label: label.into(), x, wide, row: r as i32,
                    on: self.s.triggers.keys.contains(&slot), rapid: self.rapid.contains(&slot), fixed: slot == 0,
                    acts: self.studio.acts.get(&slot).map(|a| format!("{:.1}", f32::from(*a) / 100.)).unwrap_or_default().into(),
                });
                x += wide;
            }
        }
        panel.set_caps(slint::ModelRc::from(caps.as_slice()));
        panel.set_scope(self.s.triggers.scope.into());
        panel.set_count(self.trigger_keys().len() as i32);
    }

    /// The device leaves the colour of the desk.
    fn keep_own(&mut self, kind: i32) {
        if kind == RGB {
            self.s.desk.own_rgb.insert(self.lamp_key(kind));
        } else {
            self.s.desk.own_lights[(kind == ORB) as usize] = true;
        }
        self.wish_music();
        self.show_leader(kind);
        self.dirty();
    }

    /// Say on the page who decides about these lights.
    fn show_leader(&self, kind: i32) {
        let d = &self.s.desk;
        let own = if kind == RGB { d.own_rgb.contains(&self.lamp_key(kind)) } else { d.own_lights[(kind == ORB) as usize] };
        let leader = match () {
            _ if d.off => "",
            _ if self.light_source().is_some() => self.light_source().map_or("", |s| s.name()),
            _ if d.color.is_some() => "the Desk colour",
            _ => "",
        };
        let panel = Extras::get(&self.ui);
        panel.set_leader(leader.into());
        panel.set_led(!leader.is_empty() && !own);
    }

    fn lamp_key(&self, kind: i32) -> String {
        if kind == RGB { self.ui.get_light_id().into() } else { key(kind).into() }
    }

    fn give(&self, kind: i32, light: Option<Light>) {
        if kind == RGB {
            self.rig_job(super::rig::Job::Choose(self.lamp_key(kind), light));
        } else {
            self.light_job(Job::Choose(kind, light));
        }
    }

    pub(super) fn light_job(&self, job: Job) {
        if let Some(t) = &self.desk.lights {
            t.send(job);
        }
    }

    /// Fill the page with what the selected device shows.
    pub(super) fn show_extras(&self, triggers: bool) {
        let kind = self.ui.get_light_kind();
        let panel = Extras::get(&self.ui);
        if kind == KEYBOARD {
            self.show_keys();
            panel.set_busy(true);
            panel.set_status("Checking device…".into());
            return self.light_job(Job::Inspect(triggers));
        }
        let own = self.s.lamps.get(&self.lamp_key(kind));
        let l = own.copied().unwrap_or_else(first);
        panel.set_busy(false);
        panel.set_status("".into());
        panel.set_chosen(own.is_some());
        self.show_leader(kind);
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
            self.light_up();
            let panel = Extras::get(&self.ui);
            let speed=panel.get_speed();
            let rainbow=panel.get_rainbow();
            panel.set_status("Saving lighting…".into());
            // The desk no longer has to put anything back.
            (self.s.desk.keyboard_before, self.desk.keyboard) = (None, None);
            if self.s.desk.keyboard_light {
                // A manual keyboard choice should survive reconnect and restart.
                self.s.desk.keyboard_light=false;
                self.dirty();
                self.sync_desk();
            }
            return self.light_job(Job::Board(mode, level, speed, rainbow, color));
        }
        if !matches!(kind, MOUSE | ORB | RGB) || self.lamp_key(kind).is_empty() {
            return;
        }
        self.light_up();
        let panel = Extras::get(&self.ui);
        let light = Light {
            color,
            effect: EFFECTS.get(mode as usize).copied().unwrap_or(Effect::Solid),
            brightness: level.clamp(1, 100) as u8,
            period_ms: period_of(panel.get_speed() as f32),
        };
        panel.set_chosen(true);
        self.s.lamps.insert(self.lamp_key(kind), light);
        self.keep_own(kind);
        self.give(kind, Some(light));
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
        h.dark = true;
        assert_eq!(h.wish(), Some(Light::DARK));
        h.own = None;
        assert_eq!(h.wish(), None, "never touched, so left alone");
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
