//! Scenes, the rules that choose them, pop-ups, one colour for every light, and the mixer.
use super::{COLOURS, State, dots, extras, post, put, with};
use crate::{AimResult, Desk, Dot, LampRow, MixerRow, RuleRow, Theme};
use openperipherals::{
    away::{self, Why},
    desk::{self, Facts},
    engine, game_state, levels, mixer,
    model::*,
    popup::{Look, Popup},
    route,
    sound::{self, Kind, Volume},
    spectrum::{self, Spectrum},
    store, win,
};
use slint::{ComponentHandle, Global, ModelRc, SharedString, VecModel};
use std::{
    fmt::Write as _,
    path::PathBuf,
    rc::Rc,
    sync::{Mutex, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

/// In another socket the same device has another id.
fn find<'a>(list: &'a [sound::Device], want: &DeskDevice) -> Option<&'a sound::Device> {
    list.iter().find(|d| d.id == want.id).or_else(|| list.iter().find(|d| d.label() == want.name))
}

const RED: [u8; 3] = [255, 0, 0];
/// The QK61 keyboard among the levels.
const QK: &str = "qk61";
/// The headset and the sound devices need a moment before the rules may judge by them.
const START: Duration = Duration::from_secs(8);
/// A launcher that starts and ends, or a headset that drops out, changes nothing.
const STEADY: Duration = Duration::from_secs(3);
const BOTTOM: f32 = 498.;

/// The output whose programs are watched, and whether someone looks at the list.
/// The output to look at, whether the page for it is open, and the programs that play elsewhere.
static MIXER: Mutex<Option<(String, bool, mixer::Routes)>> = Mutex::new(None);

#[derive(Default)]
pub(super) struct Runtime {
    popup: Popup,
    pub(super) lights: Option<extras::Lights>,
    pub(super) rig: Option<Sender<super::rig::Job>>,
    /// The colour the mouse and the microphone were given last, and the keyboard.
    lamps: Option<[u8; 3]>,
    pub(super) keyboard: Option<Light>,
    /// The keyboard did not answer the last time.
    pub(super) keyboard_lost: bool,
    lamp_rows: Rc<VecModel<LampRow>>,
    /// The devices of these rows.
    lamp_ids: std::cell::RefCell<Vec<String>>,
    /// The headset has had a colour that is not its own.
    pub(super) painted: bool,
    pub(super) facts: Facts,
    pending: Option<(Option<u32>, Instant)>,
    started: Option<Instant>,
    pub(super) muted: Option<bool>,
    pub(super) headset: Option<bool>,
    headset_pending: Option<Instant>,
    batteries: desk::Batteries,
    /// Why the lights are dark now, whether the keyboard is too, and when that was looked at.
    pub(super) rest: Option<Why>,
    rest_keys: bool,
    rest_look: Option<Instant>,
    /// Someone wants light at night, or tries how a rest looks.
    woken: bool,
    trial: Option<Instant>,
    /// When a controller was last used. Windows does not count that.
    pad: Option<Instant>,
    spectrum: Option<(Option<String>, Spectrum)>,
    spectrum_retry: Option<Instant>,
    /// The bars of the last picture, kept so every frame reuses the same memory.
    spectrum_path: String,
    pub(super) mixer: Vec<mixer::App>,
    mixer_set: Option<Instant>,
    apps: Vec<String>,

    rule_rows: Rc<VecModel<RuleRow>>,
    mixer_rows: Rc<VecModel<MixerRow>>,
    dots: Rc<VecModel<Dot>>,
}

impl Runtime {
    /// The list shows a change before it is read again.
    pub(super) fn touched(&mut self, all: &[openperipherals::levels::Change]) {
        for (exe, level, muted) in all {
            if let Some(a) = self.mixer.iter_mut().find(|a| a.exe == *exe) {
                (a.level, a.muted) = (*level, *muted);
                self.mixer_set = Some(Instant::now());
            }
        }
    }
}

/// What a profile keeps besides its sound.
pub(super) fn about(s: &DeskScene) -> String {
    let mut parts: Vec<String> = vec![];
    parts.extend(s.output.iter().map(|d| d.name.clone()));
    parts.extend(s.input.iter().map(|d| d.name.clone()));
    if let Some(p) = s.light {
        parts.push(match p { Paint::Own => "own lights", Paint::Color(RAINBOW) => "rainbow", _ => "one light" }.into());
    }
    parts.extend(s.look.map(|_| "theme".into()));
    parts.extend(s.mice.values().next().map(|(dpi, _)| format!("{dpi} DPI")));
    parts.join("  ·  ")
}

