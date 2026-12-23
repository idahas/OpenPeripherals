//! What someone's hands do beyond single presses: DPI steps, DPI shift, a second layer of buttons,
//! macros, and what is written into the mouse itself.
use super::{State, engine, post, put, shortcuts::keys, with};
use crate::{Gear, MacroRow, Tools};
use openperipherals::{
    hid::{gear::{Command, HEADSET}, onboard::{self, Bind, Wish}},
    hook,
    model::{Macro, MouseSetup},
    sound,
};
use slint::{Global, ModelRc, VecModel};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}},
    thread,
};

/// The second set of buttons of the same mouse, in the settings.
const LAYER: &str = "#2";
const MODES: [&str; 3] = ["Once", "While held", "On and off"];

#[derive(Default)]
pub(super) struct Runtime {
    /// The button of the second layer is held.
    pub(super) layer: bool,
    /// The DPI to go back to when DPI shift ends.
    aiming: Option<Vec<(String, u16)>>,
    /// The microphone was muted already when push to mute began.
    was_muted: bool,
    playing: HashMap<String, Arc<AtomicBool>>,
    recording: Option<Arc<AtomicBool>>,
    rows: Rc<VecModel<MacroRow>>,
}

pub(super) fn second(id: &str) -> String {
    format!("{id}{LAYER}")
}

impl State {
    /// Something that lasts as long as its button is held.
    pub(super) fn lasts(&self, step: &str) -> bool {
        matches!(step, "talk" | "hush" | "aim" | "layer")
            || step.strip_prefix("macro ").is_some_and(|n| self.s.control.macros.iter().any(|m| m.name == n && m.mode == 1))
    }

    pub(super) fn hold(&mut self, step: &str, on: bool) {
        match step {
            "talk" | "hush" => {
                let input = self.windows.as_ref().and_then(|w| w.input.clone());
                let heard = match step {
                    "talk" => on,
                    _ if on => {
                        // Muted before: it stays so afterwards.
                        self.hands.was_muted = input.as_deref().and_then(sound::muted).unwrap_or_default();
                        false
                    }
                    _ => !std::mem::take(&mut self.hands.was_muted),
                };
                if let Err(e) = self.mute_device(input, Some(!heard)) {
                    self.say(e);
                }
                self.told_mute(match (step, heard) {
                    ("talk", true) => "Talking…",
                    (_, true) => "Microphone on",
                    _ => "Microphone muted",
                });
            }
            "aim" if on && self.hands.aiming.is_none() => {
                let all: Vec<_> = self.mice().map(|(id, r)| (id.clone(), r.dpi, r.hz, self.aim_of(id, r.dpi, &r.steps))).collect();
                self.hands.aiming = Some(all.iter().map(|m| (m.0.clone(), m.1)).collect());
                for (id, _, hz, aim) in all {
                    self.set_mouse(&id, aim, hz);
                }
            }
            "aim" if !on => {
                for (id, dpi) in self.hands.aiming.take().unwrap_or_default() {
                    if let Some(d) = self.gear.devices.get(&id) {
                        // Even if it has not said yet that it is slower.
                        d.worker.send(Command::Dpi(dpi));
                    }
                }
            }
            "layer" if self.hands.layer != on => {
                self.hands.layer = on;
                Gear::get(&self.ui).set_layered(on);
                self.register();
            }
            _ => {
                if let Some(name) = step.strip_prefix("macro ") {
                    let runs = self.hands.playing.contains_key(name);
                    if on && !runs {
                        self.play_macro(name, true);
                    } else if !on && let Some(stop) = self.hands.playing.remove(name) {
                        stop.store(true, Relaxed);
                    }
                }
            }
        }
    }

    /// Slow is on: the change is not worth a message.
    pub(super) fn aiming(&self) -> bool {
        self.hands.aiming.is_some()
    }

    /// Pressed instead of held: from one press to the next.
    pub(super) fn switch_held(&mut self, step: &str) -> String {
        let on = if step == "aim" { self.hands.aiming.is_none() } else { !self.hands.layer };
        self.hold(step, on);
        let what = if step == "aim" { "DPI shift" } else { "Second layer" };
        format!("{what} {}", if on { "on" } else { "off" })
    }

    /// The chosen DPI for DPI shift, or half of what it is now.
    fn aim_of(&self, id: &str, dpi: u16, steps: &[u16]) -> u16 {
        let want = self.s.mice.get(id).and_then(|m| m.aim).unwrap_or(dpi / 2);
        steps.iter().copied().min_by_key(|s| s.abs_diff(want)).unwrap_or(dpi)
    }

