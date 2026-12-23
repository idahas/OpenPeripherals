//! Everything that is told to the app in short texts: shortcuts, the quick panel. And
//! what keeps the sound as the user wants it: the order of devices and the volume of each app.
use super::{CUSTOM, State, engine, post, put, shortcuts::keys, with};
use crate::{DeviceRow, FindingRow, GameRow, QuickPanel, QuickRow, ShortcutRow, StepRow, Theme, TileRow, Tools};
use openperipherals::{
    clash,
    command::{self, Item},
    doctor::{self, Finding},
    games,
    gesture::{Gesture, Made},
    levels::{self, Levels},
    mixer,
    model::*,
    setup,
    sound::{Device, Kind, Volume},
    win,
};
use slint::{ComponentHandle, Global, ModelRc, Timer, TimerMode, VecModel};
/// What the keyboard can do while a game runs.
const PLANS: [&str; 4] = ["As it is", "SOCD off", "All off", "Rapid Trigger"];
use std::{
    collections::BTreeSet,
    rc::Rc,
    sync::mpsc::channel,
    thread,
    time::{Duration, Instant},
};

const LOOK: Duration = Duration::from_millis(15);
/// Windows sometimes chooses another device a moment after one came or went.
const SETTLE: Duration = Duration::from_secs(5);
/// Someone who only starts a game by mistake is not asked.
const PLAYING: Duration = Duration::from_secs(10);
const ROWS: usize = 9;
/// Registered shortcuts: 1 to 6 are the older slots.
const PANEL: u8 = 7;
const FIRST: u8 = 10;
const TABS: [&str; 6] = ["quick", "shortcuts", "devices", "games", "fix", "macros"];

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Source {
    Keys(Chord),
    Button(String, u8),
}

struct Live {
    source: Source,
    shortcut: Shortcut,
    gesture: Gesture,
}

#[derive(Clone, Copy, PartialEq)]
enum Record {
    Trigger,
    Panel,
    Step,
}

#[derive(Default)]
pub(super) struct Runtime {
    panel: Option<QuickPanel>,
    panel_since: Option<Instant>,
    /// The panel has had the keyboard.
    panel_seen: bool,
    /// The window and program that were in front before the panel.
    back: usize,
    items: Vec<Item>,
    shown: Vec<usize>,
    first: usize,
    rows: Rc<VecModel<QuickRow>>,

    pub(super) levels: Levels,
    front: String,
    front_game: bool,
    front_since: Option<Instant>,
    offer: Option<String>,

    chords: Vec<(u8, Chord)>,
    failed: Vec<Chord>,
    live: Vec<Live>,
    live_timer: Timer,
    record: Option<(Record, bool)>,
    record_timer: Timer,
    /// The keys may still be down when they have just been set.
    recorded: Option<Instant>,
    pub(super) edit: Option<usize>,
    picks: Vec<Item>,

    /// Whether the headset has said if it is on.
    heard: bool,
    connected: Option<BTreeSet<String>>,
    changed: Option<Instant>,
    findings: Vec<Finding>,
    checking: bool,

    /// The keyboard is being set for a game, how often that failed, and when it is tried again.
    pub(super) keys_busy: bool,
    pub(super) keys_failed: u32,
    pub(super) keys_next: Option<Instant>,
    quick_look: Option<Instant>,
    tile_rows: Rc<VecModel<TileRow>>,

    shortcut_rows: Rc<VecModel<ShortcutRow>>,
    step_rows: Rc<VecModel<StepRow>>,
    pick_rows: Rc<VecModel<StepRow>>,
    output_rows: Rc<VecModel<DeviceRow>>,
    input_rows: Rc<VecModel<DeviceRow>>,
    game_rows: Rc<VecModel<GameRow>>,
    finding_rows: Rc<VecModel<FindingRow>>,
}

fn file(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

/// Known devices in the user's order, and new ones after them.
fn merge(ranked: &mut Vec<Ranked>, now: &[Device], used: Option<&String>) {
    let fresh = ranked.is_empty();
    // At first the one in use is the best.
    let first = now.iter().filter(|d| fresh && Some(&d.id) == used);
    for d in first.chain(now).filter(|d| !d.is_cable()) {
        if ranked.iter().any(|r| r.id == d.id) {
            continue;
        }
        // In another socket the same device has another id.
        match ranked.iter_mut().find(|r| r.name == d.label() && now.iter().all(|n| n.id != r.id)) {
            Some(r) => r.id = d.id.clone(),
            None => ranked.push(Ranked { id: d.id.clone(), name: d.label(), skip: false }),
        }
    }
    ranked.truncate(24);
}

fn best<'a>(ranked: &'a [Ranked], there: &BTreeSet<String>) -> Option<&'a str> {
    ranked.iter().find(|r| !r.skip && there.contains(&r.id)).map(|r| r.id.as_str())
}

/// The shortcut for this button: one for the program in front before one for everywhere.
fn choose<'a>(all: &'a [Shortcut], source: &Source, front: &str, layer: bool) -> Option<&'a Shortcut> {
    let fits = |s: &&Shortcut| match source {
        Source::Keys(c) => s.chord == Some(*c),
        Source::Button(id, b) => s.button.as_ref().is_some_and(|(i, n)| i == id && n == b),
    };
    let full = |s: &&Shortcut| !(s.tap.is_empty() && s.double.is_empty() && s.hold.is_empty());
    let of = |layer: bool| {
        let fitting = || all.iter().filter(|s| s.layer == layer).filter(fits).filter(full);
        fitting().find(|s| !s.app.is_empty() && s.app == front).or_else(|| fitting().find(|s| s.app.is_empty()))
    };
    // What the second layer does not change stays as it is.
    if layer { of(true).or_else(|| of(false)) } else { of(false) }
}

pub(super) fn has_buttons(s: &Settings, id: &str) -> bool {
    s.control.shortcuts.iter().any(|x| x.button.as_ref().is_some_and(|b| b.0 == id))
}

fn steps_of(s: &mut Shortcut, slot: i32) -> &mut Vec<String> {
    match slot {
        0 => &mut s.tap,
        1 => &mut s.double,
        _ => &mut s.hold,
    }
}

fn released() {
    let end = Instant::now() + Duration::from_secs(3);
    while keys::held(Chord { key: 0x11, modifiers: 0 }) && Instant::now() < end {
        thread::sleep(LOOK);
    }
}

impl State {
    // ---------- Doing what is asked ----------

    /// Do it and tell what happened.
    pub(super) fn run(&mut self, text: &str) {
        let (Ok(note) | Err(note)) = self.command(text);
        if !note.is_empty() {
            self.pop(note.clone(), false);
            self.say(note);
        }
    }

    fn output_id(&self) -> Option<String> {
        self.windows.as_ref()?.output.clone()
    }

    /// Turn a whole device. Returns the new level.
    fn turn(&self, id: Option<String>, arg: &str) -> Result<i32, String> {
        let id = id.ok_or("There is no sound device.")?;
        let v = Volume::open(&id).map_err(|e| e.to_string())?;
        let now = v.read().map_err(|e| e.to_string())?.0;
        let to = command::turned(arg, now).ok_or("That is not a volume.")?;
        if !engine::demo() {
            v.level(to).map_err(|e| e.to_string())?;
        }
        Ok(to)
    }

    pub(super) fn mute_device(&self, id: Option<String>, on: Option<bool>) -> Result<bool, String> {
        let id = id.ok_or("There is no sound device.")?;
        let v = Volume::open(&id).map_err(|e| e.to_string())?;
        let to = on.unwrap_or(!v.read().map_err(|e| e.to_string())?.1);
        if !engine::demo() {
            v.mute(to).map_err(|e| e.to_string())?;
        }
        Ok(to)
    }

    fn turn_app(&mut self, exe: &str, level: Option<&str>, mute: Option<Option<bool>>) -> Result<String, String> {
        let name = games::name(exe);
        let output = self.output_id().ok_or("There is no sound device.")?;
        let apps = mixer::read(&output, &self.s.control.routes).map_err(|e| e.to_string())?;
        let app = apps.iter().find(|a| a.exe == exe).ok_or_else(|| format!("{name} plays no sound right now."))?;
        let to = level.map_or(Some(app.level), |l| command::turned(l, app.level)).ok_or("That is not a volume.")?;
        let muted = mute.map_or(app.muted, |m| m.unwrap_or(!app.muted));
        self.set_apps(vec![(exe.into(), to, muted)]);
        self.control.levels.set(&mut self.s.control, exe, to, muted);
        self.dirty();
        Ok(if muted { format!("{name} · Muted") } else { format!("{name} · {to}%") })
    }

    fn set_apps(&mut self, all: Vec<levels::Change>) {
        self.desk.touched(&all);
        let Some(output) = self.output_id().filter(|_| !engine::demo() && !all.is_empty()) else { return };
        if let Err(e) = mixer::set_all(&output, &self.s.control.routes, &all) {
            self.say(format!("The volume could not be changed: {e}"));
        }
    }

    pub(super) fn set_group(&mut self, i: usize, level: i32) {
        let all = self.control.levels.regroup(&mut self.s.control, |c| c.groups[i] = level.clamp(0, 100) as u8);
        self.set_apps(all);
        self.dirty();
    }

    fn set_balance(&mut self, to: i32) {
        let all = self.control.levels.regroup(&mut self.s.control, |c| levels::lean(c, to));
        self.set_apps(all);
        self.dirty();
        self.sync();
    }

    pub(super) fn next_group(&mut self, exe: &str) {
        let next = (levels::group(&self.s.control, exe) + 1) % 4;
        let all = self.control.levels.regroup(&mut self.s.control, |c| c.levels.entry(exe.into()).or_default().group = Some(next as u8));
        self.set_apps(all);
        self.dirty();
    }