impl State {
    pub(super) fn start_desk(&mut self) {
        self.desk.started = Some(Instant::now());
        self.paint(false);
        thread::spawn(|| {
            let (mut seen, mut round) = (None, 0u32);
            let mut apps = std::collections::BTreeSet::new();
            loop {
                if round % 2 == 0 {
                    apps = win::programs().into_values().collect();
                }
                round = round.wrapping_add(1);
                let now = (apps.clone(), sound::microphone_muted());
                if seen.as_ref() != Some(&now) {
                    seen = Some(now.clone());
                    post(move |s| {
                        s.desk.facts.apps = now.0;
                        s.on_muted(now.1);
                    });
                }
                // Less often while nobody looks.
                let output = MIXER.lock().ok().and_then(|m| m.clone()).filter(|m| m.1 || round % 3 == 0);
                let read = |(o, looking, routes): (String, bool, mixer::Routes)| {
                    let list = mixer::read(&o, &routes).ok()?;
                    // It may have been changed in Windows' own settings.
                    let exes: Vec<String> = list.iter().map(|a| a.exe.clone()).filter(|e| !e.is_empty()).collect();
                    let places = if looking { route::read(&exes).ok() } else { None };
                    Some((o, list, places.map(|p| exes.into_iter().zip(p).collect::<Vec<_>>())))
                };
                if let Some((o, list, places)) = output.and_then(read) {
                    post(move |s| {
                        // Read from the output that was in use then.
                        if s.windows.as_ref().and_then(|w| w.output.as_ref()) == Some(&o)
                            && s.desk.mixer_set.is_none_or(|t| t.elapsed() > Duration::from_millis(1200))
                        {
                            s.on_levels(&o, &list);
                        }
                        // Read before the slider moved.
                        if s.desk.mixer_set.is_none_or(|t| t.elapsed() > Duration::from_millis(1200)) {
                            s.desk.mixer = list;
                            s.on_routes(places.unwrap_or_default());
                            s.sync_mixer();
                        }
                    });
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        self.sync();
    }

    /// Another start of the program: it brought something to do, or only wants the window.
    pub(super) fn called(&mut self) {
        let requests = store::asked();
        if requests.is_empty() {
            return self.show();
        }
        for r in requests {
            self.run(&r);
        }
    }

    pub(super) fn pop(&mut self, text: impl Into<String>, long: bool) {
        // Whoever looks at the window sees it there.
        if !self.s.desk.popups || self.leaving || win::in_front() {
            return;
        }
        let theme = Theme::get(&self.ui);
        let rgb = |c: slint::Color| [c.red(), c.green(), c.blue()];
        let look = Look { text: text.into(), back: rgb(theme.get_panel()), ink: rgb(theme.get_text()), mark: rgb(theme.get_led()) };
        self.desk.popup.show(look, long);
    }

    pub(super) fn told_mute(&mut self, text: &str) {
        self.pop(text, false);
        // Already said; the next look only takes note of it.
        self.desk.muted = None;
    }

    fn on_muted(&mut self, now: Option<bool>) {
        let before = std::mem::replace(&mut self.desk.muted, now);
        if before == now {
            return;
        }
        if let (Some(_), Some(m)) = (before, now) {
            self.pop(if m { "Microphone muted" } else { "Microphone on" }, false);
        }
        self.paint(false);
    }

    pub(super) fn desk_tick(&mut self) {
        self.desk.popup.tick();
        let now = Instant::now();
        let looking = self.ui.window().is_visible() && self.ui().get_sheet() == "mixer";
        if let Ok(mut m) = MIXER.try_lock() {
            let output = self.windows.as_ref().and_then(|w| w.output.clone()).map(|o| (o, looking, self.s.control.routes.clone()));
            if *m != output {
                *m = output;
            }
        }
        if self.leaving || self.desk.started.is_none_or(|t| t.elapsed() < START) {
            return;
        }
        self.follow_headset(now);
        self.control_tick();
        self.game_keys_tick(now);
        self.rest_tick(now);
        self.music_tick();
        let online = self.name.is_some() && self.status.online;
        self.desk.facts.minute = win::today().1;
        self.desk.facts.headset_on = online;
        self.desk.facts.battery = self.status.battery.filter(|_| online && !self.status.charging);
        let d = &self.s.desk;
        let mut facts = std::borrow::Cow::Borrowed(&self.desk.facts);
        if self.s.control.front_only {
            let front = self.front().to_string();
            facts.to_mut().apps.retain(|a| *a == front);
        }
        let won = if d.autopilot && !d.off { desk::winner(&d.rules, &facts, d.active).map(|r| r.id) } else { None };
        if won == d.active {
            self.desk.pending = None;
        } else if self.desk.pending.is_none_or(|(id, _)| id != won) {
            self.desk.pending = Some((won, now));
        } else if self.desk.pending.is_some_and(|(_, since)| now - since >= STEADY) {
            self.desk.pending = None;
            self.alone(|s| s.switch_rule(won));
        }
    }

    // ---------- Scenes ----------

    /// The desk as it is. `parts`: sound, devices, lights, mouse, theme.
    pub(super) fn capture(&self, name: &str, parts: [bool; 5]) -> DeskScene {
        let mut p = self.s.snapshot(name, &self.key);
        p.eq = EqState { output: Output::System, ..self.eq() };
        p.sidetone = p.sidetone.or(self.current.sidetone);
        let device = |d: &sound::Device| DeskDevice {
            id: d.id.clone(),
            name: d.label(),
            volume: Volume::open(&d.id).and_then(|v| v.read()).ok().map(|(v, _)| v.clamp(0, 100) as u8),
        };
        let w = self.windows.as_ref().filter(|_| parts[1]);
        DeskScene {
            name: name.into(),
            sound: parts[0].then_some(p),
            profile: self.s.profile.clone().filter(|_| parts[0]),
            voice_on: parts[0].then_some(self.voice_on),
            output: w.and_then(|w| w.listening()).map(device),
            input: w.and_then(|w| w.speaking()).map(device),
            mice: if parts[3] { self.mice().map(|(id, r)| (id.clone(), (r.dpi, r.hz))).collect() } else { Default::default() },
            light: parts[2].then_some(self.s.desk.color.map_or(Paint::Own, Paint::Color)),
            look: parts[4].then(|| self.s.prefs.look()),
        }
    }

    /// Returns the devices that are not there.
    pub(super) fn apply(&mut self, scene: &DeskScene) -> Vec<String> {
        if let Some(p) = scene.light {
            self.choose_desk_colour(match p {
                Paint::Own => None,
                Paint::Color(c) => Some(c),
            });
        }
        let held = self.curve_of().map(|id| (id, self.eq()));
        if let Some(p) = &scene.sound {
            match scene.profile.as_ref().filter(|n| self.s.profiles.iter().any(|p| p.name == **n)) {
                Some(n) => self.use_profile(&n.clone()),
                None => self.use_sound(p.clone()),
            }
            // The sound is meant for the output of the scene. The one left behind keeps its own.
            let there = self.windows.as_ref().zip(scene.output.as_ref()).and_then(|(w, o)| find(&w.outputs, o)).map(|d| d.id.clone());
            if let (Some((from, old)), Some(to)) = (held, there) && from != to {
                let new = self.eq();
                self.s.curves.insert(from, old);
                self.s.curves.insert(to, new);
            }
        }
        if let Some(on) = scene.voice_on.filter(|on| *on != self.voice_on) {
            // Unlike the button in the window this installs nothing.
            self.voice_on = on;
            self.hear(false);
            self.apo_due.get_or_insert(Instant::now());
        }
        for (id, (dpi, hz)) in &scene.mice {
            self.set_mouse(id, *dpi, *hz);
        }
        self.paint(false);
        let missing = self.apply_devices(scene);
        if let Some(l) = scene.look {
            self.s.prefs.wear(l);
            self.light_apps = win::light_apps();
        }
        self.dirty();
        self.sync();
        if scene.look.is_some() {
            self.tint();
        }
        missing
    }

    fn use_sound(&mut self, p: Profile) {
        self.s.leave_profile(&self.key);
        let home = self.home();
        let d = self.s.devices.entry(self.key.clone()).or_default();
        let output = d.eq.as_ref().map_or(home, |e| e.output);
        d.eq = Some(EqState { output, ..p.eq });
        d.light = p.light.or(d.light);
        d.sidetone = p.sidetone.or(d.sidetone);
        self.keep_curve();
        (self.s.voice.preset, self.s.voice.pitch, self.s.voice.custom) = (p.voice, p.pitch, p.custom);
        self.voice_changed();
        self.apo_due.get_or_insert(Instant::now());
        self.send();
    }

    fn apply_devices(&mut self, scene: &DeskScene) -> Vec<String> {
        let Some(w) = &self.windows else { return vec![] };
        let (mut missing, mut jobs) = (vec![], vec![]);
        for (want, list, used) in [(&scene.output, &w.outputs, &w.output), (&scene.input, &w.inputs, &w.input)] {
            let Some(want) = want else { continue };
            match find(list, want) {
                Some(d) => jobs.push((d.id.clone(), used.as_ref() != Some(&d.id), want.volume)),
                None => missing.push(want.name.clone()),
            }
        }
        if engine::demo() {
            jobs.into_iter().filter(|j| j.1).for_each(|j| self.use_device(j.0));
        } else if !jobs.is_empty() {
            thread::spawn(move || {
                let mut error = None;
                for (id, switch, volume) in jobs {
                    if switch && let Err(e) = sound::use_device(&id) {
                        error = Some(e);
                    }
                    if let Some(v) = volume {
                        let _ = Volume::open(&id).and_then(|x| x.level(v.into()));
                    }
                }
                let now = sound::read();
                post(move |s| {
                    s.on_sound(now);
                    if let Some(e) = error {
                        s.say(e);
                    }
                });
            });
        }
        missing
    }

    fn tell_scene(&mut self, name: &str, missing: &[String]) {
        let text = match missing {
            [] => format!("Profile · {name}"),
            m => format!("Profile · {name} · {} not connected", m.join(", ")),
        };
        self.pop(text.clone(), !missing.is_empty());
        self.say(text);
    }

    pub(super) fn choose_scene(&mut self, name: &str) {
        let Some(scene) = self.s.desk.scenes.iter().find(|s| s.name == name).cloned() else { return };
        // The user decided, so a rule that ends later puts nothing back.
        self.s.desk.before = None;
        self.s.desk.off &= scene.light.is_none();
        let now = self.capture("", [true; 5]);
        let mut next = scene;
        match (&self.s.desk.scene, &self.s.desk.home) {
            (None, _) => self.s.desk.home = Some(Box::new(now)),
            // What only the one before has changed goes back first.
            (Some(old), Some(home)) if self.s.desk.active.is_none() => {
                if let Some(old) = self.s.desk.scenes.iter().find(|s| s.name == *old) {
                    next = desk::over(desk::undo(home, old, &now), next);
                }
            }
            _ => {}
        }
        self.s.desk.scene = Some(name.into());
        let missing = self.apply(&next);
        self.tell_scene(name, &missing);
    }

    /// Put back what the scene has changed, as far as nothing else changed it since.
    pub(super) fn leave_scene(&mut self) {
        let home = self.s.desk.home.take();
        let Some(name) = self.s.desk.scene.take() else { return };
        // A rule that is in charge puts its things back itself.
        if self.s.desk.active.is_none()
            && let Some(scene) = self.s.desk.scenes.iter().find(|s| s.name == name).cloned()
        {
            let now = self.capture("", [true; 5]);
            let back = match home {
                Some(h) => desk::undo(&h, &scene, &now),
                // It was chosen long ago. The colour at least goes with it.
                None => DeskScene { light: (scene.light.is_some() && scene.light == now.light).then_some(Paint::Own), ..Default::default() },
            };
            self.apply(&back);
        }
        self.dirty();
        self.sync();
    }

    /// The whole desk: scenes, their rules, and one light for everything.
    pub(super) fn switch_desk(&mut self, on: bool) {
        if !on {
            self.leave_scene();
        }
        self.s.desk.off = !on;
        self.music_tick();
        self.repaint();
        self.dirty();
        self.sync();
        self.say(if on { "Desk is on" } else { "Desk is off. Every device has its own light again." });
    }


    pub(super) fn set_autopilot(&mut self, on: bool) {
        self.s.desk.autopilot = on;
        self.s.desk.off &= !on;
        self.dirty();
        self.sync();
    }

    fn switch_rule(&mut self, won: Option<u32>) {
        let now = self.capture("", [true; 5]);
        let before = self.s.desk.before.take();
        let put_back = before.as_deref().and_then(|b| {
            let scene = self.s.desk.scenes.iter().find(|s| s.name == b.name)?;
            Some(desk::undo(b, scene, &now))
        });
        let next = won.and_then(|id| self.s.desk.rules.iter().find(|r| r.id == id)).and_then(|r| {
            Some((self.s.desk.scenes.iter().find(|s| s.name == r.scene)?.clone(), r.back))
        });
        self.s.desk.active = won;
        match (next, put_back) {
            (Some((scene, back)), undone) => {
                let undone = undone.unwrap_or_default();
                if back {
                    let was = desk::over(now, undone.clone());
                    self.s.desk.before = Some(Box::new(DeskScene { name: scene.name.clone(), ..was }));
                }
                let name = scene.name.clone();
                self.s.desk.scene = Some(name.clone());
                let missing = self.apply(&desk::over(undone, scene));
                self.tell_scene(&name, &missing);
            }
            (None, Some(undone)) => {
                self.s.desk.scene = None;
                self.apply(&undone);
                self.pop("Back to how it was", false);
            }
            (None, None) => {
                self.dirty();
                self.sync();
            }
        }
    }

    // ---------- Following the headset ----------

    fn follow_headset(&mut self, now: Instant) {
        let online = self.name.is_some() && self.status.online;
        if self.desk.headset == Some(online) {
            self.desk.headset_pending = None;
            return;
        }
        if now - *self.desk.headset_pending.get_or_insert(now) < STEADY {
            return;
        }
        let first = self.desk.headset.replace(online).is_none();
        // The lists of sound devices hide a headset that is off.
        self.sync();
        // At first there is nothing to follow yet.
        if first || !self.s.desk.follow || self.s.control.rank {
            return;
        }
        let Some(w) = &self.windows else { return };
        let words: Vec<String> = self.name.iter().flat_map(|n| n.split_whitespace()).filter(|w| w.len() > 2).map(str::to_lowercase).collect();
        let sets: Vec<_> = w.outputs.iter().filter(|d| d.kind == Kind::Headset).collect();
        let named = sets.iter().find(|d| words.iter().any(|w| d.label().to_lowercase().contains(w)));
        let headset = named.or(if sets.len() == 1 { sets.first() } else { None }).map(|d| (d.id.clone(), d.label()));
        let current = w.listening().map(|d| (d.id.clone(), d.kind));
        if online {
            let Some((id, label)) = headset.filter(|(id, _)| current.as_ref().is_none_or(|c| c.0 != *id)) else { return };
            self.s.desk.speakers = current.map(|c| c.0);
            self.dirty();
            self.use_device(id);
            self.pop(format!("Listening with {label}"), false);
        } else if current.is_some_and(|c| c.1 == Kind::Headset)
            && let Some(d) = self.s.desk.speakers.as_ref().and_then(|id| w.outputs.iter().find(|d| d.id == *id))
        {
            let (id, label) = (d.id.clone(), d.label());
            self.use_device(id);
            self.pop(format!("Listening with {label}"), false);
        }
    }

    // ---------- Lights ----------

    pub(super) fn muted_red(&self) -> bool {
        self.s.desk.mute_light && !self.s.desk.off && self.desk.muted == Some(true)
    }

    fn desk_colour(&self) -> Option<[u8; 3]> {
        self.s.desk.color.filter(|_| !self.s.desk.off)
    }

    fn colour_now(&self) -> Option<Light> {
        self.desk_light().filter(|_| !self.s.desk.own_headset)
    }

    /// Whether the desk has a light for the devices right now.
    pub(super) fn desk_paints(&self) -> bool {
        self.desk_light().is_some() || self.music_plays()
    }

    fn desk_light(&self) -> Option<Light> {
        let all = |c| extras::light_of(c, Light { brightness: 100, ..self.light() });
        match self.board.beat {
            _ if self.muted_red() => Some(all(RED)),
            Some(color) => Some(Light { color, effect: Effect::Solid, ..all(RED) }),
            None => self.desk_colour().map(all),
        }
    }

    /// The window keeps still while the lights follow the sound.
    pub(super) fn steady_light(&self) -> Light {
        match if self.s.desk.own_headset { None } else if self.muted_red() { Some(RED) } else { self.desk_colour() } {
            Some(color) => extras::light_of(color, self.light()),
            None => self.light(),
        }
    }

    /// Let the lights rest, or bring them back.
    fn rest_tick(&mut self, now: Instant) {
        let every = Duration::from_millis(if self.desk.rest.is_some() { 200 } else { 1000 });
        if self.desk.rest_look.is_some_and(|t| now - t < every) {
            return;
        }
        self.desk.rest_look = Some(now);
        let r = self.s.desk.rest;
        let mut idle = if r.away > 0 { win::idle() } else { Duration::ZERO };
        if idle >= Duration::from_secs(50) {
            if openperipherals::hardware::pad::held() {
                self.desk.pad = Some(now);
            }
            idle = self.desk.pad.map_or(idle, |t| idle.min(now - t));
        }
        let minute = win::today().1;
        self.desk.woken &= away::night(&r, minute);
        let found = away::why(&r, idle, r.locked && win::locked(), minute).filter(|w| *w != Why::Night || !self.desk.woken);
        self.desk.trial = self.desk.trial.filter(|t| *t > now);
        let why = found.or(self.desk.trial.map(|_| Why::Trial));
        self.rest(why, away::keyboard(&r, why, idle));
    }

    fn rest(&mut self, why: Option<Why>, keys: bool) {
        if keys != self.desk.rest_keys {
            self.desk.rest_keys = keys;
            self.light_job(extras::Job::Dark(extras::KEYBOARD, keys, false));
        }
        let before = std::mem::replace(&mut self.desk.rest, why);
        if before == why {
            return;
        }
        let dark = why.is_some();
        if dark != before.is_some() {
            for kind in [extras::MOUSE, extras::ORB] {
                self.light_job(extras::Job::Dark(kind, dark, false));
            }
            self.rig_job(super::rig::Job::Dark(dark));
            if !dark {
                // What was chosen meanwhile.
                self.paint(false);
            }
            if self.caps.light {
                self.send();
            }
        }
        self.sync_desk();
    }

    /// Light again, for this night or until the next reason. True: it was dark.
    pub(super) fn end_rest(&mut self) -> bool {
        let dark = self.desk.rest.is_some();
        self.desk.trial = None;
        self.rest(None, false);
        dark
    }

    /// Someone chooses a light and wants to see it.
    pub(super) fn light_up(&mut self) {
        self.desk.woken |= away::night(&self.s.desk.rest, win::today().1);
        self.end_rest();
    }

    /// Minutes away, locked, at night, the keyboard as well.
    fn rest_option(&mut self, what: i32, value: i32) {
        let r = &mut self.s.desk.rest;
        match what {
            0 => r.away = value.clamp(0, 600) as u16,
            1 => r.locked = value != 0,
            2 => {
                r.night = value != 0;
                self.desk.woken = false;
            }
            _ => r.keyboard = value != 0,
        }
        self.dirty();
        self.sync_desk();
    }

    fn rest_time(&mut self, end: bool, text: &str) {
        let Some(m) = desk::minutes(text) else { return };
        let r = &mut self.s.desk.rest;
        *if end { &mut r.to } else { &mut r.from } = m;
        self.dirty();
    }

    /// The light followed the sound and does no longer.
    pub(super) fn repaint(&mut self) {
        self.desk.lamps = Some([1; 3]);
        self.desk.painted = true;
        self.paint(true);
    }

    /// What the headset should show instead of its own light.
    pub(super) fn painted_light(&self) -> Option<Light> {
        let light = match self.colour_now() {
            Some(l) => Some(Light { brightness: self.s.desk.levels.get("headset").copied().unwrap_or(self.light().brightness), ..l }),
            None => self.desk.painted.then(|| self.light()),
        };
        if self.desk.rest.is_some() && light.or(self.device().light).is_some() {
            return Some(Light::DARK);
        }
        light
    }

    /// The devices that take part keep doing so. Which ones is chosen under Desk.
    fn choose_desk_colour(&mut self, colour: Option<[u8; 3]>) {
        self.s.desk.color = colour;
    }

    /// The keyboard keeps its colour in its own memory, so it is written only when that changes.
    /// It cannot follow every beat, but shows the colour of the desk meanwhile.
    fn paint_keyboard(&mut self) {
        let d = &self.s.desk;
        let follows = self.light_source().is_some();
        let colour = d.color.or(follows.then_some(RAINBOW)).filter(|_| d.keyboard_light && !d.off);
        let want = colour.map(|c| extras::light_of(c, Light { brightness: d.level(QK), ..Light::default() }));
        if want == self.desk.keyboard {
            return;
        }
        self.desk.keyboard = want;
        self.light_job(extras::Job::Paint(extras::KEYBOARD, want));
        if want.is_none() && let Some((mode, level, speed, rainbow, rgb)) = self.s.desk.keyboard_before.take() {
            self.light_job(extras::Job::Board(extras::qk::LightChange { mode, level, speed, rainbow, rgb: Some(rgb), bg: None, direction: None }));
            self.dirty();
        }
    }

    /// The devices with lights: what they are saved under, name and picture.
    fn lamps(&self) -> Vec<(String, String, &'static str)> {
        let mut all = vec![];
        if self.caps.light && self.headset_here() && let Some(n) = &self.name {
            all.push(("headset".to_string(), n.clone(), "headset"));
        }
        if let Some(d) = self.usb.iter().find(|d| d.kind == "Mouse" && d.name.to_ascii_uppercase().contains("G502")) {
            all.push((extras::key(extras::MOUSE).into(), d.name.clone(), "mouse"));
        }
        if self.windows.as_ref().is_some_and(|w| w.inputs.iter().any(|d| d.label().contains("Yeti Orb"))) {
            all.push((extras::key(extras::ORB).into(), "Yeti Orb".into(), "microphone"));
        }
        if let Some(d) = self.usb.iter().find(|d| d.kind == "Keyboard" && d.name == "QK61HE-AL") {
            all.push((QK.into(), d.name.clone(), "keyboard"));
        }
        all.extend(self.hub.lights.iter().map(|d| (d.id.clone(), d.name.clone(), "rgb")));
        all
    }

    fn follows(&self, id: &str) -> bool {
        let d = &self.s.desk;
        match id {
            "headset" => !d.own_headset,
            QK => d.keyboard_light,
            _ if id == extras::key(extras::MOUSE) => !d.own_lights[0],
            _ if id == extras::key(extras::ORB) => !d.own_lights[1],
            _ => !d.own_rgb.contains(id),
        }
    }

    fn switch_lamp(&mut self, i: usize) {
        let Some(id) = self.desk.lamp_ids.borrow().get(i).cloned() else { return };
        let on = !self.follows(&id);
        let d = &mut self.s.desk;
        match id.as_str() {
            "headset" => d.own_headset = !on,
            QK => d.keyboard_light = on,
            x if x == extras::key(extras::MOUSE) => d.own_lights[0] = !on,
            x if x == extras::key(extras::ORB) => d.own_lights[1] = !on,
            _ if on => _ = d.own_rgb.remove(&id),
            _ => _ = d.own_rgb.insert(id),
        }
        self.desk.keyboard_lost = false;
        self.repaint();
        self.dirty();
        self.sync();
    }

    fn dim_lamp(&mut self, i: usize, level: f32) {
        let Some(id) = self.desk.lamp_ids.borrow().get(i).cloned() else { return };
        self.s.desk.levels.insert(id, level.round().clamp(5., 100.) as u8);
        self.repaint();
        self.dirty();
        self.sync_desk();
    }

    /// Give every light the colour of the desk. `again` after a device came.
    pub(super) fn paint(&mut self, again: bool) {
        self.wish_music();
        if self.desk.rest.is_some() {
            // Painted when the lights come back.
            return;
        }
        self.paint_keyboard();
        self.rig_job(super::rig::Job::Dim(self.s.desk.levels.clone()));
        if self.music_plays() && !self.muted_red() {
            // The next beat brings its colour.
            self.desk.lamps = Some([1; 3]);
            return;
        }
        let light = self.desk_light();
        let colour = light.map(|l| if l.effect == Effect::Cycle { RAINBOW } else { l.color });
        let changed = self.desk.lamps != colour;
        if !changed && !(again && colour.is_some()) {
            return;
        }
        self.desk.lamps = colour;
        for (kind, own) in [extras::MOUSE, extras::ORB].into_iter().zip(self.s.desk.own_lights) {
            let brightness = self.s.desk.level(extras::key(kind));
            self.light_job(extras::Job::Paint(kind, light.filter(|_| !own).map(|l| Light { brightness, ..l })));
        }
        self.rig_job(super::rig::Job::Paint(light, self.s.desk.own_rgb.iter().cloned().collect()));
        self.desk.painted |= colour.is_some();
        if changed && self.caps.light {
            self.send();
        }
    }

    // ---------- Batteries ----------

    pub(super) fn battery_alerts(&mut self) {
        let mut now = vec![];
        if self.status.online && let (Some(level), Some(name)) = (self.status.battery, &self.name) {
            now.push(("headset".to_string(), name.clone(), level, self.status.charging));
        }
        for (id, r) in self.mice() {
            if let Some(level) = r.percent {
                now.push((id.clone(), r.name.clone(), level, r.battery.contains("Charging")));
            }
        }
        now.extend(self.bluetooth.iter().map(|(d, level)| (d.id.clone(), d.name.clone(), *level, false)));
        let sony = crate::Inzone::get(&self.ui);
        if sony.get_online() {
            now.push((sony.get_id().to_string(), "INZONE H9 II".into(), sony.get_battery() as u8, sony.get_charging()));
        }
        for (id, name, level, charging) in now {
            if self.desk.batteries.check(&id, level, charging) && self.s.desk.battery_alerts {
                let text = format!("{name} · {level}% battery left");
                self.pop(text.clone(), true);
                self.say(text);
            }
        }
    }

    // ---------- Seeing the sound ----------

    /// Draw what is playing. True while that moves.
    pub(super) fn show_spectrum(&mut self, shown: bool) -> bool {
        let ui = Desk::get(&self.ui);
        if !shown || !self.s.desk.spectrum || self.s.prefs.reduce_motion {
            if self.desk.spectrum.take().is_some() {
                ui.set_bars("".into());
            }
            return false;
        }
        let output = self.windows.as_ref().and_then(|w| w.output.clone());
        if self.desk.spectrum.as_ref().is_some_and(|(id, _)| *id != output) {
            self.desk.spectrum = None;
        }
        if self.desk.spectrum.is_none() {
            if self.desk.spectrum_retry.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                return false;
            }
            self.desk.spectrum_retry = Some(Instant::now());
            self.desk.spectrum = Spectrum::start().map(|s| (output, s));
        }
        let Some(bars) = self.desk.spectrum.as_mut().and_then(|(_, s)| s.look()) else {
            self.desk.spectrum = None;
            return false;
        };
        let path = &mut self.desk.spectrum_path;
        path.clear();
        for (i, h) in bars.iter().enumerate().filter(|(_, h)| **h > 0.01) {
            let x = 90. + 900. * i as f32 / (spectrum::BARS - 1) as f32;
            let _ = write!(path, "M {x:.1} {BOTTOM} L {x:.1} {:.1} ", BOTTOM - h * 300.);
        }
        if ui.get_bars() != path.as_str() {
            ui.set_bars(path.as_str().into());
        }
        !path.is_empty()
    }

    // ---------- The window ----------

    pub(super) fn sync_desk(&self) {
        let (ui, d) = (Desk::get(&self.ui), &self.s.desk);

        put(
            &self.desk.rule_rows,
            d.rules.iter().map(|r| RuleRow {
                text: desk::describe(&r.when).into(),
                scene: r.scene.as_str().into(),
                on: r.on,
                active: d.active == Some(r.id),
            }),
        );
        put(
            &self.desk.dots,
            dots(|c| d.color == Some(c), d.color == Some(RAINBOW)),
        );
        let lamps = self.lamps();
        put(&self.desk.lamp_rows, lamps.iter().map(|(id, name, icon)| {
            let on = self.follows(id);
            let note = match id.as_str() {
                QK if on && self.desk.keyboard_lost => "Does not answer. Close QwertyKey Studio",
                QK if on && (d.music_light || d.screen_light || d.game_light) => "Holds the colour of the desk",
                _ => "",
            };
            let level = if id == "headset" { d.levels.get(id).copied().unwrap_or(self.light().brightness) } else { d.level(id) };
            LampRow { name: name.into(), icon: (*icon).into(), on, level: level.into(), step: if id == QK { 25. } else { 1. }, note: note.into() }
        }));
        *self.desk.lamp_ids.borrow_mut() = lamps.into_iter().map(|l| l.0).collect();
        let [r, g, b] = d.color.filter(|c| *c != RAINBOW).unwrap_or(COLOURS[4].1);
        ui.set_tint(slint::Color::from_rgb_u8(r, g, b));
        self.sync_mixer();
        ui.set_resting(match self.desk.rest { None => 0, Some(Why::Locked) => 1, Some(Why::Away) => 2, Some(Why::Night) => 3, Some(Why::Trial) => 4 });
        ui.set_rest_away(d.rest.away.into());
        ui.set_rest_options(ModelRc::from([d.rest.locked, d.rest.night, d.rest.keyboard].as_slice()));
        ui.set_has_keys(self.desk.lamp_ids.borrow().iter().any(|id| id == QK));
        ui.set_painted(d.color.is_some());
        ui.set_here(!d.off);

        ui.set_options(ModelRc::from([d.popups, d.battery_alerts, d.follow, d.mute_light, d.spectrum, d.music_light, d.screen_light, d.game_light].as_slice()));
        ui.set_autopilot(d.autopilot);
        ui.set_front_only(self.s.control.front_only);
        ui.set_has_mouse(self.mice().next().is_some());
    }

    pub(super) fn sync_mixer(&self) {
        let outputs = self.windows.as_ref().map(|w| w.outputs.as_slice()).unwrap_or_default();
        let place = |exe: &str| match self.s.control.routes.get(exe) {
            None => 0,
            // Not connected now: Windows uses the usual one meanwhile.
            Some(id) => outputs.iter().position(|d| d.id.eq_ignore_ascii_case(id)).map_or(-1, |i| i as i32 + 1),
        };
        put(
            &self.desk.mixer_rows,
            self.desk.mixer.iter().map(|a| MixerRow {
                place: if a.exe.is_empty() { -2 } else { place(&a.exe) },
                name: a.name().into(),
                level: a.level as f32,
                muted: a.muted,
                playing: a.playing,
                group: levels::GROUPS[levels::group(&self.s.control, &a.exe)].into(),
            }),
        );
        let ui = Desk::get(&self.ui);
        ui.set_groups(ModelRc::from(self.s.control.groups.map(f32::from).as_slice()));
        crate::Tools::get(&self.ui).set_balance(levels::balance(&self.s.control) as f32);
        let places: Vec<slint::SharedString> = outputs.iter().map(|d| d.label().into()).collect();
        let there = ui.get_outputs();
        if !slint::Model::iter(&there).eq(places.iter().cloned()) {
            ui.set_outputs(ModelRc::from(places.as_slice()));
        }
        ui.set_remember(self.s.control.remember);
    }


    /// Returns whether it was understood.
    fn add_rule(&mut self, kind: i32, first: &str, second: &str, scene: i32, back: bool) -> bool {
        let Some(scene) = self.setups().get(scene.max(0) as usize).cloned() else {
            self.say("Save a profile first.");
            return false;
        };
        let when = match kind {
            0 => Some(desk::app_name(first)).filter(|n| !n.is_empty()).map(When::App),
            1 => desk::minutes(first).zip(desk::minutes(second)).filter(|(a, b)| a != b).map(|(from, to)| When::Time { from, to }),
            2 => Some(When::Headset(true)),
            3 => Some(When::Headset(false)),
            _ => Some(When::Battery(20)),
        };
        let Some(when) = when else {
            self.say(if kind == 0 { "Choose or type an app." } else { "Type two different times, such as 22:00 and 07:00." });
            return false;
        };
        self.rule_scene(&scene);
        self.s.desk.add(when, scene, back);
        self.dirty();
        self.sync();
        true
    }

    fn change_app(&mut self, i: i32, level: Option<i32>, muted: Option<bool>) {
        let Some(app) = self.desk.mixer.get_mut(i as usize) else { return };
        app.level = level.unwrap_or(app.level);
        app.muted = muted.unwrap_or(app.muted);
        let (exe, now) = (app.exe.clone(), (app.level, app.muted));
        self.control.levels.set(&mut self.s.control, &exe, now.0, now.1);
        self.dirty();
        self.desk.mixer_set = Some(Instant::now());
        self.sync_mixer();
        let Some(output) = self.windows.as_ref().and_then(|w| w.output.clone()).filter(|_| !engine::demo()) else { return };
        if let Err(e) = mixer::set(&output, &self.s.control.routes, &exe, level, muted) {
            self.say(format!("The volume could not be changed: {e}"));
        }
    }

    /// What Windows says about where programs play.
    fn on_routes(&mut self, places: Vec<(String, Option<String>)>) {
        if engine::demo() {
            return;
        }
        for (exe, place) in places {
            let routes = &mut self.s.control.routes;
            let changed = match place {
                Some(p) => routes.insert(exe, p.clone()) != Some(p),
                None => routes.remove(&exe).is_some(),
            };
            if changed {
                self.dirty();
            }
        }
    }

    /// The outputs an app can play on: the one Windows uses, then each of them.
    fn send_app(&mut self, i: i32, place: i32) {
        let Some(exe) = self.desk.mixer.get(i.max(0) as usize).map(|a| a.exe.clone()).filter(|e| !e.is_empty()) else { return };
        let place = self.windows.as_ref().and_then(|w| w.outputs.get((place - 1).max(0) as usize).filter(|_| place > 0));
        let (id, name) = (place.map(|d| d.id.to_lowercase()), place.map(|d| d.label()));
        if !engine::demo() && let Err(e) = route::set(&exe, id.as_deref()) {
            return self.say(e);
        }
        self.say(match &name {
            Some(n) => format!("{} plays through {n}. Some apps move only after a restart", mixer::name(&exe)),
            None => format!("{} follows Windows again", mixer::name(&exe)),
        });
        match id {
            Some(id) => self.s.control.routes.insert(exe, id),
            None => self.s.control.routes.remove(&exe),
        };
        self.desk.mixer_set = Some(Instant::now());
        self.dirty();
        self.sync_mixer();
    }

    pub(super) fn restore(&mut self, path: PathBuf) {
        // What is not saved yet belongs in the copy as well.
        self.save_now();
        let new = match self.store.read_backup(&path) {
            Ok(s) => s,
            Err(e) => return self.say(format!("The backup could not be used: {e}")),
        };
        self.s = new;
        self.refresh_picker();
        (self.s.desk.active, self.s.desk.before) = (None, None);
        let _ = win::set_autostart(self.s.prefs.start_with_windows);
        self.keep_profile(true);
        self.voice_changed();
        self.apo_text = None;
        self.apo_due = Some(Instant::now());
        self.send();
        if !engine::demo() {
            self.restart_hotkeys();
        }
        self.paint(false);
        self.forget_steps();
        self.dirty();
        self.setups.alone = true;
        self.speak();
        self.sync();
        self.tint();
        self.say("Backup restored. Your previous settings are kept in the settings folder.");
    }

    /// Pop-ups, battery alerts, follow the headset, red when muted, spectrum, music.
    pub(super) fn desk_option(&mut self, i: i32) {
        let d = &mut self.s.desk;
        let all = [&mut d.popups, &mut d.battery_alerts, &mut d.follow, &mut d.mute_light, &mut d.spectrum, &mut d.music_light, &mut d.screen_light, &mut d.game_light];
        let Some(o) = all.into_iter().nth(i as usize) else { return };
        *o = !*o;
        let on = *o;
        d.off &= !(matches!(i, 3 | 5..=7) && on);
        self.music_tick();
        self.paint(false);
        self.dirty();
        self.sync();
        if i == 7 && !engine::demo() {
            match game_state::connect(on) {
                Ok(g) if on && g.is_empty() => self.say("No game that can do this was found in Steam. It works with Counter-Strike 2 and Dota 2."),
                Ok(g) if on => {
                    let dota = if g.contains(&"Dota 2") { " Dota 2 also needs -gamestateintegration in its launch options." } else { "" };
                    self.say(format!("{} will tell this app about health and more from its next start.{dota}", g.join(" and ")));
                }
                Ok(_) => {}
                Err(e) => self.say(e),
            }
        }
        if i == 0 && on {
            self.say("Pop-ups appear above your games and apps.");
        }
    }

    pub(super) fn connect_desk(&self) {
        let ui = Desk::get(&self.ui);

        ui.set_rules(ModelRc::from(self.desk.rule_rows.clone()));
        ui.set_mixer(ModelRc::from(self.desk.mixer_rows.clone()));
        ui.set_dots(ModelRc::from(self.desk.dots.clone()));
        ui.set_lamps(ModelRc::from(self.desk.lamp_rows.clone()));
        let games: Vec<SharedString> = desk::GAMES.iter().map(|g| g.0.into()).collect();
        ui.set_games(ModelRc::from(games.as_slice()));
        ui.on_aim(|from, sensitivity, dpi, to, to_dpi| {
            let number = |t: &str| t.trim().replace(',', ".").parse::<f64>().ok();
            let answer = || {
                let (s, d, e) = (number(&sensitivity)?, number(&dpi)?, number(&to_dpi)?);
                let new = desk::same_turn(from as usize, s, d, to as usize, e)?;
                let digits = if new < 1. { 4 } else { 3 };
                let cm = desk::turn_cm(from as usize, s, d)?;
                Some(AimResult { sensitivity: format!("{new:.digits$}").into(), turn: format!("{cm:.1} cm for a full turn").into() })
            };
            answer().unwrap_or_default()
        });
        ui.on_copy_aim(|t| {
            with(|s| s.say(if win::copy_text(&t) { "Sensitivity copied." } else { "Windows did not let it be copied. Try again." }));
        });
        macro_rules! on {
            ($name:ident($($arg:ident),*) => |$s:ident| $body:expr) => {
                ui.$name(move |$($arg),*| {
                    with(|$s| { $body; });
                });
            };
        }

        on!(on_switch(v) => |s| s.switch_desk(v));

        on!(on_set_autopilot(v) => |s| s.set_autopilot(v));
        ui.on_add_rule(|kind, a, b, scene, back| with(|s| s.add_rule(kind, &a, &b, scene, back)).unwrap_or(false));
        on!(on_switch_rule(i) => |s| if let Some(r) = s.s.desk.rules.get_mut(i as usize) { r.on = !r.on; s.dirty(); s.sync() });
        on!(on_delete_rule(i) => |s| if (i as usize) < s.s.desk.rules.len() { s.s.desk.rules.remove(i as usize); s.dirty(); s.sync() });
        on!(on_first_rule(i) => |s| if (i as usize) < s.s.desk.rules.len() {
            s.s.desk.rules[..=i as usize].rotate_right(1);
            s.dirty();
            s.sync()
        });
        on!(on_look_apps() => |s| {
            s.desk.apps = win::open_programs().into_iter().take(8).collect();
            let names: Vec<SharedString> = s.desk.apps.iter().map(|a| a.trim_end_matches(".exe").into()).collect();
            Desk::get(&s.ui).set_apps(ModelRc::from(names.as_slice()))
        });
        on!(on_app_level(i, v) => |s| s.change_app(i, Some(v.round() as i32), None));
        on!(on_app_mute(i) => |s| { let m = s.desk.mixer.get(i as usize).is_some_and(|a| a.muted); s.change_app(i, None, Some(!m)) });
        on!(on_send_app(i, place) => |s| s.send_app(i, place));
        on!(on_group_level(i, v) => |s| { s.set_group((i as usize).min(2), v.round() as i32); s.sync_mixer() });
        on!(on_next_group(i) => |s| if let Some(e) = s.desk.mixer.get(i as usize).map(|a| a.exe.clone()) { s.next_group(&e); s.sync_mixer() });
        on!(on_set_remember(v) => |s| { s.s.control.remember = v; s.dirty(); s.sync_mixer() });
        on!(on_paint(i) => |s| {
            s.light_up();
            s.s.desk.off &= i < 0;
            s.choose_desk_colour((i >= 0).then(|| COLOURS.get(i as usize).map_or(RAINBOW, |c| c.1)));
            s.paint(false);
            s.dirty();
            s.sync()
        });
        on!(on_pick(c) => |s| {
            s.light_up();
            s.s.desk.off = false;
            s.choose_desk_colour(Some([c.red().max(1), c.green(), c.blue()]));
            s.paint(false);
            s.dirty();
            s.sync()
        });
        on!(on_switch_lamp(i) => |s| { s.light_up(); s.switch_lamp(i as usize) });
        on!(on_dim_lamp(i, v) => |s| { s.light_up(); s.dim_lamp(i as usize, v) });
        on!(on_rest_option(what, v) => |s| s.rest_option(what, v));
        on!(on_rest_time(end, text) => |s| s.rest_time(end, &text));
        on!(on_look_rest() => |s| {
            let (ui, r) = (Desk::get(&s.ui), s.s.desk.rest);
            ui.set_rest_from(desk::clock(r.from).into());
            ui.set_rest_to(desk::clock(r.to).into())
        });
        on!(on_try_rest() => |s| {
            s.desk.trial = Some(Instant::now() + Duration::from_secs(5));
            s.desk.rest_look = None
        });
        on!(on_light_up() => |s| s.light_up());
        on!(on_option(i) => |s| s.desk_option(i));
        on!(on_copy_code() => |s| {
            let code = desk::to_code(&s.eq());
            s.say(if win::copy_text(&code) { "Code copied. Paste it to a friend." } else { "Windows did not let the code be copied. Try again." })
        });
        on!(on_set_front_only(on) => |s| {
            s.s.control.front_only = on;
            s.dirty();
            s.sync_desk();
        });
        on!(on_paste_code() => |s| match win::pasted_text().as_deref().and_then(desk::from_code) {
            Some(e) => {
                let name = s.free_name(&e.preset);
                s.use_eq(EqState { preset: name.clone(), ..e });
                s.say(format!("Now using {name}. Save it as a preset to keep it."));
                s.sync()
            }
            None => s.say("Copy an equalizer code first. It starts with OPEQ1-."),
        });
        on!(on_backup() => |s| {
            let text = serde_json::to_string_pretty(&s.s).unwrap_or_default();
            State::pick("Back up everything", Some("Perimate backup".into()), ("Perimate backup", "json"), |s, p| s.written(p, text))
        });
        on!(on_restore() => |_s| State::pick("Restore a backup", None, ("Perimate backup", "json"), State::restore));
    }
}