    /// To the next of the user's steps, or the one before.
    pub(super) fn next_step(&mut self, back: bool) -> Result<String, String> {
        let mut found = false;
        let all: Vec<_> = self.mice().map(|(id, r)| (id.clone(), r.dpi, r.hz)).collect();
        for (id, dpi, hz) in all {
            let Some(stages) = self.s.mice.get(&id).map(|m| m.stages.clone()).filter(|s| !s.is_empty()) else { continue };
            found = true;
            let n = stages.len();
            let at = stages.iter().position(|s| *s == dpi).map_or(0, |i| if back { i + n - 1 } else { i + 1 } % n);
            self.set_mouse(&id, stages[at], hz);
        }
        // The mouse says itself when it has changed.
        found.then(String::new).ok_or("Choose DPI steps on the page of your mouse first.".into())
    }

    // ---------- The mouse ----------

    /// What a button does that the mouse could do by itself, without this app.
    fn own_bind(&self, id: &str, b: u8) -> Option<Bind> {
        let key = |key: u16, modifiers: u32| {
            let (code, media) = onboard::hid(key)?;
            Some(if media { Bind::Media(code) } else { Bind::Key { modifiers: onboard::hid_modifiers(modifiers), code: code as u8 } })
        };
        let media = |step: &str| match step {
            "play" => key(0xb3, 0),
            "next" => key(0xb0, 0),
            "previous" => key(0xb1, 0),
            "stop-music" => key(0xb2, 0),
            _ if step.starts_with("volume +") => key(0xaf, 0),
            _ if step.starts_with("volume -") => key(0xae, 0),
            _ => step.strip_prefix("keys ").and_then(keys::parse).and_then(|c| key(c.key, c.modifiers)),
        };
        let mut own = self.s.control.shortcuts.iter().filter(|s| s.app.is_empty() && !s.layer && s.button.as_ref().is_some_and(|(i, n)| i == id && *n == b));
        if let Some(s) = own.next() {
            return if let ([one], [], []) = (&s.tap[..], &s.double[..], &s.hold[..]) { media(one) } else { None };
        }
        match self.s.button_maps.get(id).and_then(|m| m.get(&b)).copied().unwrap_or(0) {
            3 => key(0x7c, 0),
            4 => media("play"),
            5 => key(0xad, 0),
            6 => media("volume -"),
            7 => media("volume +"),
            8 => media("previous"),
            9 => media("next"),
            keys::CUSTOM => self.s.custom_keys.get(id).and_then(|m| m.get(&b)).and_then(|c| key(c.key, c.modifiers)),
            0 if self.s.mice.get(id).is_some_and(|m| m.silent.contains(&b)) => Some(Bind::Nothing),
            _ => None,
        }
    }

    /// The mouse does this by itself since it was saved in it.
    pub(super) fn does_itself(&self, id: &str, b: u8) -> bool {
        let stored = self.s.mice.get(id).and_then(|m| m.stored.get(&b));
        stored.is_some() && self.own_bind(id, b).map(|x| format!("{x:?}")).as_ref() == stored
    }

    pub(super) fn silent(&self, id: &str) -> Vec<u8> {
        self.s.mice.get(id).map(|m| m.silent.iter().copied().filter(|b| !self.does_itself(id, *b)).collect()).unwrap_or_default()
    }

    fn save_to_mouse(&mut self, id: &str) {
        let Some(r) = self.gear.devices.get(id).map(|d| &d.reading).filter(|r| r.memory) else { return };
        let (dpi, hz, count, steps) = (r.dpi, r.hz, r.count, r.steps.clone());
        let mut stages = self.s.mice.get(id).map(|m| m.stages.clone()).unwrap_or_default();
        if stages.is_empty() {
            stages.push(dpi);
        }
        let first = stages.iter().position(|s| *s == dpi).unwrap_or(0);
        let slow = self.aim_of(id, dpi, &steps);
        let aim = stages.iter().position(|s| *s == slow).or_else(|| (stages.len() < onboard::STAGES).then(|| {
            stages.push(slow);
            stages.len() - 1
        }));
        let buttons: Vec<_> = (3..=count).filter_map(|b| Some((b, self.own_bind(id, b)?))).collect();
        let setup = self.s.mice.entry(id.into()).or_default();
        setup.stored = buttons.iter().map(|(b, x)| (*b, format!("{x:?}"))).collect();
        let wish = Wish { stages, first, aim: aim.unwrap_or(first), hz, buttons };
        self.gear.devices[id].worker.send(Command::Store(wish));
        self.dirty();
    }