    /// From the list of what plays, about once a second.
    pub(super) fn on_levels(&mut self, output: &str, list: &[mixer::App]) {
        if self.leaving || engine::demo() {
            return;
        }
        let (change, save) = self.control.levels.look(&mut self.s.control, output, list);
        self.set_apps(change);
        if save {
            self.dirty();
        }
    }

    /// Returns what to tell. Names are found in any letters.
    pub(super) fn command(&mut self, text: &str) -> Result<String, String> {
        let text = text.trim();
        let (what, arg) = text.split_once(' ').unwrap_or((text, ""));
        let arg = arg.trim();
        let off = (arg == "off").then_some(false);
        let same = |n: &str| n.to_lowercase() == arg.to_lowercase();
        let input = self.windows.as_ref().and_then(|w| w.input.clone());
        let nothing = Ok(String::new());
        match what {
            "mute" | "talk" | "hush" if off.is_some() => {
                self.mute_device(input, off)?;
                Ok("Microphone on".into())
            }
            "mute" | "talk" | "hush" => {
                if !engine::demo() {
                    self.mute_microphone();
                }
                nothing
            }
            "mic" => Ok(format!("Microphone {}%", self.turn(input, arg)?)),
            "volume" => Ok(format!("Volume {}%", self.turn(self.output_id(), arg)?)),
            "speakers" => Ok(if self.mute_device(self.output_id(), off)? { "Sound muted" } else { "Sound on" }.into()),
            "front" => self.turn_app(&self.control.front.clone(), Some(arg), None),
            "front-mute" => self.turn_app(&self.control.front.clone(), None, Some(None)),
            "app" => {
                let (exe, level) = arg.rsplit_once(' ').ok_or("Say which app and how loud.")?;
                self.turn_app(exe, Some(level), None)
            }
            "app-mute" => self.turn_app(arg.strip_suffix(" off").unwrap_or(arg), None, Some(arg.ends_with(" off").then_some(false))),
            "game" | "chat" | "music" => {
                let i = ["game", "chat", "music"].iter().position(|g| *g == what).unwrap_or(0);
                let to = command::turned(arg, self.s.control.groups[i].into()).ok_or("That is not a volume.")?;
                self.set_group(i, to);
                self.sync();
                Ok(format!("{} · {to}%", levels::GROUPS[i]))
            }
            "balance" => {
                let n: i32 = arg.parse().map_err(|_| "That is not a number.")?;
                let to = if arg.starts_with(['+', '-']) { levels::balance(&self.s.control) + n } else { n }.clamp(-100, 100);
                self.set_balance(to);
                let [game, chat, _] = self.s.control.groups;
                Ok(if to == 0 { "Game and chat even".into() } else { format!("Game {game}%  ·  Chat {chat}%") })
            }
            "output" | "input" => {
                let w = self.windows.as_ref().ok_or("Windows audio is unavailable.")?;
                let list = if what == "output" { &w.outputs } else { &w.inputs };
                let d = list.iter().find(|d| d.id == arg || same(&d.label())).ok_or("That device is not connected.")?;
                let (id, label) = (d.id.clone(), d.label());
                if what == "input" && w.calls != w.input && w.input.as_ref() == Some(&id) {
                    // Only calls use another one.
                    self.switch_to(id, true);
                } else {
                    self.use_device(id);
                }
                Ok(label)
            }
            "next-output" | "next-input" => self.next_device(what == "next-input"),
            "play" | "next" | "previous" | "stop-music" => {
                let (key, modifiers) = match what {
                    "next" => (0xb0, 0),
                    "previous" => (0xb1, 0),
                    "stop-music" => (0xb2, 0),
                    _ => (0xb3, 0),
                };
                self.type_later(vec![Typed::Keys(Chord { key, modifiers })]);
                nothing
            }
            "sleep" => {
                if engine::demo() {
                    return nothing;
                }
                thread::spawn(|| {
                    // Letting go of the key would wake it up again.
                    released();
                    thread::sleep(Duration::from_millis(400));
                    if !win::sleep() {
                        post(|s| s.say("Windows did not allow that."));
                    }
                });
                nothing
            }
            "brightness" => {
                let by = arg.parse::<i32>().ok().filter(|n| n.abs() <= 100).ok_or("Say how much, such as +10.")?;
                if !engine::demo() {
                    thread::spawn(move || {
                        let note = brighten(by);
                        post(move |s| s.pop(note, false));
                    });
                }
                nothing
            }
            "desk" => {
                self.switch_desk(self.s.desk.off);
                nothing
            }
            "music-lights" => {
                if self.s.desk.off && self.s.desk.music_light {
                    self.switch_desk(true);
                } else {
                    self.desk_option(5);
                }
                Ok(if self.s.desk.music_light { "Lights follow the music" } else { "Lights no longer follow the music" }.into())
            }
            "pause-shortcuts" => {
                self.s.control.paused = !self.s.control.paused;
                self.changed();
                Ok(if self.s.control.paused { "Shortcuts are off" } else { "Shortcuts are on" }.into())
            }
            "equalizer" => {
                let on = !self.eq().on;
                self.edit_eq(|e| e.on = on);
                Ok(if on { "Equalizer on" } else { "Equalizer off" }.into())
            }
            "bass" | "treble" => {
                let n = arg.parse::<f32>().ok().filter(|n| n.is_finite()).ok_or("Say how much, such as +1.")?.clamp(-12., 12.);
                self.edit_eq(|e| {
                    e.on = true;
                    let fits = |b: &&mut Band| b.kind.has_gain() && if what == "bass" { b.freq <= 160. } else { b.freq >= 4000. };
                    e.bands.iter_mut().filter(fits).for_each(|b| b.gain += n);
                    e.preset = CUSTOM.into();
                });
                Ok(format!("{} {what}", if n < 0. { "Less" } else { "More" }))
            }
            "voice" => {
                let on = !self.voice_on;
                if on && matches!(self.voice_gap(), Some(g) if g != super::Gap::Own) {
                    return Err("Set up the voice changer in the window first.".into());
                }
                self.set_voice(on);
                Ok(if on { "Voice changer on" } else { "Voice changer off" }.into())
            }
            "preset" => {
                let i = self.presets().iter().position(|p| same(&p.preset)).ok_or_else(|| format!("There is no equalizer “{arg}”"))?;
                let e = self.presets().swap_remove(i);
                self.use_eq(e);
                Ok(arg.into())
            }
            // Two words for the same since scenes and profiles are one.
            "scene" | "profile" => {
                let n = self.setups().into_iter().find(|n| same(n)).ok_or_else(|| format!("There is no profile “{arg}”"))?;
                self.wear(&n);
                // One that keeps more than a sound tells by itself.
                if self.s.desk.scene.as_ref() == Some(&n) { nothing } else { Ok(format!("Profile · {n}")) }
            }
            "next-scene" => {
                self.next_setup();
                nothing
            }
            "sound" => {
                self.play_clip(self.clip_named(arg).ok_or_else(|| format!("There is no sound “{arg}”"))?);
                nothing
            }
            "stop-sounds" => {
                self.stop_sounds();
                nothing
            }
            "autopilot" => {
                let on = !self.s.desk.autopilot;
                self.set_autopilot(on);
                Ok(if on { "Autopilot on" } else { "Autopilot off" }.into())
            }
            "aim" | "layer" => Ok(self.switch_held(what)),
            "dpi-next" | "dpi-previous" => self.next_step(what == "dpi-previous"),
            "macro" => {
                self.run_macro(arg);
                nothing
            }
            "game-mode" => {
                let on = !self.s.control.game_mode.on;
                self.s.control.game_mode.on = on;
                self.dirty();
                self.sync_macros();
                Ok(if on { "Game Mode on" } else { "Game Mode off" }.into())
            }
            "dpi" => {
                let n = arg.parse::<i32>().unwrap_or(0).clamp(-50, 50) * 100;
                let mice: Vec<_> = self.mice().map(|(id, r)| (id.clone(), r.dpi, r.hz, r.steps.clone())).collect();
                if mice.is_empty() {
                    return Err("No mouse answers right now.".into());
                }
                for (id, dpi, hz, steps) in mice {
                    let to = i32::from(dpi) + n;
                    if let Some(s) = steps.iter().min_by_key(|s| (i32::from(**s) - to).abs()) {
                        self.set_mouse(&id, *s, hz);
                    }
                }
                // The mouse says itself when it has changed.
                nothing
            }
            "panel" => {
                self.toggle_panel();
                nothing
            }
            "window" => {
                self.show();
                nothing
            }
            "show" => {
                self.show();
                self.open_page(arg);
                nothing
            }
            "setup-game" => self.setup_game(arg),
            "fix-equalizer" => {
                self.show();
                self.system_fix();
                nothing
            }
            "restart-sound" => {
                if engine::demo() {
                    return nothing;
                }
                thread::spawn(|| {
                    let (Ok(note) | Err(note)) = setup::restart_sound();
                    post(move |s| {
                        s.say(note);
                        s.examine();
                    });
                });
                nothing
            }
            "open" if !arg.is_empty() => {
                if !engine::demo() {
                    win::open(arg);
                }
                nothing
            }
            "keys" | "type" | "wait" => {
                self.steps(&[text.to_string()]);
                nothing
            }
            _ => Err(format!("“{text}” is not known.")),
        }
    }

    pub(super) fn open_page(&mut self, page: &str) {
        let ui = self.ui();
        match page {
            "mixer" => {
                ui.set_sheet("mixer".into());
            }
            "desk" | "board" | "sound" | "batteries" | "profiles" => ui.set_sheet(page.into()),
            "settings" => {
                ui.set_sheet("".into());
                ui.set_page("settings".into());
            }
            _ => {
                let tab = TABS.iter().position(|t| *t == page).unwrap_or(0) as i32;
                Tools::get(&self.ui).set_tab(tab);
                ui.set_sheet("tools".into());
                self.opened(tab);
            }
        }
    }