    pub(super) fn on_stored(&mut self, id: &str, old: Option<Vec<u8>>) {
        let setup = self.s.mice.entry(id.into()).or_default();
        let note = match old {
            // Only the first is how the mouse was before this app.
            Some(old) => {
                if setup.backup.is_empty() {
                    setup.backup = onboard::to_text(&old);
                }
                "Saved in the mouse. It works like this on any PC."
            }
            None => {
                setup.backup.clear();
                setup.stored.clear();
                "The mouse has its old profile back."
            }
        };
        self.say(note);
        self.dirty();
        self.listen_again();
        self.sync_mouse();
    }

    fn change_mouse(&mut self, f: impl FnOnce(&mut MouseSetup, u16)) {
        let id = self.ui.get_selected_id().to_string();
        let Some(dpi) = self.gear.devices.get(&id).filter(|_| id != HEADSET).map(|d| d.reading.dpi) else { return };
        f(self.s.mice.entry(id).or_default(), dpi);
        self.dirty();
        self.listen_again();
        self.sync_mouse();
    }

    /// What the page of the mouse shows from the settings.
    pub(super) fn sync_mouse(&self) {
        let (id, ui) = (self.ui.get_selected_id(), Gear::get(&self.ui));
        let Some(r) = self.gear.devices.get(id.as_str()).map(|d| &d.reading) else { return };
        let setup = self.s.mice.get(id.as_str()).cloned().unwrap_or_default();
        let stages: Vec<i32> = setup.stages.iter().map(|s| (*s).into()).collect();
        ui.set_stages(ModelRc::from(stages.as_slice()));
        ui.set_aim(self.aim_of(&id, r.dpi, &r.steps).into());
        ui.set_y(r.y.map_or(0, Into::into));
        ui.set_lift(r.lift.map_or(-1, Into::into));
        ui.set_memory(r.memory);
        ui.set_firmware(r.firmware.as_str().into());
        ui.set_backed(!setup.backup.is_empty());
        let silent: Vec<bool> = (0..=16).map(|b| setup.silent.contains(&b)).collect();
        ui.set_silent(ModelRc::from(silent.as_slice()));
    }

    // ---------- Macros ----------

    pub(super) fn play_macro(&mut self, name: &str, again: bool) {
        let Some(m) = self.s.control.macros.iter().find(|m| m.name == name).cloned() else {
            return self.say(format!("There is no macro “{name}”."));
        };
        if self.in_game() && !self.s.control.macros_in_games {
            return self.pop("Several keys at once are off in games", false);
        }
        if engine::demo() || self.leaving || self.hands.playing.contains_key(name) {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.hands.playing.insert(name.into(), stop.clone());
        thread::spawn(move || {
            hook::play(&m.strokes, again, &stop);
            post(move |s| {
                // Another run may have begun meanwhile.
                if s.hands.playing.get(&m.name).is_some_and(|p| Arc::ptr_eq(p, &stop)) {
                    s.hands.playing.remove(&m.name);
                }
            });
        });
    }

    /// One press.
    pub(super) fn run_macro(&mut self, name: &str) {
        if let Some(stop) = self.hands.playing.remove(name) {
            return stop.store(true, Relaxed);
        }
        let on = self.s.control.macros.iter().any(|m| m.name == name && m.mode == 2);
        self.play_macro(name, on);
    }

    /// Nothing stays pressed, slow or silent when the app ends.
    pub(super) fn hands_off(&mut self) {
        self.hands.playing.drain().for_each(|(_, stop)| stop.store(true, Relaxed));
        self.hold("aim", false);
        hook::rest(None);
        openperipherals::clicks::want(Default::default());
    }

    pub(super) fn end_macro(&mut self) {
        if let Some(stop) = self.hands.recording.take() {
            stop.store(true, Relaxed);
        }
        self.sync_macros();
    }

    fn record_macro(&mut self, name: String) {
        if self.hands.recording.is_some() {
            return self.end_macro();
        }
        if self.s.control.macros.len() >= 50 {
            return self.say("Fifty macros are the most.");
        }
        let taken = |n: &str| self.s.control.macros.iter().any(|m| m.name == n);
        let name = if name.trim().is_empty() { "Macro".into() } else { name.trim().to_string() };
        let name = std::iter::once(name.clone()).chain((2..).map(|i| format!("{name} {i}"))).find(|n| !taken(n)).unwrap_or(name);
        let stop = Arc::new(AtomicBool::new(false));
        self.hands.recording = Some(stop.clone());
        self.sync_macros();
        thread::spawn(move || {
            let strokes = hook::record(&stop);
            post(move |s| {
                s.hands.recording = None;
                if strokes.is_empty() {
                    s.say("No key was pressed.");
                } else {
                    s.s.control.macros.push(Macro { name, mode: 0, strokes });
                    s.dirty();
                }
                s.sync_macros();
            });
        });
    }

    fn change_macro(&mut self, i: i32, f: impl FnOnce(&mut Macro)) {
        if let Some(m) = self.s.control.macros.get_mut(i as usize) {
            f(m);
            self.dirty();
            self.sync_macros();
        }
    }

    pub(super) fn sync_macros(&self) {
        let ui = Tools::get(&self.ui);
        put(&self.hands.rows, self.s.control.macros.iter().map(|m| {
            let presses = m.strokes.iter().filter(|s| !s.up).count();
            let time: u32 = m.strokes.iter().map(|s| u32::from(s.after)).sum();
            MacroRow {
                name: m.name.as_str().into(),
                about: format!("{presses} {} · {:.1} s", if presses == 1 { "key" } else { "keys" }, time as f32 / 1000.).into(),
                mode: MODES[m.mode.min(2) as usize].into(),
            }
        }));
        if self.hands.recording.is_some() {
            ui.set_recording(4);
        } else if ui.get_recording() == 4 {
            ui.set_recording(0);
        }
        let g = self.s.control.game_mode;
        ui.set_game_mode(g.on);
        ui.set_resting(ModelRc::from(g.keys.as_slice()));
    }

    pub(super) fn connect_hands(&self) {
        let (ui, tools) = (Gear::get(&self.ui), Tools::get(&self.ui));
        tools.set_macro_list(ModelRc::from(self.hands.rows.clone()));
        ui.on_use_stage(|dpi| {
            with(|s| {
                let id = s.ui.get_selected_id();
                if let Some(hz) = s.gear.devices.get(id.as_str()).map(|d| d.reading.hz) {
                    s.set_mouse(&id, dpi as u16, hz);
                }
            });
        });
        ui.on_toggle_stage(|dpi| {
            with(|s| {
                let mut full = false;
                s.change_mouse(|m, _| {
                    let dpi = dpi as u16;
                    if m.stages.contains(&dpi) {
                        m.stages.retain(|d| *d != dpi);
                    } else if m.stages.len() < onboard::STAGES {
                        m.stages.push(dpi);
                        m.stages.sort();
                    } else {
                        full = true;
                    }
                });
                if full {
                    s.say("Five steps are the most. Remove one first.");
                }
            });
        });
        ui.on_set_aim(|dpi| {
            with(|s| s.change_mouse(|m, _| m.aim = Some(dpi.clamp(50, 50000) as u16)));
        });
        ui.on_silence(|b, on| {
            with(|s| {
                s.change_mouse(|m, _| {
                    if on { m.silent.insert(b as u8); } else { m.silent.remove(&(b as u8)); }
                });
            });
        });
        ui.on_set_axes(|x, y| {
            with(|s| if let Some(d) = s.gear.devices.get(s.ui.get_selected_id().as_str()) { d.worker.send(Command::Axes(x as u16, y as u16)) });
        });
        ui.on_set_lift(|n| {
            with(|s| if let Some(d) = s.gear.devices.get(s.ui.get_selected_id().as_str()) { d.worker.send(Command::Lift(n as u8)) });
        });
        ui.on_store(|| {
            with(|s| {
                let id = s.ui.get_selected_id();
                s.save_to_mouse(&id);
            });
        });
        ui.on_restore(|| {
            with(|s| {
                let id = s.ui.get_selected_id();
                let old = s.s.mice.get(id.as_str()).and_then(|m| onboard::from_text(&m.backup));
                match (old, s.gear.devices.get(id.as_str())) {
                    (Some(old), Some(d)) => d.worker.send(Command::Restore(old)),
                    _ => s.say("There is no saved copy of the old profile."),
                }
            });
        });
        tools.on_record_macro(|name| {
            with(|s| s.record_macro(name.into()));
        });
        tools.on_macro_mode(|i| {
            with(|s| s.change_macro(i, |m| m.mode = (m.mode + 1) % 3));
        });
        tools.on_macro_fast(|i| {
            with(|s| s.change_macro(i, |m| m.strokes.iter_mut().skip(1).for_each(|k| k.after = 25)));
        });
        tools.on_remove_macro(|i| {
            with(|s| {
                if (i as usize) < s.s.control.macros.len() {
                    let m = s.s.control.macros.remove(i as usize);
                    if let Some(stop) = s.hands.playing.remove(&m.name) {
                        stop.store(true, Relaxed);
                    }
                    s.dirty();
                    s.sync_macros();
                }
            });
        });
        tools.on_set_game_mode(|on| {
            with(|s| {
                s.s.control.game_mode.on = on;
                s.dirty();
                s.sync_macros();
            });
        });
        tools.on_rest_key(|i| {
            with(|s| {
                if let Some(k) = s.s.control.game_mode.keys.get_mut(i as usize) {
                    *k = !*k;
                }
                s.dirty();
                s.sync_macros();
            });
        });
    }
}