    // ---------- Steps ----------

    fn steps(&mut self, steps: &[String]) {
        let typing = steps.iter().filter(|s| command::types(s)).count();
        if typing > 1 && self.control.front_game && !self.s.control.macros_in_games {
            return self.pop("Several keys at once are off in games", false);
        }
        if let [one] = steps
            && !command::types(one)
            && !one.starts_with("wait")
        {
            return self.run(&one.clone());
        }
        let mut todo = vec![];
        for s in steps {
            let (what, arg) = s.split_once(' ').unwrap_or((s, ""));
            todo.push(match what {
                "wait" => Typed::Wait(arg.parse().unwrap_or(100).min(5000)),
                "type" => Typed::Text(arg.into()),
                "keys" => match keys::parse(arg) {
                    // It would start itself again.
                    Some(c) if self.gear.hotkeys.conflicts(c) => return self.pop("These keys are themselves a shortcut", false),
                    Some(c) => Typed::Keys(c),
                    None => return self.pop(format!("“{arg}” is not a key"), false),
                },
                _ => Typed::Command(s.clone()),
            });
        }
        self.type_later(todo);
    }

    /// One after the other, away from the window's thread.
    fn type_later(&self, todo: Vec<Typed>) {
        if engine::demo() || self.leaving {
            return;
        }
        thread::spawn(move || {
            for t in todo {
                let done = match t {
                    Typed::Wait(ms) => {
                        thread::sleep(Duration::from_millis(ms));
                        Ok(())
                    }
                    Typed::Keys(c) => {
                        released();
                        keys::send(c)
                    }
                    Typed::Text(t) => {
                        released();
                        keys::text(&t)
                    }
                    Typed::Command(c) => {
                        let (tx, rx) = channel();
                        post(move |s| {
                            s.run(&c);
                            let _ = tx.send(());
                        });
                        let _ = rx.recv_timeout(Duration::from_secs(3));
                        Ok(())
                    }
                };
                if let Err(e) = done {
                    return post(move |s| s.pop(e, false));
                }
            }
        });
    }

    // ---------- Shortcuts ----------

    /// Returns whether the button has a shortcut here.
    pub(super) fn pressed(&mut self, source: Source) -> bool {
        if self.control.record.is_some() {
            if let (Some((Record::Trigger, _)), Source::Button(id, b)) = (self.control.record, &source) {
                let button = (id.clone(), *b);
                self.recorded(None, Some(button));
            }
            return true;
        }
        let now = Instant::now();
        let made = if let Some(l) = self.control.live.iter_mut().find(|l| l.source == source) {
            l.gesture.press(now).map(|m| (l.shortcut.clone(), m))
        } else {
            let front = win::front_program().map(|p| file(&p)).unwrap_or_default();
            let Some(s) = choose(&self.s.control.shortcuts, &source, &front, self.hands.layer).cloned() else { return false };
            if self.s.control.paused && !resumes(&s) {
                return false;
            }
            let mut gesture = Gesture::new(!s.double.is_empty(), !s.hold.is_empty());
            let made = gesture.press(now).map(|m| (s.clone(), m));
            self.control.live.push(Live { source, shortcut: s, gesture });
            self.control.live_timer.start(TimerMode::Repeated, LOOK, || {
                with(State::look_at_buttons);
            });
            made
        };
        if let Some((s, m)) = made {
            self.perform(&s, m);
        }
        true
    }

    pub(super) fn button_released(&mut self, id: &str, b: u8) {
        let now = Instant::now();
        let source = Source::Button(id.into(), b);
        let made = self.control.live.iter_mut().find(|l| l.source == source).and_then(|l| Some((l.shortcut.clone(), l.gesture.release(now)?)));
        if let Some((s, m)) = made {
            self.perform(&s, m);
        }
    }

    fn look_at_buttons(&mut self) {
        let now = Instant::now();
        let mut made = vec![];
        for l in &mut self.control.live {
            let up = match &l.source {
                Source::Keys(c) => !keys::down(c.key),
                // Gone while it was held.
                Source::Button(id, _) => !self.gear.devices.get(id).is_some_and(|d| d.listening),
            };
            if up && l.gesture.down() {
                made.extend(l.gesture.release(now).map(|m| (l.shortcut.clone(), m)));
            }
            made.extend(l.gesture.tick(now).map(|m| (l.shortcut.clone(), m)));
        }
        self.control.live.retain(|l| !l.gesture.finished());
        if self.control.live.is_empty() {
            self.control.live_timer.stop();
        }
        for (s, m) in made {
            self.perform(&s, m);
        }
    }

    fn perform(&mut self, s: &Shortcut, made: Made) {
        if self.leaving {
            return;
        }
        // Without anything else to tell apart it is held from the moment it is pressed.
        let plain = s.double.is_empty() && s.hold.is_empty();
        let steps = match made {
            Made::Double => &s.double,
            Made::Hold => &s.hold,
            Made::Let if !plain => &s.hold,
            Made::Tap | Made::Let => &s.tap,
        };
        let holds = made == Made::Hold || made == Made::Let || (made == Made::Tap && plain);
        let (last, rest): (Vec<String>, Vec<String>) = steps.iter().cloned().partition(|x| holds && self.lasts(x));
        for step in last {
            self.hold(&step, made != Made::Let);
        }
        if made == Made::Let {
            return;
        }
        if !rest.is_empty() {
            self.steps(&rest);
        }
    }

    /// No button is being chosen.
    pub(super) fn control_free(&self) -> bool {
        self.control.record.is_none()
    }

    /// Keys pressed now are for the page of shortcuts.
    pub(super) fn setting_keys(&self) -> bool {
        self.control.record.is_some() || self.control.recorded.is_some_and(|t| t.elapsed() < Duration::from_millis(700))
    }

    pub(super) fn control_hotkey(&mut self, slot: u8) {
        if self.setting_keys() {
            return;
        }
        if slot == PANEL {
            return self.toggle_panel();
        }
        if let Some((_, c)) = self.control.chords.iter().find(|c| c.0 == slot).copied() {
            self.pressed(Source::Keys(c));
        }
    }

    /// Ask Windows for the keys that are wanted now. Those for one program only while it is in
    /// front, so that they work as usual everywhere else.
    pub(super) fn register(&mut self) {
        if engine::demo() {
            return;
        }
        self.control.failed.clear();
        let c = &self.s.control;
        let mut wanted: Vec<Chord> = vec![];
        let here = |s: &&Shortcut| (s.app.is_empty() || s.app == self.control.front) && (!s.layer || self.hands.layer);
        for s in c.shortcuts.iter().filter(here).filter(|s| !c.paused || resumes(s)) {
            if let Some(k) = s.chord.filter(|k| !wanted.contains(k) && Some(*k) != c.panel_key)
                && !(s.tap.is_empty() && s.double.is_empty() && s.hold.is_empty())
            {
                wanted.push(k);
            }
        }
        let panel = c.panel_key;
        self.control.chords.retain(|(slot, k)| {
            let stays = wanted.contains(k);
            if !stays {
                let _ = self.gear.hotkeys.replace(*slot, None);
            }
            stays
        });
        if self.gear.hotkeys.replace(PANEL, panel).is_err() {
            self.control.failed.extend(panel);
        }
        for k in wanted {
            if self.control.chords.iter().any(|c| c.1 == k) {
                continue;
            }
            let Some(slot) = (FIRST..=250).find(|i| self.control.chords.iter().all(|c| c.0 != *i)) else { break };
            match self.gear.hotkeys.replace(slot, Some(k)) {
                Ok(()) => self.control.chords.push((slot, k)),
                Err(_) => self.control.failed.push(k),
            }
        }
    }

    /// After other settings were loaded.
    pub(super) fn restart_control(&mut self) {
        self.control.edit = None;
        self.control.live.clear();
        self.register();
    }

    /// Why a shortcut may not work, and whether taking the key away from the others helps.
    fn clash(&self, i: usize) -> Option<(String, bool)> {
        let c = &self.s.control;
        let s = c.shortcuts.get(i)?;
        if let Some(o) = clash::twice(&c.shortcuts, i).map(|j| &c.shortcuts[j]) {
            let other = [&o.tap, &o.double, &o.hold].into_iter().flatten().next().map(|x| self.step_name(x, &command::fixed().collect::<Vec<_>>()));
            return Some((other.map_or("Used twice".into(), |o| format!("Used twice, also for “{o}”")), true));
        }
        if let Some(k) = s.chord {
            if c.panel_key == Some(k) {
                return Some(("Also opens the quick panel".into(), true));
            }
            if self.s.hotkeys.values().any(|h| *h == k) {
                return Some(("Also a shortcut of the keyboard page".into(), true));
            }
            if self.control.failed.contains(&k) {
                return Some(("Taken by Windows or another app".into(), false));
            }
            if s.app.is_empty() && clash::needed(k) {
                return Some(("Other apps no longer get these keys".into(), false));
            }
        }
        if let Some((id, b)) = &s.button
            && self.s.button_maps.get(id).and_then(|m| m.get(b)).is_some_and(|a| *a != 0)
        {
            return Some(("Replaces what the button does on the page of the device".into(), true));
        }
        None
    }

    /// The key or button starts only the shortcut that is being edited.
    fn only_here(&mut self) {
        let Some(s) = self.control.edit.and_then(|i| self.s.control.shortcuts.get(i)).cloned() else { return };
        while let Some(j) = self.control.edit.and_then(|i| clash::twice(&self.s.control.shortcuts, i)) {
            let o = &mut self.s.control.shortcuts[j];
            (o.chord, o.button) = (None, None);
        }
        if let Some(k) = s.chord {
            self.s.control.panel_key.take_if(|p| *p == k);
            let slots: Vec<u8> = self.s.hotkeys.iter().filter(|h| *h.1 == k).map(|h| *h.0).collect();
            for slot in slots {
                let _ = self.gear.hotkeys.replace(slot, None);
                self.s.hotkeys.remove(&slot);
                if let Some(m) = self.s.button_maps.get_mut(keys::KEYBOARD) {
                    m.remove(&slot);
                }
            }
        }
        if let Some((id, b)) = &s.button && let Some(m) = self.s.button_maps.get_mut(id) {
            m.remove(b);
        }
        self.changed();
        self.sync();
    }

    fn trigger_name(&self, s: &Shortcut) -> String {
        if let Some(l) = s.chord.and_then(keys::label) {
            return l;
        }
        let Some((id, b)) = &s.button else { return "Press to set".into() };
        if id == openperipherals::hid::gear::HEADSET {
            return format!("Headset G{b}");
        }
        let names = ["Left", "Right", "Wheel", "Back", "Forward", "DPI shift", "G7", "G8", "G9", "Tilt right", "Tilt left"];
        format!("Mouse {}", names.get(*b as usize - 1).unwrap_or(&"button"))
    }

    fn step_name(&self, step: &str, all: &[Item]) -> String {
        let (what, arg) = step.split_once(' ').unwrap_or((step, ""));
        match what {
            "keys" => format!("Press {arg}"),
            "type" => format!("Type “{arg}”"),
            "wait" => format!("Wait {arg} ms"),
            "macro" => format!("Macro {arg}"),
            "scene" | "profile" => format!("Profile {arg}"),
            "open" => format!("Open {}", arg.rsplit(['\\', '/']).find(|p| !p.is_empty()).unwrap_or(arg)),
            _ => all.iter().find(|i| i.command == step).map_or_else(|| step.into(), |i| i.title.clone()),
        }
    }

    fn start_record(&mut self, what: Record) {
        self.control.record = Some((what, false));
        if what == Record::Trigger {
            self.gear.devices.values().for_each(|d| d.worker.send(openperipherals::hid::gear::Command::Listen(true)));
        }
        self.control.record_timer.start(TimerMode::Repeated, LOOK, || {
            with(State::look_for_keys);
        });
        self.sync_tools();
    }

    fn look_for_keys(&mut self) {
        let Some((what, armed)) = self.control.record else { return self.control.record_timer.stop() };
        let now = keys::now();
        if !armed {
            // The key that pressed the button in the window does not count.
            if now.is_none() {
                self.control.record = Some((what, true));
            }
            return;
        }
        if !win::in_front() {
            return self.stop_record();
        }
        match now {
            Some(Chord { key: 0x1b, modifiers: 0 }) => self.stop_record(),
            Some(c) if what != Record::Step && !keys::valid_trigger(c) => {
                self.say("Use Ctrl or Alt with a key, or a function key. F12 and plain F13 are reserved.");
            }
            Some(c) => self.recorded(Some(c), None),
            None => {}
        }
    }

    fn stop_record(&mut self) {
        self.control.record = None;
        self.control.record_timer.stop();
        self.listen_again();
        self.sync_tools();
    }

    fn recorded(&mut self, chord: Option<Chord>, button: Option<(String, u8)>) {
        let Some((what, _)) = self.control.record else { return };
        match what {
            Record::Panel => self.s.control.panel_key = chord,
            Record::Trigger => {
                if let Some(s) = self.control.edit.and_then(|i| self.s.control.shortcuts.get_mut(i)) {
                    (s.chord, s.button) = (chord, button);
                }
            }
            Record::Step => {
                if let Some(l) = chord.and_then(keys::label) {
                    self.add_step(format!("keys {l}"));
                }
            }
        }
        self.control.recorded = Some(Instant::now());
        self.stop_record();
        self.changed();
        let warning = match what {
            Record::Trigger => self.control.edit.and_then(|i| self.clash(i)).map(|c| c.0),
            Record::Panel => chord.filter(|k| self.s.control.shortcuts.iter().any(|s| s.chord == Some(*k)) || self.s.hotkeys.values().any(|h| h == k))
                .map(|_| "These keys are also a shortcut, which no longer works".into()),
            Record::Step => None,
        };
        if let Some(w) = warning {
            self.say(w);
        }
    }

    fn changed(&mut self) {
        self.register();
        self.listen_again();
        self.dirty();
        self.sync_tools();
    }

    fn add_step(&mut self, step: String) {
        let slot = Tools::get(&self.ui).get_slot();
        let Some(s) = self.control.edit.and_then(|i| self.s.control.shortcuts.get_mut(i)) else { return };
        let steps = steps_of(s, slot);
        if steps.len() >= 12 {
            return self.say("Twelve steps are the most.");
        }
        steps.push(step);
        self.changed();
    }

    fn new_shortcut(&mut self, app: String) {
        let c = &mut self.s.control;
        if c.shortcuts.len() >= 100 {
            return self.say("A hundred shortcuts are the most.");
        }
        let id = c.shortcuts.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        c.shortcuts.push(Shortcut { id, app, ..Shortcut::default() });
        let i = c.shortcuts.len() - 1;
        self.edit_shortcut(i);
    }

    fn edit_shortcut(&mut self, i: usize) {
        self.control.edit = (i < self.s.control.shortcuts.len()).then_some(i);
        let ui = Tools::get(&self.ui);
        ui.set_tab(1);
        ui.set_slot(0);
        self.offer_steps("");
        self.sync_tools();
    }

    fn done_editing(&mut self) {
        // One that does nothing is not worth keeping.
        if let Some(i) = self.control.edit.take()
            && self.s.control.shortcuts.get(i).is_some_and(|s| {
                (s.chord.is_none() && s.button.is_none()) || (s.tap.is_empty() && s.double.is_empty() && s.hold.is_empty())
            })
        {
            self.s.control.shortcuts.remove(i);
        }
        self.changed();
    }

    fn offer_steps(&mut self, text: &str) {
        let all = self.catalogue(true);
        self.control.picks = command::search(&all, text).into_iter().take(8).map(|i| all[i].clone()).collect();
        put(&self.control.pick_rows, self.control.picks.iter().map(|i| StepRow { text: i.title.as_str().into(), about: i.about.as_str().into() }));
    }

    // ---------- What there is to choose ----------

    /// `steps`: for a button, which cannot turn something to a place, only up and down.
    fn catalogue(&self, steps: bool) -> Vec<Item> {
        let item = |title: String, about: &str, command: String| Item { title, about: about.into(), command, ..Item::default() };
        let level = |title: String, about: String, command: &str, level: i32| Item {
            title,
            about,
            command: command.into(),
            level: Some(level),
            words: "volume louder quieter",
        };
        let mut all = vec![];
        let w = self.windows.as_ref();
        if !steps {
            if let Some(g) = &self.control.offer {
                all.push(item(format!("Set up {}", games::name(g)), "New game · its own sound and mouse DPI", format!("setup-game {g}")));
            }
            let read = |id: &Option<String>| Volume::open(id.as_deref()?).and_then(|v| v.read()).ok();
            if let Some((v, _)) = w.and_then(|w| read(&w.output)) {
                all.push(level("Volume".into(), w.and_then(|w| w.listening()).map(Device::label).unwrap_or_default(), "volume", v));
            }
            let front = self.desk.mixer.iter().find(|a| a.exe == self.control.front && !a.exe.is_empty());
            if let Some(a) = front {
                all.push(level(format!("{} volume", games::name(&a.exe)), "In front".into(), &format!("app {}", a.exe), a.level));
            }
            if let Some((v, muted)) = w.and_then(|w| read(&w.input)) {
                let title = if muted { "Unmute my microphone" } else { "Mute my microphone" };
                all.push(Item { words: "mic mute", ..item(title.into(), "Microphone", "mute".into()) });
                all.push(level("Microphone level".into(), w.and_then(|w| w.speaking()).map(Device::label).unwrap_or_default(), "mic", v));
            }
            for a in self.desk.mixer.iter().filter(|a| a.exe != self.control.front && !a.exe.is_empty()) {
                all.push(level(format!("{} volume", games::name(&a.exe)), "App".into(), &format!("app {}", a.exe), a.level));
            }
            for (i, c) in ["game", "chat", "music"].iter().enumerate() {
                all.push(level(format!("{} volume", ["Games", "Chat", "Music"][i]), "All of them together".into(), c, self.s.control.groups[i].into()));
            }
        }
        for n in self.setups() {
            all.push(Item { words: "scene", ..item(format!("Profile {n}"), "Profile", format!("profile {n}")) });
        }
        for c in &self.s.board.clips {
            all.push(item(format!("Play {}", c.name), "Soundboard", format!("sound {}", c.name)));
        }
        if let Some(w) = w {
            for (list, what, about, used) in [(&w.outputs, "output", "Listen with", &w.output), (&w.inputs, "input", "Microphone", &w.input)] {
                for d in list.iter().filter(|d| !d.is_cable() && (steps || used.as_ref() != Some(&d.id))) {
                    all.push(item(format!("Use {}", d.label()), about, format!("{what} {}", d.id)));
                }
            }
        }
        for m in &self.s.control.macros {
            all.push(item(format!("Macro {}", m.name), "Macro", format!("macro {}", m.name)));
        }
        all.extend(command::fixed().filter(|i| steps || !(["mute", "talk", "hush", "panel"].contains(&i.command.as_str()))));
        if steps {
            let known = self.s.control.levels.keys().filter(|k| !k.is_empty());
            for exe in known {
                let name = games::name(exe);
                for (title, command) in [
                    (format!("{name} louder"), format!("app {exe} +10")),
                    (format!("{name} quieter"), format!("app {exe} -10")),
                    (format!("Mute {name}"), format!("app-mute {exe}")),
                ] {
                    all.push(item(title, "App volume", command));
                }
            }
        }

        for p in self.presets() {
            all.push(Item { words: "eq", ..item(format!("Equalizer {}", p.preset), "Equalizer preset", format!("preset {}", p.preset)) });
        }
        all
    }

    /// Those that come with the app, and the user's own.
    fn presets(&self) -> Vec<EqState> {
        let built = BUILT_IN.iter().map(|(n, g)| EqState::from_gains(n, g));
        let sounds = (1..games::SOUNDS.len()).map(games::sound);
        built.chain(sounds).chain(self.s.presets.iter().map(|p| EqState { preset: p.name.clone(), ..p.eq.clone() })).collect()
    }

    // ---------- Quick panel ----------

    fn panel_open(&self) -> bool {
        self.control.panel.as_ref().is_some_and(|p| p.window().is_visible())
    }

    pub(super) fn toggle_panel(&mut self) {
        if self.panel_open() {
            return self.close_panel(true);
        }
        if self.control.panel.is_none() {
            let Ok(p) = QuickPanel::new() else { return self.say("The quick panel could not be opened.") };
            p.set_rows(ModelRc::from(self.control.rows.clone()));
            p.on_typed(|t| {
                with(|s| s.find(&t));
            });
            p.on_run(|i| {
                // Later: it hides the window whose key press this is.
                post(move |s| s.run_row(i));
            });
            p.on_go(|n| {
                with(|s| s.go(n));
            });
            p.on_level(|i, v| {
                with(|s| s.level_row(i, v));
            });
            p.on_leave(|| post(|s| s.close_panel(true)));
            self.control.panel = Some(p);
        }
        self.control.back = win::front_window();
        if let Some(p) = win::front_program().filter(|_| !win::in_front()) {
            self.control.front = file(&p);
        }
        if let Some(o) = self.output_id()
            && let Ok(list) = mixer::read(&o, &self.s.control.routes)
        {
            self.desk.mixer = list;
        }
        self.control.items = self.catalogue(false);
        self.find("");
        let Some(p) = &self.control.panel else { return };
        let (from, to) = (Theme::get(&self.ui), Theme::get(p));
        to.set_palette(from.get_palette());
        to.set_own(from.get_own());
        to.set_accent(from.get_accent());
        to.set_daylight(from.get_daylight());
        to.set_glow_color(from.get_glow_color());
        to.set_still(from.get_still());
        p.set_text("".into());
        if let Err(e) = p.show() {
            eprintln!("{e}");
            return;
        }
        if let Some((width, height)) = win::work_area() {
            p.window().set_position(slint::LogicalPosition::new((width - 640.) / 2., height * 0.16));
        }
        self.control.panel_since = Some(Instant::now());
        self.control.panel_seen = false;
        State::present_panel(100);
    }

    fn present_panel(tries: u8) {
        Timer::single_shot(Duration::from_millis(if tries == 100 { 1 } else { 20 }), move || {
            with(|s| {
                let Some(p) = s.control.panel.as_ref().filter(|p| p.window().is_visible()) else { return };
                let handle = p.window().window_handle();
                if win::no_taskbar(&handle) {
                    if !engine::demo() {
                        win::insist(&handle);
                    }
                    p.invoke_take_focus();
                } else if tries > 0 {
                    State::present_panel(tries - 1);
                }
            });
        });
    }

    fn close_panel(&mut self, back: bool) {
        self.control.panel_since = None;
        if let Some(p) = self.control.panel.as_ref().filter(|p| p.window().is_visible()) {
            let _ = p.hide();
            if back {
                win::give_back(self.control.back);
            }
        }
    }

    fn find(&mut self, text: &str) {
        self.control.shown = command::search(&self.control.items, text);
        self.control.first = 0;
        if let Some(p) = &self.control.panel {
            p.set_at(0);
        }
        self.show_rows();
    }

    fn show_rows(&self) {
        let c = &self.control;
        put(
            &c.rows,
            c.shown.iter().skip(c.first).take(ROWS).map(|i| {
                let item = &c.items[*i];
                QuickRow { title: item.title.as_str().into(), about: item.about.as_str().into(), level: item.level.map_or(-1., |l| l as f32) }
            }),
        );
    }

    /// Up and down the list, which moves along at its ends.
    fn go(&mut self, n: i32) {
        let Some(p) = &self.control.panel else { return };
        let last = self.control.shown.len() as i32 - 1;
        let at = (self.control.first as i32 + p.get_at() + n).clamp(0, last.max(0));
        let first = (self.control.first as i32).clamp(at - ROWS as i32 + 1, at).max(0);
        self.control.first = first as usize;
        p.set_at(at - first);
        self.show_rows();
    }

    fn row(&self, i: i32) -> Option<usize> {
        self.control.shown.get(self.control.first + usize::try_from(i).ok()?).copied()
    }

    fn run_row(&mut self, i: i32) {
        let Some(item) = self.row(i).map(|i| self.control.items[i].clone()) else { return };
        self.close_panel(!item.command.starts_with("show") && item.command != "window");
        if item.level.is_none() {
            self.run(&item.command);
        }
    }

    fn level_row(&mut self, i: i32, v: f32) {
        let Some(i) = self.row(i) else { return };
        let to = (v.round() as i32).clamp(0, 100);
        let command = format!("{} {to}", self.control.items[i].command);
        if let Err(e) = self.command(&command) {
            return self.say(e);
        }
        self.control.items[i].level = Some(to);
        self.show_rows();
    }

    // ---------- The order of devices ----------

    /// The ends of the headset that is switched off: Windows still lists them.
    pub(super) fn asleep(&self) -> BTreeSet<String> {
        let Some(w) = self.windows.as_ref().filter(|_| self.name.is_some() && self.desk.headset == Some(false)) else { return BTreeSet::new() };
        let words: Vec<String> = self.name.iter().flat_map(|n| n.split_whitespace()).filter(|w| w.len() > 2).map(str::to_lowercase).collect();
        let named = |d: &&Device| d.kind == Kind::Headset && words.iter().any(|w| d.label().to_lowercase().contains(w));
        w.outputs.iter().chain(&w.inputs).filter(named).map(|d| d.id.clone()).collect()
    }

    pub(super) fn rank_devices(&mut self) {
        let Some(w) = &self.windows else { return };
        let asleep = self.asleep();
        let there: BTreeSet<String> = w.outputs.iter().chain(&w.inputs).map(|d| d.id.clone()).filter(|id| !asleep.contains(id)).collect();
        // The headset was off all the time. Only the app has learned it just now.
        let learned = !self.control.heard && self.name.is_some() && self.desk.headset.is_some();
        self.control.heard |= learned;
        let learned = learned && self.desk.headset == Some(false);
        if self.control.connected.as_ref() != Some(&there) {
            let first = self.control.connected.replace(there).is_none() || learned;
            self.control.changed = (!first).then(Instant::now);
        }
        if !self.s.control.rank || self.leaving || self.control.changed.is_none_or(|t| t.elapsed() > SETTLE) {
            return;
        }
        self.choose_best();
    }

    fn choose_best(&mut self) {
        let (Some(w), Some(there)) = (self.windows.clone(), &self.control.connected) else { return };
        let c = &mut self.s.control;
        merge(&mut c.outputs, &w.outputs, w.output.as_ref());
        merge(&mut c.inputs, &w.inputs, w.input.as_ref());
        let next: Vec<String> = [(best(&c.outputs, there), &w.output), (best(&c.inputs, there), &w.input)]
            .into_iter()
            .filter_map(|(want, is)| want.filter(|w| is.as_deref() != Some(*w)).map(Into::into))
            .collect();
        for id in next {
            if let Some(d) = w.outputs.iter().find(|d| d.id == id) {
                self.pop(format!("Listening with {}", d.label()), false);
            }
            self.use_device(id);
        }
    }

    fn next_device(&mut self, input: bool) -> Result<String, String> {
        let w = self.windows.as_ref().ok_or("Windows audio is unavailable.")?;
        let (list, used) = if input { (&w.inputs, &w.input) } else { (&w.outputs, &w.output) };
        let mut order = if input { self.s.control.inputs.clone() } else { self.s.control.outputs.clone() };
        merge(&mut order, list, used.as_ref());
        let ids: Vec<&Ranked> = order.iter().filter(|r| !r.skip && list.iter().any(|d| d.id == r.id)).collect();
        let at = ids.iter().position(|r| Some(&r.id) == used.as_ref()).map_or(0, |i| i + 1);
        let next = ids.get(at).or(ids.first()).filter(|r| Some(&r.id) != used.as_ref()).ok_or("There is no other device to switch to.")?;
        let (id, name) = (next.id.clone(), next.name.clone());
        self.use_device(id);
        Ok(name)
    }

    // ---------- Games ----------

    pub(super) fn start_control(&mut self) {
        thread::spawn(|| {
            let mut last = None;
            loop {
                let now = win::front_program();
                if now.is_some() && now != last {
                    last = now.clone();
                    post(move |s| s.on_front(&now.unwrap_or_default()));
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        self.register();
        self.sync_tools();
    }

    /// A game is in front, even if this window covers it for a moment.
    pub(super) fn in_game(&self) -> bool {
        self.control.front_game
    }

    pub(super) fn front(&self) -> &str {
        &self.control.front
    }

    fn on_front(&mut self, path: &str) {
        let exe = file(path);
        // This app itself does not count: what was in front before is what is meant.
        if win::in_front() || exe == self.control.front {
            return;
        }
        self.control.front = exe;
        self.control.front_game = games::is_game(path);
        self.control.front_since = Some(Instant::now());
        if self.s.control.shortcuts.iter().any(|s| !s.app.is_empty()) {
            self.register();
        }
    }

    pub(super) fn control_tick(&mut self) {
        // Clicked somewhere else. If it never got the keyboard it still does not stay forever.
        if let Some(t) = self.control.panel_since.filter(|_| !engine::demo()) {
            if win::in_front() {
                self.control.panel_seen = true;
            } else if self.control.panel_seen || t.elapsed() > Duration::from_secs(10) {
                self.close_panel(false);
            }
        }
        if !engine::demo() {
            openperipherals::hook::rest(Some(&self.s.control.game_mode).filter(|_| self.control.front_game && !win::in_front() && !self.leaving));
        }
        self.wheel_tick();
        if self.ui().get_sheet() != "tools" {
            self.end_macro();
        }
        self.rank_devices();
        if self.control.edit.is_some() && (self.ui().get_sheet() != "tools" || Tools::get(&self.ui).get_tab() != 1) {
            self.done_editing();
        }
        if self.control.record.is_some() && self.ui().get_sheet() != "tools" {
            self.stop_record();
        }
        if self.control.front_game && self.control.front_since.is_some_and(|t| t.elapsed() > PLAYING) {
            self.control.front_since = None;
            let exe = self.control.front.clone();
            if !self.s.control.known_games.contains(&exe) {
                self.s.control.known_games.push(exe.clone());
                self.dirty();
                if self.s.control.offer_games && self.game_rule(&exe).is_none() {
                    let key = self.s.control.panel_key.and_then(keys::label);
                    let how = key.map_or("Set it up under Control".into(), |k| format!("{k} to set it up"));
                    self.pop(format!("New game: {} · {how}", games::name(&exe)), true);
                    self.control.offer = Some(exe);
                }
                self.sync_tools();
            }
        }
    }

    fn game_rule(&self, exe: &str) -> Option<&Rule> {
        self.s.desk.rules.iter().find(|r| r.when == When::App(exe.into()))
    }

    /// A scene with a sound that suits the game, and a rule that chooses it.
    fn setup_game(&mut self, exe: &str) -> Result<String, String> {
        if exe.is_empty() {
            return Err("Say which game.".into());
        }
        let name = games::name(exe);
        self.control.offer.take_if(|o| o == exe);
        if self.game_rule(exe).is_some() {
            return Ok(format!("{name} is already set up"));
        }
        let mut free = name.clone();
        let mut i = 2;
        let taken = self.setups();
        while taken.contains(&free) {
            free = format!("{name} ({i})");
            i += 1;
        }
        let mut scene = self.capture(&free, [true, false, false, true, false]);
        scene.profile = None;
        scene.voice_on = None;
        if let Some(p) = &mut scene.sound {
            p.eq = games::sound(games::known(exe).map_or(2, |k| k.1));
        }
        self.s.desk.put(scene);
        self.s.desk.add(When::App(exe.into()), free, true);
        // Before what holds for a whole evening.
        self.s.desk.rules.rotate_right(1);
        if !self.s.control.known_games.iter().any(|g| g == exe) {
            self.s.control.known_games.push(exe.into());
        }
        self.dirty();
        self.sync();
        Ok(format!("{name} is set up"))
    }

    /// Change the scene of a game, at once if it is the one in use.
    fn edit_game(&mut self, i: i32, f: impl FnOnce(&State, &mut DeskScene)) {
        let Some(exe) = self.s.control.known_games.get(i as usize).cloned() else { return };
        let Some((id, name)) = self.game_rule(&exe).map(|r| (r.id, r.scene.clone())) else { return };
        let Some(mut scene) = self.s.desk.scenes.iter().find(|s| s.name == name).cloned() else { return };
        f(self, &mut scene);
        self.s.desk.put(scene.clone());
        if self.s.desk.active == Some(id) {
            self.apply(&scene);
        }
        self.dirty();
        self.sync();
    }

    fn next_sound(&mut self, i: i32) {
        self.edit_game(i, |s, scene| {
            let all = s.presets();
            if let Some(p) = &mut scene.sound {
                let at = all.iter().position(|e| e.preset == p.eq.preset).map_or(0, |i| (i + 1) % all.len());
                p.eq = all[at].clone();
                scene.profile = None;
            }
        });
    }

    fn game_dpi(&mut self, i: i32, by: i32) {
        self.edit_game(i, |s, scene| {
            for (id, r) in s.mice() {
                let (now, hz) = scene.mice.get(id).copied().unwrap_or((r.dpi, r.hz));
                let to = i32::from(now) + by * 100;
                if let Some(d) = r.steps.iter().min_by_key(|d| (i32::from(**d) - to).abs()) {
                    scene.mice.insert(id.clone(), (*d, hz));
                }
            }
        });
    }

    fn forget_game(&mut self, i: i32) {
        let Some(exe) = self.s.control.known_games.get(i as usize).cloned() else { return };
        match self.game_rule(&exe).map(|r| (r.id, r.scene.clone())) {
            Some((id, scene)) => {
                self.s.desk.rules.retain(|r| r.id != id);
                // The scene made for it goes along, unless something else uses it too.
                if scene.starts_with(&games::name(&exe)) && self.s.desk.rules.iter().all(|r| r.scene != scene) {
                    self.s.desk.remove(&scene);
                }
            }
            None => {
                self.s.control.known_games.remove(i as usize);
            }
        }
        self.dirty();
        self.sync();
    }

    // ---------- Fix my sound ----------

    fn examine(&mut self) {
        if std::mem::replace(&mut self.control.checking, true) {
            return;
        }
        let equalizer = self.apo_error.as_ref().map(ToString::to_string);
        let routes = self.s.control.routes.clone();
        self.sync_tools();
        thread::spawn(move || {
            let found = doctor::judge(&doctor::look(equalizer, &routes));
            post(move |s| {
                s.control.checking = false;
                s.control.findings = found;
                s.sync_tools();
            });
        });
    }

    fn fix(&mut self, only: Option<usize>) {
        let all: Vec<String> = self.control.findings.iter().enumerate().filter(|(i, _)| only.is_none_or(|o| o == *i))
            .filter_map(|(_, f)| Some(f.fix.as_ref()?.1.clone()))
            .filter(|c| only.is_some() || doctor::simple(c)).collect();
        let mut failed = None;
        for c in &all {
            match self.command(c) {
                Err(e) => failed = Some(e),
                Ok(_) => {}
            }
        }
        if let Some(e) = failed {
            self.say(e);
        } else if only.is_none() {
            self.say(if all.is_empty() { "There is nothing to repair by itself." } else { "Repaired. Try it now." });
        }
        // A device needs a moment to change.
        Timer::single_shot(Duration::from_millis(900), || {
            with(State::examine);
        });
    }

    // ---------- The window ----------

    fn opened(&mut self, tab: i32) {
        if tab == 2
            && let Some(w) = self.windows.clone()
        {
            merge(&mut self.s.control.outputs, &w.outputs, w.output.as_ref());
            merge(&mut self.s.control.inputs, &w.inputs, w.input.as_ref());
        }
        if tab == 4 {
            self.examine();
        }
        self.sync_tools();
    }

    pub(super) fn sync_tools(&self) {
        let clashes = (0..self.s.control.shortcuts.len()).filter(|i| self.clash(*i).is_some_and(|c| c.1)).count();
        Tools::get(&self.ui).set_clashes(clashes as i32);
        if self.ui().get_sheet() != "tools" {
            return;
        }
        let (ui, c, r) = (Tools::get(&self.ui), &self.s.control, &self.control);
        let all = if ui.get_tab() < 2 { self.catalogue(true) } else { vec![] };
        if ui.get_tab() == 0 {
            self.sync_quick(&all);
        }
        ui.set_paused(c.paused);
        let summary = |s: &Shortcut| {
            let part = |name: &str, steps: &[String]| match steps {
                [] => None,
                [one] => Some(format!("{name}: {}", self.step_name(one, &all))),
                more => Some(format!("{name}: {} steps", more.len())),
            };
            [part("Tap", &s.tap), part("Double tap", &s.double), part("Hold", &s.hold)].into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
        };
        let mut rows: Vec<ShortcutRow> = c.shortcuts.iter().enumerate().map(|(i, s)| ShortcutRow {
            trigger: self.trigger_name(s).into(),
            about: summary(s).into(),
            app: [s.layer.then(|| "Second layer".to_string()), (!s.app.is_empty()).then(|| format!("Only in {}", games::name(&s.app)))]
                .into_iter().flatten().collect::<Vec<_>>().join("  ·  ").into(),
            warning: self.clash(i).map(|c| c.0).unwrap_or_default().into(),
            own: true,
            slot: false,
        }).collect();
        let old = |trigger: String, about: String| ShortcutRow { slot: about.starts_with("Keyboard"), trigger: trigger.into(), about: about.into(), own: false, ..ShortcutRow::default() };
        for (slot, k) in &self.s.hotkeys {
            rows.push(old(keys::label(*k).unwrap_or_default(), format!("Keyboard slot {slot}")));
        }
        for (id, map) in self.s.button_maps.iter().filter(|m| m.0 != keys::KEYBOARD) {
            for b in map.iter().filter(|b| *b.1 != 0).map(|b| *b.0) {
                let s = Shortcut { button: Some((id.clone(), b)), ..Shortcut::default() };
                rows.push(old(self.trigger_name(&s), "Button mapping, set in the picture of the device".into()));
            }
        }
        put(&r.shortcut_rows, rows);

        let edited = r.edit.and_then(|i| c.shortcuts.get(i));
        ui.set_editing(edited.is_some());
        if let Some(s) = edited {
            ui.set_trigger(self.trigger_name(s).into());
            ui.set_app(if s.app.is_empty() { "Everywhere".into() } else { games::name(&s.app).into() });
            let (warning, free) = r.edit.and_then(|i| self.clash(i)).unwrap_or_default();
            ui.set_warning(warning.into());
            ui.set_can_free(free);
            let counts = [s.tap.len() as i32, s.double.len() as i32, s.hold.len() as i32];
            ui.set_counts(ModelRc::from(counts.as_slice()));
            let steps = [&s.tap, &s.double, &s.hold][ui.get_slot().clamp(0, 2) as usize];
            put(&r.step_rows, steps.iter().map(|x| StepRow { text: self.step_name(x, &all).into(), about: "".into() }));
        }
        self.sync_macros();
        ui.set_layered(edited.is_some_and(|s| s.layer));
        ui.set_recording(match r.record {
            None if ui.get_recording() == 4 => 4,
            None => 0,
            Some((Record::Trigger, _)) => 1,
            Some((Record::Step, _)) => 2,
            Some((Record::Panel, _)) => 3,
        });
        ui.set_panel_key(c.panel_key.and_then(keys::label).unwrap_or_else(|| "Off".into()).into());
        ui.set_panel_failed(c.panel_key.is_some_and(|k| r.failed.contains(&k)));
        ui.set_macros(c.macros_in_games);

        ui.set_rank(c.rank);
        if let Some(w) = &self.windows {
            let asleep = self.asleep();
            for (rows, list, now, used) in [(&r.output_rows, &c.outputs, &w.outputs, &w.output), (&r.input_rows, &c.inputs, &w.inputs, &w.input)] {
                put(rows, list.iter().map(|d| DeviceRow {
                    name: d.name.as_str().into(),
                    note: if used.as_ref() == Some(&d.id) { "In use" } else if asleep.contains(&d.id) { "Switched off" } else if now.iter().any(|n| n.id == d.id) { "" } else { "Not connected" }.into(),
                    skip: d.skip,
                }));
            }
        }

        put(&r.game_rows, c.known_games.iter().map(|g| {
            let scene = self.game_rule(g).and_then(|r| self.s.desk.scenes.iter().find(|s| s.name == r.scene));
            GameRow {
                name: games::name(g).into(),
                ready: scene.is_some(),
                sound: scene.and_then(|s| s.sound.as_ref()).map(|p| p.eq.preset.as_str()).unwrap_or_default().into(),
                dpi: scene.and_then(|s| s.mice.values().next()).map_or(0, |m| m.0.into()),
                keys: if self.trigger_board() { PLANS[self.game_plan(g) as usize] } else { "" }.into(),
            }
        }));
        ui.set_offer(c.offer_games);

        put(&r.finding_rows, r.findings.iter().map(|f| FindingRow {
            text: f.text.as_str().into(),
            good: f.good,
            fix: f.fix.as_ref().map(|x| x.0).unwrap_or_default().into(),
        }));
        ui.set_checking(r.checking);
        ui.set_broken(r.findings.iter().any(|f| f.fix.as_ref().is_some_and(|x| doctor::simple(&x.1))));
    }

    // ---------- Everyday buttons ----------

    /// What a button says about itself, whether it is lit, and its picture.
    fn tile(&self, command: &str, all: &[Item]) -> TileRow {
        let w = self.windows.as_ref();
        let muted = |id: Option<&String>| id.and_then(|id| Volume::open(id).and_then(|v| v.read()).ok()).is_some_and(|v| v.1);
        let switch = |title: &str, on: bool, icon: &str| (title.to_string(), if on { "On" } else { "Off" }.to_string(), on, icon.to_string());
        let mute = |title: &str, on: bool, icon: &str| (title.to_string(), if on { "Muted" } else { "On" }.to_string(), on, icon.to_string());
        let (title, state, on, icon) = match command {
            "mute" => mute("Microphone", muted(w.and_then(|w| w.input.as_ref())), "microphone"),
            "speakers" => mute("Sound", muted(w.and_then(|w| w.output.as_ref())), "volume"),
            "equalizer" => switch("Equalizer", self.eq().on, "equalizer"),
            "voice" => switch("Voice changer", self.voice_on, "voice"),
            "desk" => switch("Desk", !self.s.desk.off, "rgb"),
            "music-lights" => switch("Music lights", self.s.desk.music_light && !self.s.desk.off, "rgb"),
            "autopilot" => switch("Autopilot", self.s.desk.autopilot, "skip"),
            "pause-shortcuts" => switch("Shortcuts", !self.s.control.paused, "keyboard"),
            _ => {
                let known = all.iter().find(|i| i.command == command);
                let icon = match command.split(' ').next().unwrap_or_default() {
                    "play" | "sound" | "stop-music" => "play",
                    "next" | "previous" | "next-scene" => "skip",
                    "sleep" => "moon",
                    "brightness" => "screen",
                    "volume" | "front" | "game" | "chat" | "music" | "app" | "front-mute" | "app-mute" => "volume",
                    "stop-sounds" => "sounds",
                    "next-output" | "output" => "speakers",
                    "next-input" | "input" => "microphone",
                    "bass" | "treble" | "preset" => "equalizer",
                    "dpi" => "mouse",
                    "scene" | "profile" => "profile",
                    _ => "",
                };
                let state = if command == "next-output" { w.and_then(|w| w.listening()).map(Device::label) } else { known.map(|i| i.about.clone()) };
                (self.step_name(command, all), state.unwrap_or_default(), false, icon.into())
            }
        };
        TileRow { title: title.into(), state: state.into(), on, icon: icon.into() }
    }

    fn sync_quick(&self, all: &[Item]) {
        put(&self.control.tile_rows, self.s.control.tiles.iter().map(|t| self.tile(t, all)));
        self.sync_bar();
    }

    /// Volume, microphone and the balance, on the first page of Control and above the devices.
    fn sync_bar(&self) {
        let (ui, w) = (Tools::get(&self.ui), self.windows.as_ref());
        let level = |id: Option<&String>| id.and_then(|id| Volume::open(id).and_then(|v| v.read()).ok()).map_or((-1., false), |v| (v.0 as f32, v.1));
        let (out, mic) = (level(w.and_then(|w| w.output.as_ref())), level(w.and_then(|w| w.input.as_ref())));
        ui.set_volume(out.0);
        ui.set_quiet(out.1);
        ui.set_microphone(mic.0);
        ui.set_muted(mic.1);
        ui.set_balance(levels::balance(&self.s.control) as f32);
    }

    pub(super) fn quick_tick(&mut self) {
        let ui = self.ui();
        let devices = ui.get_sheet() == "peripherals";
        let looking = self.ui.window().is_visible() && (devices || ui.get_sheet() == "tools" && Tools::get(&self.ui).get_tab() == 0);
        if !looking {
            self.control.quick_look = None;
        } else if self.control.quick_look.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.control.quick_look = Some(Instant::now());
            if devices { self.sync_bar() } else { self.sync_tools() }
        }
    }

    fn add_tile(&mut self, i: usize) {
        let Some(c) = self.control.picks.get(i).map(|p| p.command.clone()) else { return };
        let tiles = &mut self.s.control.tiles;
        if c == "talk" || c == "hush" || c == "layer" {
            return self.say("This needs a key or a mouse button to hold. Make a shortcut for it.");
        }
        if tiles.contains(&c) {
            return self.say("This button is there already.");
        }
        if tiles.len() >= 12 {
            return self.say("Twelve buttons are the most. Remove one first.");
        }
        tiles.push(c);
        self.dirty();
        self.sync_tools();
    }

    /// A shortcut that only needs its key.
    fn add_idea(&mut self, i: usize) {
        let Some((_, tap, double, hold)) = command::IDEAS.get(i) else { return };
        let before = self.s.control.shortcuts.len();
        self.new_shortcut(String::new());
        if let Some(s) = self.s.control.shortcuts.get_mut(before) {
            let own = |steps: &[&str]| steps.iter().map(|s| s.to_string()).collect();
            (s.tap, s.double, s.hold) = (own(tap), own(double), own(hold));
            self.changed();
            self.start_record(Record::Trigger);
        }
    }

    fn copy_shortcut(&mut self, i: usize) {
        let Some(from) = self.s.control.shortcuts.get(i).cloned() else { return };
        let before = self.s.control.shortcuts.len();
        self.new_shortcut(from.app.clone());
        if let Some(s) = self.s.control.shortcuts.get_mut(before) {
            // Its key is still to be chosen.
            *s = Shortcut { id: s.id, chord: None, button: None, ..from };
            self.changed();
        }
    }

    fn move_device(&mut self, input: bool, i: i32, skip: bool) {
        let c = &mut self.s.control;
        let list = if input { &mut c.inputs } else { &mut c.outputs };
        let i = i as usize;
        if i >= list.len() {
            return;
        }
        if skip {
            list[i].skip = !list[i].skip;
        } else if i > 0 {
            list.swap(i, i - 1);
        }
        if self.s.control.rank {
            self.choose_best();
        }
        self.dirty();
        self.sync_tools();
    }

    pub(super) fn connect_tools(&self) {
        let (ui, r) = (Tools::get(&self.ui), &self.control);
        ui.set_shortcuts(ModelRc::from(r.shortcut_rows.clone()));
        ui.set_tiles(ModelRc::from(r.tile_rows.clone()));
        let ideas = command::IDEAS.map(|i| slint::SharedString::from(i.0));
        ui.set_ideas(ModelRc::from(ideas.as_slice()));
        ui.set_steps(ModelRc::from(r.step_rows.clone()));
        ui.set_picks(ModelRc::from(r.pick_rows.clone()));
        ui.set_outputs(ModelRc::from(r.output_rows.clone()));
        ui.set_inputs(ModelRc::from(r.input_rows.clone()));
        ui.set_games(ModelRc::from(r.game_rows.clone()));
        ui.set_findings(ModelRc::from(r.finding_rows.clone()));
        macro_rules! on {
            ($name:ident($($arg:ident),*) => |$s:ident| $body:expr) => {
                ui.$name(move |$($arg),*| {
                    with(|$s| { $body; });
                });
            };
        }
        on!(on_opened(tab) => |s| s.opened(tab));
        on!(on_use_tile(i) => |s| if let Some(c) = s.s.control.tiles.get(i as usize).cloned() { s.run(&c); s.sync_tools() });
        on!(on_remove_tile(i) => |s| if (i as usize) < s.s.control.tiles.len() { s.s.control.tiles.remove(i as usize); s.dirty(); s.sync_tools() });
        on!(on_add_tile(i) => |s| s.add_tile(i as usize));
        on!(on_usual_tiles() => |s| { s.s.control.tiles = Control::default().tiles; s.dirty(); s.sync_tools() });
        on!(on_turn(what, v) => |s| {
            let id = s.windows.as_ref().and_then(|w| if what == "mic" { w.input.clone() } else { w.output.clone() });
            if let Err(e) = s.turn(id, &format!("{}", v.round())) { s.say(e) }
            s.sync_bar()
        });
        on!(on_run(what) => |s| { s.run(&what); s.sync_bar() });
        on!(on_lean(v) => |s| { s.set_balance(v.round() as i32); s.sync_bar(); s.sync_mixer() });
        on!(on_add_idea(i) => |s| s.add_idea(i as usize));
        on!(on_copy(i) => |s| s.copy_shortcut(i as usize));
        on!(on_pause(v) => |s| { s.s.control.paused = v; s.changed() });
        on!(on_open_panel() => |s| s.toggle_panel());
        on!(on_new_shortcut() => |s| s.new_shortcut(String::new()));
        on!(on_edit(i) => |s| s.edit_shortcut(i as usize));
        on!(on_remove(i) => |s| if (i as usize) < s.s.control.shortcuts.len() { s.s.control.shortcuts.remove(i as usize); s.changed() });
        on!(on_done() => |s| s.done_editing());
        on!(on_only_here() => |s| s.only_here());
        on!(on_record(what) => |s| if s.control.record.is_some() { s.stop_record() } else {
            s.start_record([Record::Trigger, Record::Step, Record::Panel][(what - 1).clamp(0, 2) as usize])
        });
        on!(on_no_panel_key() => |s| { s.s.control.panel_key = None; s.changed() });
        on!(on_next_app() => |s| {
            let all = s.s.control.known_games.clone();
            if all.is_empty() { s.say("Games appear here once you have played them for a moment.") }
            if let Some(x) = s.control.edit.and_then(|i| s.s.control.shortcuts.get_mut(i)) {
                let at = all.iter().position(|g| *g == x.app).map_or(0, |i| i + 1);
                x.app = all.get(at).cloned().unwrap_or_default();
            }
            s.changed()
        });
        on!(on_switch_layer() => |s| {
            if let Some(x) = s.control.edit.and_then(|i| s.s.control.shortcuts.get_mut(i)) { x.layer = !x.layer }
            s.changed()
        });
        on!(on_choose_slot(i) => |s| { Tools::get(&s.ui).set_slot(i); s.sync_tools() });
        on!(on_search(text) => |s| s.offer_steps(&text));
        on!(on_pick(i) => |s| if let Some(c) = s.control.picks.get(i as usize).map(|p| p.command.clone()) { s.add_step(c) });
        on!(on_add_text(text) => |s| if !text.trim().is_empty() { s.add_step(format!("type {text}")) });
        on!(on_add_wait() => |s| s.add_step("wait 200".into()));
        on!(on_add_program() => |_s| State::pick("Open with this shortcut", None, ("Programs and shortcuts", "exe"), |s, p| s.add_step(format!("open {}", p.display()))));
        on!(on_remove_step(i) => |s| {
            let slot = Tools::get(&s.ui).get_slot();
            if let Some(x) = s.control.edit.and_then(|i| s.s.control.shortcuts.get_mut(i)) {
                let steps = steps_of(x, slot);
                if (i as usize) < steps.len() { steps.remove(i as usize); }
            }
            s.changed()
        });
        on!(on_set_macros(v) => |s| { s.s.control.macros_in_games = v; s.dirty(); s.sync_tools() });
        on!(on_set_rank(v) => |s| {
            s.s.control.rank = v;
            if v { s.rank_devices(); s.choose_best() }
            s.dirty();
            s.sync_tools()
        });
        on!(on_first(input, i) => |s| s.move_device(input, i, false));
        on!(on_skip(input, i) => |s| s.move_device(input, i, true));
        on!(on_setup_game(i) => |s| if let Some(g) = s.s.control.known_games.get(i as usize).cloned() { let _ = s.setup_game(&g).map(|t| s.say(t)); });
        on!(on_next_sound(i) => |s| s.next_sound(i));
        on!(on_game_dpi(i, by) => |s| s.game_dpi(i, by));
        on!(on_game_keys(i) => |s| s.next_game_keys(i as usize));
        on!(on_game_shortcut(i) => |s| if let Some(g) = s.s.control.known_games.get(i as usize).cloned() { s.new_shortcut(g) });
        on!(on_forget_game(i) => |s| s.forget_game(i));
        on!(on_set_offer(v) => |s| { s.s.control.offer_games = v; s.dirty(); s.sync_tools() });
        on!(on_examine() => |s| s.examine());
        on!(on_fix(i) => |s| s.fix(usize::try_from(i).ok()));
        on!(on_restart_sound() => |s| s.run("restart-sound"));
    }
}

/// A shortcut that switches all of them on again works even while they are off.
fn resumes(s: &Shortcut) -> bool {
    [&s.tap, &s.double, &s.hold].into_iter().flatten().any(|c| c == "pause-shortcuts")
}

/// Turn every screen that lets itself be set, in percent of what it can do.
fn brighten(by: i32) -> String {
    use openperipherals::hardware::display;
    let mut level = None;
    for d in display::list() {
        let Ok(rows) = display::controls(&d.id, None) else { continue };
        let Some(c) = rows.iter().find(|c| c.key == 16 && c.high > c.low) else { continue };
        let to = (c.value + by * (c.high - c.low) / 100).clamp(c.low, c.high);
        if display::controls(&d.id, Some((16, to))).is_ok() {
            level = Some((to - c.low) * 100 / (c.high - c.low));
        }
    }
    level.map_or("No screen lets its brightness be set. Switch on DDC/CI in its menu.".into(), |l| format!("Screen brightness {l}%"))
}

enum Typed {
    Keys(Chord),
    Text(String),
    Wait(u64),
    Command(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> Device {
        Device { id: id.into(), name: name.into(), maker: String::new(), kind: Kind::Speakers, equalizer: false }
    }

    #[test]
    fn the_best_connected_device_wins() {
        let mut r = vec![];
        merge(&mut r, &[device("a", "Headset"), device("b", "Speakers"), device("c", "CABLE Input")], Some(&"a".into()));
        assert_eq!(r.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["a", "b"], "a cable is never chosen");
        let there = |ids: &[&str]| ids.iter().map(|i| i.to_string()).collect::<BTreeSet<_>>();
        assert_eq!(best(&r, &there(&["a", "b"])), Some("a"));
        assert_eq!(best(&r, &there(&["b"])), Some("b"));
        r[0].skip = true;
        assert_eq!(best(&r, &there(&["a", "b"])), Some("b"));
        assert_eq!(best(&r, &there(&["x"])), None);
        // The headset in another socket keeps its place and what was chosen for it.
        merge(&mut r, &[device("a2", "Headset"), device("b", "Speakers")], None);
        assert_eq!((r.len(), r[0].id.as_str(), r[0].skip), (2, "a2", true));
        let mut r = vec![];
        merge(&mut r, &[device("a", "Headset"), device("b", "Speakers")], Some(&"b".into()));
        assert_eq!(best(&r, &there(&["a", "b"])), Some("b"), "nothing changes when the order is first used");
    }

    #[test]
    fn a_game_has_its_own_buttons() {
        let key = Chord { key: 0x70, modifiers: 0 };
        let s = |app: &str, step: &str| Shortcut { chord: Some(key), app: app.into(), tap: vec![step.into()], ..Shortcut::default() };
        let mut all = vec![s("", "mute"), s("dota2.exe", "play")];
        let step = |all: &[Shortcut], front: &str| choose(all, &Source::Keys(key), front, false).map(|s| s.tap[0].clone());
        let mut two = vec![s("", "mute"), Shortcut { layer: true, ..s("", "next") }];
        let layered = |all: &[Shortcut]| choose(all, &Source::Keys(key), "", true).map(|s| s.tap[0].clone());
        assert_eq!((step(&two, "").as_deref(), layered(&two).as_deref()), (Some("mute"), Some("next")));
        two.pop();
        assert_eq!(layered(&two).as_deref(), Some("mute"), "what the layer does not change stays");
        assert_eq!(step(&all, "dota2.exe").as_deref(), Some("play"));
        assert_eq!(step(&all, "chrome.exe").as_deref(), Some("mute"));
        all.remove(0);
        assert_eq!(step(&all, "chrome.exe"), None);
        assert_eq!(choose(&all, &Source::Button("m".into(), 4), "dota2.exe", false), None);
        all[0].tap.clear();
        assert_eq!(step(&all, "dota2.exe"), None, "one without steps does nothing");
    }
}
