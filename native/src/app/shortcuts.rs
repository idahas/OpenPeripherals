pub(super) mod keys;
use super::{State, control::{Source, has_buttons}, hands::second, post, with};
/// The first after the keys of one's own.
const NEXT_SCENE: u8 = 11;
/// Three places of the soundboard, and silence.
const SOUNDS: std::ops::RangeInclusive<u8> = 12..=14;
const STOP_SOUNDS: u8 = 15;
/// These two last as long as the button is held.
const AIM: u8 = 16;
const LAYER: u8 = 17;
const NEXT_STEP: u8 = 18;
const LAST: u8 = NEXT_STEP;
/// Two buttons together, in the settings. They are the same for every mouse.
pub(super) const TOGETHER: &str = "mouse+";
use crate::{Gear, mouse};
use keys::{CUSTOM, Hotkeys, KEYBOARD};
use openperipherals::model::Chord;
use openperipherals::{
    discovery, engine,
    hid::gear::{self, Command, Event, HEADSET, Reading, Worker},
    sound::{self, Volume},
};
use slint::{ComponentHandle, Global, ModelRc};
use std::{collections::{BTreeMap, HashMap}, time::{Duration, Instant}};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

pub(super) struct Device {
    pub(super) worker: Worker,
    generation: u64,
    pub(super) reading: Reading,
    /// When it last answered.
    seen: Option<Instant>,
    status: String,
    /// It sleeps, and the reading is the last one before that.
    asleep: bool,
    pub(super) listening: bool,
    requested: bool,
}

/// A mouse sleeps after seconds without a move. It counts as switched off only after this.
const STAY: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(super) struct Manager {
    pub(super) devices: HashMap<String, Device>,
    /// Workers of devices that went away, until they end.
    retired: HashMap<String, std::thread::JoinHandle<()>>,
    generation: u64,
    shown: String,
    /// The devices the window offered last.
    listed: Vec<String>,
    /// The batteries it showed last.
    levels: crate::picker::Levels,
    /// The battery icons last given to the tray.
    tray_batteries: Vec<openperipherals::tray::battery::Battery>,
    drain: openperipherals::drain::Watch,
    drain_look: Option<std::time::Instant>,
    /// The buttons that are pressed. True: of the headset.
    pub(super) down: std::collections::BTreeSet<(bool, u8)>,
    mapping: String,
    pub(super) hotkeys: Hotkeys,
    /// Mapped buttons that are held for something that lasts.
    holding: Vec<(String, u8, &'static str)>,
}

impl Manager {
    /// End every worker at once and give them a moment to hand the buttons back.
    pub(super) fn stop(&mut self) {
        let mut ending: Vec<_> = self.devices.drain().filter_map(|(_, d)| d.worker.retire()).collect();
        ending.extend(self.retired.drain().map(|(_, h)| h));
        gear::finish(ending, std::time::Duration::from_millis(800));
        *self = Manager::default();
    }
}

fn mapped(map: Option<&BTreeMap<u8, u8>>, headset: bool, button: u8) -> u8 {
    map.and_then(|m| m.get(&button))
        .copied()
        .unwrap_or(if headset && button == 1 { 1 } else { 0 })
}

fn enabled(map: Option<&BTreeMap<u8, u8>>, headset: bool) -> bool {
    (1..=if headset { 2 } else { 11 }).any(|b| mapped(map, headset, b) != 0)
}

fn wanted(s: &openperipherals::model::Settings, id: &str) -> bool {
    enabled(s.button_maps.get(id), id == HEADSET)
        || enabled(s.button_maps.get(&second(id)), false)
        || has_buttons(s, id)
        || s.mice.get(id).is_some_and(|m| !m.silent.is_empty())
}

/// Whether the keys on the headset can be reached. One that was just switched on still counts as
/// away here: only after this it gets its place back from the default output.
fn has_keys(key: &str, away: Option<&str>, online: bool) -> bool {
    online && away.unwrap_or(key) == HEADSET
}

fn run_action(action: u8) -> Result<String, String> {
    match action {
        1 | 2 => {}
        _ => return Err("Unknown shortcut".into()),
    }
    // Read the default on every press. The cached picker can be two seconds behind.
    let now = sound::read().ok_or("Windows audio is unavailable.")?;
    let input = if action == 1 {
        now.speaking()
    } else {
        let mut matches = now
            .inputs
            .iter()
            .filter(|d| d.label().to_ascii_lowercase().contains("g733"));
        let first = matches.next();
        if matches.next().is_some() {
            return Err("More than one G733 microphone found.".into());
        }
        first
    }
    .ok_or("Microphone unavailable. No mute change made.")?;
    let volume = Volume::open(&input.id).map_err(|e| e.to_string())?;
    let muted = !volume.read().map_err(|e| e.to_string())?.1;
    volume.mute(muted).map_err(|e| e.to_string())?;
    if volume.read().map_err(|e| e.to_string())?.1 != muted {
        return Err("Windows did not confirm the mute change.".into());
    }
    Ok(format!(
        "{} · {}",
        input.label(),
        if muted { "Muted" } else { "Unmuted" }
    ))
}

// A diagram click revisits a binding or starts on an unused slot. Never replace
// another key just because all six slots are occupied.
fn slot_for(map: &BTreeMap<u8, Chord>, key: u16) -> Option<(u8, bool)> {
    (1..=6)
        .find(|i| map.get(i).is_some_and(|c| c.key == key))
        .map(|i| (i, true))
        .or_else(|| (1..=6).find(|i| !map.contains_key(i)).map(|i| (i, false)))
}

impl State {
    /// The mice that answer: name, DPI and polling rate.
    pub(super) fn mice(&self) -> impl Iterator<Item = (&String, &Reading)> {
        self.gear.devices.iter().filter(|(id, d)| *id != HEADSET && d.reading.dpi > 0).map(|(id, d)| (id, &d.reading))
    }
    pub(super) fn set_mouse(&self, id: &str, dpi: u16, hz: u16) {
        let Some(d) = self.gear.devices.get(id) else { return };
        if d.reading.dpi != dpi && d.reading.steps.contains(&dpi) {
            d.worker.send(Command::Dpi(dpi));
        }
        if d.reading.hz != hz && d.reading.rates.contains(&hz) {
            d.worker.send(Command::Rate(hz));
        }
    }
    pub(super) fn mute_microphone(&mut self) {
        let msg = run_action(1).unwrap_or_else(|e| e);
        self.told_mute(&msg);
        self.say(msg);
    }
    /// Only devices with a shortcut are listened to.
    pub(super) fn listen_again(&mut self) {
        for (id, d) in &mut self.gear.devices {
            d.requested = wanted(&self.s, id);
            d.worker.send(Command::Listen(d.requested));
        }
        self.silence_again();
    }
    /// Buttons whose own action is off.
    fn silence_again(&self) {
        for (id, d) in self.gear.devices.iter().filter(|(id, _)| *id != HEADSET) {
            d.worker.send(Command::Silence(self.silent(id)));
        }
    }
    /// The settings of the buttons on this layer.
    fn map_of(&self, layer: bool) -> String {
        if self.gear.mapping != KEYBOARD && self.gear.mapping != HEADSET && Gear::get(&self.ui).get_together() {
            return TOGETHER.into();
        }
        if layer && self.gear.mapping != KEYBOARD && self.gear.mapping != HEADSET { second(&self.gear.mapping) } else { self.gear.mapping.clone() }
    }
    /// After other settings were loaded.
    pub(super) fn restart_hotkeys(&mut self) {
        for slot in 1..=6 {
            let _ = self.gear.hotkeys.replace(slot, None);
        }
        self.listen_again();
        self.start_hotkeys(self.gear.hotkeys.window);
        self.restart_control();
    }
    /// Every battery that is known, by the id of its device. The headset has none.
    pub(super) fn battery_levels(&self) -> crate::picker::Levels {
        let mut all = crate::picker::Levels::new();
        if self.status.online && let Some(b) = self.status.battery.filter(|_| self.name.is_some()) {
            all.insert(String::new(), (b, self.status.charging));
        }
        for (id, r) in self.mice() {
            if let Some(b) = r.percent {
                all.insert(id.clone(), (b, r.battery.contains("Charging")));
            }
        }
        all.extend(self.bluetooth.iter().map(|(d, b)| (d.id.clone(), (*b, false))));
        let sony = crate::Inzone::get(&self.ui);
        if sony.get_online() {
            all.insert(sony.get_id().to_string(), (sony.get_battery() as u8, sony.get_charging()));
        }
        all
    }

    /// How long each battery still lasts, by the id of the device.
    pub(super) fn battery_left(&self) -> BTreeMap<String, String> {
        self.battery_levels().into_iter().map(|(id, (level, charging))| {
            let text = openperipherals::drain::left(self.s.drain.get(&id), level, charging);
            (id, text)
        }).collect()
    }

    /// Once a minute: learn how fast the batteries go down.
    pub(super) fn drain_tick(&mut self) {
        let now = std::time::Instant::now();
        if engine::demo() || self.gear.drain_look.is_some_and(|t| now - t < std::time::Duration::from_secs(60)) {
            return;
        }
        self.gear.drain_look = Some(now);
        let mut new = false;
        for (id, (level, charging)) in self.battery_levels() {
            new |= self.gear.drain.look(&mut self.s.drain, &id, level, charging, now);
        }
        if new {
            self.dirty();
            self.refresh_picker();
        }
    }

    pub(super) fn refresh_batteries(&mut self) {
        self.battery_alerts();
        let levels = self.battery_levels();
        if self.gear.levels != levels {
            self.gear.levels = levels;
            self.refresh_picker();
        }
        use openperipherals::tray::battery::Battery;
        if self.leaving || engine::demo() {
            return;
        }
        if self.tray.is_none() {
            return;
        }
        let p = &self.s.prefs;
        let style = p.battery_style.min(2);
        let color = |kind, level| openperipherals::tray::battery::color(&p.battery_colors, p.battery_by_charge, kind, level);
        let mut devices = vec![];
        if p.headset_icon
            && self.status.online
            && let (Some(level), Some(name)) = (self.status.battery, &self.name)
        {
            let charging = if self.status.charging {
                " · Charging"
            } else {
                ""
            };
            devices.push(Battery {
                id: "headset".into(),
                kind: 0,
                level,
                style,
                color: color(0, level),
                tooltip: format!("{name} · {level}%{charging}"),
            });
        }
        let sony = crate::Inzone::get(&self.ui);
        if p.headset_icon && sony.get_online() {
            let level = sony.get_battery() as u8;
            let charging = if sony.get_charging() { " · Charging" } else { "" };
            devices.push(Battery {
                id: sony.get_id().to_string(), kind: 0, level, style,
                color: color(0, level),
                tooltip: format!("INZONE H9 II · {level}%{charging}"),
            });
        }
        if p.mouse_icon {
            for (id, d) in &self.gear.devices {
                if id != HEADSET
                    && let Some(level) = d.reading.percent
                {
                    devices.push(Battery {
                        id: id.clone(),
                        kind: 1,
                        level,
                        style,
                        color: color(1, level),
                        tooltip: format!("{} · {}", d.reading.name, d.reading.battery),
                    });
                }
            }
        }
        for (d, level) in &self.bluetooth {
            let kind = if d.kind == "Mouse" { 1 } else { 2 };
            if if kind == 1 { p.mouse_icon } else { p.keyboard_icon } {
                devices.push(Battery { id: d.id.clone(), kind, level: *level, style, color: color(kind, *level), tooltip: format!("{} · {level}%", d.name) });
            }
        }
        if self.gear.tray_batteries == devices {
            return;
        }
        self.gear.tray_batteries = devices.clone();
        if let Some(tray) = &mut self.tray {
            tray.batteries(devices);
        }
    }
    pub(super) fn start_hotkeys(&mut self, window: windows_sys::Win32::Foundation::HWND) {
        self.gear.hotkeys.window = window;
        if engine::demo() {
            return;
        }
        for slot in 1..=6 {
            let action = mapped(self.s.button_maps.get(KEYBOARD), false, slot);
            if !(1..=LAST).contains(&action) {
                continue;
            }
            if let Some(&c) = self.s.hotkeys.get(&slot)
                && let Err(e) = self.gear.hotkeys.replace(slot, Some(c))
            {
                self.say(e);
            }
        }
    }

    pub(super) fn hotkey_pressed(&mut self, id: i32, data: u32) {
        match self.gear.hotkeys.pressed(id, data) {
            Some(slot @ 1..=6) => {
                if !self.setting_keys() {
                    self.fire(KEYBOARD, slot);
                }
            }
            Some(slot) => self.control_hotkey(slot),
            None => {}
        }
    }

    fn fire(&mut self, key: &str, b: u8) {
        if self.leaving {
            return;
        }
        // The second layer, where it says something.
        let over = second(key);
        let layer = self.hands.layer && mapped(self.s.button_maps.get(&over), false, b) != 0;
        let key = if layer { over.as_str() } else { key };
        let action = mapped(self.s.button_maps.get(key), key == HEADSET, b);
        if action == 0 {
            return;
        }
        if action == AIM || action == LAYER {
            let step = if action == AIM { "aim" } else { "layer" };
            if key == KEYBOARD {
                // Windows does not say when such a key is let go.
                let note = self.switch_held(step);
                return self.pop(note, false);
            }
            self.gear.holding.push((key.trim_end_matches("#2").into(), b, step));
            return self.hold(step, true);
        }
        if action == NEXT_STEP {
            if let Err(e) = self.next_step(false) {
                self.say(e);
            }
            return;
        }
        let custom = self.s.custom_keys.get(key).and_then(|m| m.get(&b)).copied();
        let output = match action {
            3 => Some((VK_F13, "Discord · F13")),
            4 => Some((VK_MEDIA_PLAY_PAUSE, "Play / pause")),
            5 => Some((VK_VOLUME_MUTE, "Toggled output mute")),
            6 => Some((VK_VOLUME_DOWN, "Volume down")),
            7 => Some((VK_VOLUME_UP, "Volume up")),
            8 => Some((VK_MEDIA_PREV_TRACK, "Previous track")),
            9 => Some((VK_MEDIA_NEXT_TRACK, "Next track")),
            _ => None,
        };
        if let Some((vk, label)) = output {
            self.emit_keys(
                key.to_owned(),
                Chord {
                    key: vk,
                    modifiers: 0,
                },
                label.into(),
                0,
            );
        } else if action == CUSTOM {
            if let Some(c) = custom
                && let Some(label) = keys::label(c)
            {
                self.emit_keys(key.to_owned(), c, label, 0);
            }
        } else if action == NEXT_SCENE {
            self.next_setup();
        } else if SOUNDS.contains(&action) {
            self.play_clip((action - SOUNDS.start()) as usize);
        } else if action == STOP_SOUNDS {
            self.stop_sounds();
        } else {
            let msg = run_action(action).unwrap_or_else(|e| e);
            self.told_mute(&msg);
            self.feedback(key, msg);
        }
    }

    /// Two buttons were used together.
    pub(super) fn combination(&mut self, n: u8) {
        if !self.setting_keys() {
            self.fire(TOGETHER, n);
        }
    }

    fn feedback(&mut self, key: &str, msg: String) {
        if self.gear.mapping == key {
            Gear::get(&self.ui).set_last(msg.as_str().into());
        }
        self.say(msg);
    }

    fn emit_keys(&mut self, key: String, chord: Chord, label: String, retry: u8) {
        if self.leaving {
            return;
        }
        // Wait for physical modifiers to be released so they cannot change the output.
        if keys::held(chord) && retry < 60 {
            slint::Timer::single_shot(std::time::Duration::from_millis(20), move || {
                with(move |s| s.emit_keys(key, chord, label, retry + 1));
            });
            return;
        }
        let msg = if self.gear.hotkeys.conflicts(chord) {
            "This output would trigger another shortcut.".into()
        } else if keys::held(chord) {
            "Release held keys before using this shortcut.".into()
        } else {
            keys::send(chord).map(|_| label).unwrap_or_else(|e| e)
        };
        self.feedback(&key, msg);
    }

    fn save_mapping(
        &mut self,
        button: i32,
        action: u8,
        edit: Option<Chord>,
        trigger: bool,
    ) -> Result<(), &'static str> {
        let device = self.gear.mapping.clone();
        let key = self.map_of(Gear::get(&self.ui).get_second());
        let keyboard = key == KEYBOARD;
        if !self.ui.get_mapping_open() || action > LAST {
            return Err("Reopen shortcuts.");
        }
        let together = key == TOGETHER;
        if together && matches!(action, AIM | LAYER) {
            return Err("This lasts as long as a button is held. Choose something else.");
        }
        let min = if keyboard || together || key == HEADSET { 1 } else { 3 };
        let count = if keyboard {
            6
        } else if together {
            openperipherals::clicks::COMBINATIONS
        } else {
            self.gear
                .devices
                .get(&device)
                .map(|d| d.reading.count)
                .unwrap_or(0)
        };
        if !(min..=i32::from(count)).contains(&button) {
            return Err("Select an available button.");
        }
        let b = button as u8;
        let old = mapped(self.s.button_maps.get(&key), false, b);
        let action = if trigger { old } else { action };
        let input = if trigger {
            edit
        } else {
            self.s.hotkeys.get(&b).copied()
        };
        let output = if action == CUSTOM {
            let c = if trigger {
                self.s
                    .custom_keys
                    .get(&key)
                    .and_then(|m| m.get(&b))
                    .copied()
            } else {
                edit
            };
            Some(
                c.filter(|v| keys::label(*v).is_some())
                    .ok_or("Choose a key.")?,
            )
        } else {
            None
        };
        if keyboard {
            if trigger && !input.is_some_and(keys::valid_trigger) {
                return Err("Use Ctrl or Alt, or a function key. F12 and plain F13 are reserved.");
            }
            if action != 0 && input.is_none() {
                return Err("Choose a trigger first.");
            }
            if let Some(c) = input
                && (trigger || action != 0)
            {
                if self.s.hotkeys.iter().any(|(slot, v)| *slot != b && *v == c) {
                    return Err("Another shortcut uses this combination.");
                }
                if self.s.control.panel_key == Some(c) {
                    return Err("This combination opens the quick panel.");
                }
                if self.s.control.shortcuts.iter().any(|s| s.chord == Some(c)) {
                    return Err("Already a shortcut under Control. Choose another or remove it there.");
                }
                if output == Some(c) {
                    return Err("Choose a different output key.");
                }
                if self.s.custom_keys.iter().any(|(id, m)| {
                    m.iter()
                        .any(|(slot, v)| *v == c && !(id == KEYBOARD && *slot == b))
                }) {
                    return Err("This combination is already a shortcut output.");
                }
            }
        }
        if let Some(c) = output
            && self
                .s
                .hotkeys
                .iter()
                .any(|(slot, v)| *v == c && !(keyboard && *slot == b))
        {
            return Err("This combination is already a keyboard trigger.");
        }
        if keyboard {
            self.gear
                .hotkeys
                .replace(b, input.filter(|_| action != 0))?;
            if let Some(c) = input.filter(|_| trigger || action != 0) {
                self.s.hotkeys.insert(b, c);
            } else {
                self.s.hotkeys.remove(&b);
            }
        }
        if let Some(c) = output {
            self.s
                .custom_keys
                .entry(key.clone())
                .or_default()
                .insert(b, c);
        } else if let Some(m) = self.s.custom_keys.get_mut(&key) {
            m.remove(&b);
        }
        self.s.button_maps.entry(key).or_default().insert(b, action);
        self.learn(false);
        self.dirty();
        Ok(())
    }

    fn update_mapping(&mut self, b: i32, action: u8, chord: Option<Chord>, trigger: bool) {
        let result = self.save_mapping(b, action, chord, trigger);
        self.sync_buttons();
        let panel = Gear::get(&self.ui);
        match result {
            Ok(()) => {
                panel.set_editing(0);
                // A new key still needs something to do. Otherwise all of them are shown again.
                panel.set_picking(trigger && mapped(self.s.button_maps.get(KEYBOARD), false, b as u8) == 0);
                panel.set_last(
                    if trigger && !self.gear.hotkeys.active(b as u8) {
                        "Now choose what it does."
                    } else {
                        ""
                    }
                    .into(),
                );
            }
            Err(e) => panel.set_last(e.into()),
        }
    }

    pub(super) fn refresh_gear(&mut self) {
        if self.leaving {
            return;
        }
        #[cfg(debug_assertions)]
        if engine::demo() {
            return self.pretend_gear();
        }
        let mut ids: Vec<_> = self
            .usb
            .iter()
            .filter(|d| d.kind == "Mouse" && d.name.to_ascii_uppercase().contains("G502"))
            .map(|d| d.id.clone())
            .collect();
        let headset = has_keys(&self.key, self.away.as_deref(), self.status.online);
        Gear::get(&self.ui).set_g733(headset);
        if headset {
            ids.push(HEADSET.into());
        }
        // Not waited for: a device that is gone does not answer, and this is the window's thread.
        self.gear.retired.retain(|_, h| !h.is_finished());
        let gone: Vec<_> = self.gear.devices.keys().filter(|k| !ids.contains(k)).cloned().collect();
        for key in gone {
            if let Some(h) = self.gear.devices.remove(&key).and_then(|d| d.worker.retire()) {
                self.gear.retired.insert(key, h);
            }
        }
        self.refresh_batteries();
        for id in ids {
            if self.gear.devices.contains_key(&id) {
                continue;
            }
            self.gear.generation += 1;
            let generation = self.gear.generation;
            let requested = wanted(&self.s, &id);
            let name = id.clone();
            let before = self.gear.retired.remove(&id);
            let worker = Worker::start(id.clone(), requested, before, move |event| {
                let key = name.clone();
                post(move |s| s.on_gear(key, generation, event));
            });
            self.gear.devices.insert(
                id,
                Device {
                    worker,
                    generation,
                    requested,
                    reading: Reading::default(),
                    seen: None,
                    status: "Connecting…".into(),
                    asleep: false,
                    listening: false,
                },
            );
        }
        self.silence_again();
    }

    #[cfg(debug_assertions)]
    fn pretend_gear(&mut self) {
        let headset = self.away.as_ref().unwrap_or(&self.key).contains("g733");
        Gear::get(&self.ui).set_g733(headset);
        if !self.usb.is_empty() {
            return;
        }
        let usb = |id: &str, kind, name: &str| discovery::Device { id: id.into(), kind, name: name.into(), receiver: false };
        self.usb = vec![usb("demo-mouse", "Mouse", "G502 LIGHTSPEED"), usb("demo-keyboard", "Keyboard", "QK61HE-AL")];
        for id in ["demo-mouse", HEADSET].into_iter().filter(|id| headset || *id != HEADSET) {
            let name = id.to_string();
            let worker = Worker::pretend(id == HEADSET, move |event| {
                let key = name.clone();
                post(move |s| s.on_gear(key, 0, event));
            });
            let d = Device { worker, generation: 0, requested: true, reading: Reading::default(), seen: None, status: String::new(), asleep: false, listening: false };
            self.gear.devices.insert(id.into(), d);
        }
    }

    /// What is switched on. A mouse that sleeps stays.
    pub(super) fn awake(&self) -> Vec<discovery::Device> {
        let here = |d: &&discovery::Device| {
            d.kind != "Mouse"
                || !d.name.to_ascii_uppercase().contains("G502")
                || self.gear.devices.get(&d.id).and_then(|g| g.seen).is_some_and(|t| t.elapsed() < STAY)
        };
        self.usb.iter().filter(here).cloned().collect()
    }

    fn on_gear(&mut self, key: String, generation: u64, event: Event) {
        let Some(d) = self
            .gear
            .devices
            .get_mut(&key)
            .filter(|d| d.generation == generation)
        else {
            return;
        };
        let ui = self.ui.as_weak();
        let Some(ui) = ui.upgrade() else { return };
        let panel = Gear::get(&ui);
        match event {
            Event::Update(r) => {
                let before = std::mem::replace(&mut d.reading, r).dpi;
                d.seen = Some(Instant::now());
                d.status.clear();
                let dpi = d.reading.dpi;
                let woke = std::mem::take(&mut d.asleep);
                if (before == 0 || woke) && dpi > 0 {
                    self.light_job(super::extras::Job::Again(super::extras::MOUSE));
                } else if before > 0 && dpi > 0 && before != dpi && !self.aiming() {
                    self.pop(format!("{dpi} DPI"), false);
                }
            }
            Event::Offline(reason) => {
                d.status = reason;
                d.asleep = key != HEADSET && d.reading.dpi > 0 && d.seen.is_some_and(|t| t.elapsed() < STAY);
                if !d.asleep {
                    d.reading = Reading::default();
                    d.listening = false;
                }
            }
            Event::Listening(v) => d.listening = v,
            Event::Error(e) => {
                self.say(e);
                return;
            }
            Event::Stored(old) => return self.on_stored(&key, old),
            Event::Released(b) => {
                self.gear.down.remove(&(key == HEADSET, b));
                if let Some(i) = self.gear.holding.iter().position(|h| h.0 == key && h.1 == b) {
                    let step = self.gear.holding.remove(i).2;
                    return self.hold(step, false);
                }
                return self.button_released(&key, b);
            }
            Event::Pressed(b) => {
                self.gear.down.insert((key == HEADSET, b));
                let (requested, count) = (d.requested, d.reading.count);
                let learning = self.gear.mapping == key && panel.get_learning();
                // Left and right click stay what they are.
                let own = b <= count && (key == HEADSET || b > 2);
                if own && !learning && self.control_free() && !self.hands.layer && self.does_itself(&key, b) {
                    return;
                }
                if own && !learning && self.pressed(Source::Button(key.clone(), b)) {
                    return;
                }
                if !requested || b > count {
                    return;
                }
                if self.gear.mapping == key && panel.get_learning() {
                    panel.set_selected(b.into());
                    panel.set_last(format!("Identified button {b}").into());
                    self.learn(false);
                    return;
                }
                self.fire(&key, b);
                return;
            }
        }
        let Some(d) = self.gear.devices.get(&key) else { return };
        if key == HEADSET {
            panel.set_headset_keys(d.reading.count.into());
        }
        if self.gear.shown == key {
            mouse::show(&self.ui, &key, &d.reading, &d.status);
            self.sync_mouse();
        }
        if self.gear.mapping == key {
            self.sync_buttons();
        }
        self.refresh_batteries();
    }

    fn sync_buttons(&self) {
        let key = &self.gear.mapping;
        let panel = Gear::get(&self.ui);
        if key == KEYBOARD {
            let names: Vec<slint::SharedString> = (0..=6)
                .map(|i| {
                    self.s
                        .hotkeys
                        .get(&i)
                        .and_then(|c| keys::label(*c))
                        .unwrap_or_default()
                        .into()
                })
                .collect();
            panel.set_triggers(ModelRc::from(names.as_slice()));
            panel.set_active(ModelRc::from(
                (0..=6)
                    .map(|i| self.gear.hotkeys.active(i))
                    .collect::<Vec<_>>()
                    .as_slice(),
            ));
        } else if let Some(device) = self.gear.devices.get(key) {
            panel.set_keys(device.reading.count.into());
            panel.set_listening(device.listening);
        } else if key != TOGETHER {
            return;
        }
        let key = &self.map_of(panel.get_second());
        let names: Vec<slint::SharedString> = (0..=12)
            .map(|b| {
                self.s
                    .custom_keys
                    .get(key)
                    .and_then(|m| m.get(&b))
                    .and_then(|c| keys::label(*c))
                    .unwrap_or_default()
                    .into()
            })
            .collect();
        panel.set_outputs(ModelRc::from(names.as_slice()));
        let actions: Vec<i32> = (0..=12)
            .map(|i| mapped(self.s.button_maps.get(key), key == HEADSET, i) as i32)
            .collect();
        panel.set_actions(ModelRc::from(actions.as_slice()));
        self.show_mic();
    }

    pub(super) fn show_mic(&self) {
        let name = self
            .windows
            .as_ref()
            .and_then(|w| w.speaking())
            .map(|d| d.label())
            .unwrap_or_else(|| "No input".into());
        Gear::get(&self.ui).set_mic(name.into());
    }

    fn learn(&mut self, learn: bool) {
        let key = &self.gear.mapping;
        let panel = Gear::get(&self.ui);
        panel.set_learning(learn);
        let wanted = wanted(&self.s, key);
        if let Some(device) = self.gear.devices.get_mut(key) {
            let on = learn || wanted;
            if device.requested != on {
                device.requested = on;
                device.worker.send(Command::Listen(on));
            }
        }
    }

    /// Mice and keyboards that tell Windows about their battery.
    fn look_at_bluetooth(&mut self) {
        const EVERY: Duration = Duration::from_secs(60);
        if self.bluetooth_look.is_some_and(|t| t.elapsed() < EVERY) || engine::demo() {
            return;
        }
        self.bluetooth_look = Some(Instant::now());
        let now: Vec<_> = self.usb.iter().filter_map(|d| Some((d.clone(), discovery::battery(&d.id)?))).collect();
        if now != self.bluetooth {
            self.bluetooth = now;
            self.refresh_batteries();
        }
    }

    pub(super) fn gear_tick(&mut self) {
        self.look_at_bluetooth();
        // What is switched off is not offered, and appears by itself when it is back.
        let listed: Vec<_> = self.awake().into_iter().map(|d| d.id).collect();
        if self.gear.listed != listed {
            self.gear.listed = listed;
            self.refresh_picker();
        }
        let here = self.headset_here();
        if self.ui().get_headset_here() != here {
            let app = self.ui();
            app.set_headset_here(here);
            if here && app.get_page() == "volume" {
                app.set_page("eq".into());
            }
            // The default output is listed by itself only next to a headset.
            self.refresh_picker();
            // The page still shows the other one's equalizer.
            post(State::sync);
        }
        // The voice changer belongs to the microphone. Only a headset has its own.
        let own = if self.ui.get_selected_id().is_empty() { &["device", "light", "keys", "voice"][..] } else { &["device", "light", "keys"] };
        if !here && own.contains(&self.ui().get_page().as_str()) {
            self.ui().set_page("eq".into());
        }
        let id = self.ui.get_selected_id();
        if self.gear.shown != id.as_str() {
            self.gear.shown = id.to_string();
            if let Some(d) = self.gear.devices.get(id.as_str()) {
                mouse::show(&self.ui, &id, &d.reading, &d.status);
                self.sync_mouse();
            } else {
                mouse::show(&self.ui, "", &Reading::default(), "");
            }
        }
        if !self.gear.mapping.is_empty() {
            if !self.ui.get_mapping_open()
                || (self.gear.mapping != KEYBOARD
                    && self.gear.mapping != TOGETHER
                    && (!self.gear.devices.contains_key(&self.gear.mapping)
                        || (self.gear.mapping != HEADSET && self.gear.mapping != id.as_str())))
            {
                self.learn(false);
                self.gear.mapping.clear();
                self.ui.invoke_leave_buttons();
            }
        }
    }

    pub(super) fn connect_gear(&self) {
        let panel = Gear::get(&self.ui);
        panel.on_apply(|dpi, hz| {
            with(|s| {
                let key = s.ui.get_selected_id();
                if !s.ui.get_mouse_view() || key.as_str() != s.gear.shown {
                    return;
                }
                if let Some(d) = s.gear.devices.get(key.as_str()) {
                    if dpi > 0 {
                        d.worker.send(Command::Dpi(dpi as u16));
                    }
                    if hz > 0 {
                        d.worker.send(Command::Rate(hz as u16));
                    }
                }
            });
        });
        panel.on_open_buttons(|headset, button| {
            with(|s| {
                let key = if headset {
                    HEADSET.into()
                } else {
                    s.ui.get_selected_id().to_string()
                };
                if s.gear.devices.get(&key).is_none_or(|d| {
                    !((if headset { 1 } else { 3 })..=i32::from(d.reading.count)).contains(&button)
                }) {
                    return s.say("Waiting for button support from the device.");
                }
                s.gear.mapping = key;
                let panel = Gear::get(&s.ui);
                panel.set_second(false);
                panel.set_together(false);
                panel.set_selected(button);
                panel.set_headset(headset);
                panel.set_keyboard(false);
                panel.set_editing(0);
                panel.set_picking(false);
                panel.set_last("".into());
                panel.set_learning(false);
                s.sync_buttons();
                s.ui.invoke_show_buttons(headset);
            });
        });
        panel.on_view_layer(|v| {
            with(|s| {
                let panel = Gear::get(&s.ui);
                panel.set_second(v == 1);
                panel.set_together(v == 2);
                if v == 2 {
                    s.learn(false);
                }
                s.sync_buttons();
            });
        });
        // A mouse whose buttons this app cannot read still has combinations.
        panel.on_open_together(|| {
            with(|s| {
                s.learn(false);
                s.gear.mapping = TOGETHER.into();
                let panel = Gear::get(&s.ui);
                panel.set_second(false);
                panel.set_together(true);
                panel.set_selected(1);
                panel.set_headset(false);
                panel.set_keyboard(false);
                panel.set_editing(0);
                panel.set_picking(false);
                panel.set_last("".into());
                s.sync_buttons();
                s.ui.invoke_show_buttons(false);
            });
        });
        panel.on_learn(|learn| {
            with(|s| s.learn(learn));
        });
        let labels: Vec<slint::SharedString> =
            keys::choices().into_iter().map(|(_, n)| n.into()).collect();
        panel.set_labels(ModelRc::from(labels.as_slice()));
        panel.on_open_keyboard(|name| {
            with(|s| {
                s.learn(false);
                s.gear.mapping = KEYBOARD.into();
                let p = Gear::get(&s.ui);
                p.set_keyboard(true);
                p.set_headset(false);
                p.set_editing(0);
                p.set_picking(false);
                p.set_selected(1);
                p.set_seed(-1);
                p.set_modifier("".into());
                p.set_last("".into());
                if !name.is_empty() {
                    let choices = keys::choices();
                    let index = choices.iter().position(|(_, n)| n == name.as_str());
                    let vk = index.map_or(0, |i| choices[i].0);
                    if let Some((slot, existing)) = slot_for(&s.s.hotkeys, vk) {
                        p.set_selected(slot.into());
                        p.set_picking(existing);
                        if !existing {
                            p.set_seed(index.map_or(-1, |i| i as i32));
                            if index.is_none() {
                                p.set_modifier(name);
                            }
                            p.set_editing(1);
                        }
                    } else {
                        p.set_last(
                            "All six are in use. Set one to Nothing first.".into(),
                        );
                    }
                }
                s.sync_buttons();
                s.ui.invoke_show_buttons(false);
            });
        });
        panel.on_assign(|button, action| {
            with(|s| s.update_mapping(button, action as u8, None, false));
        });
        panel.on_save_keys(|button, index, mods, trigger| {
            if let Some((key, _)) = keys::choices().get(index as usize) {
                let chord = Chord {
                    key: *key,
                    modifiers: mods as u32,
                };
                with(|s| s.update_mapping(button, CUSTOM, Some(chord), trigger));
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_headset_has_its_keys_as_soon_as_it_is_switched_on() {
        assert!(has_keys(HEADSET, None, true));
        // Switched on, but not yet back in its place.
        assert!(has_keys("none", Some(HEADSET), true));
        assert!(!has_keys("none", Some(HEADSET), false), "off");
        assert!(!has_keys(HEADSET, None, false), "found, but not on yet");
        assert!(!has_keys("none", None, true) && !has_keys("other", None, true) && !has_keys("none", Some("other"), true));
    }
    #[test]
    fn illustrated_keys_reuse_slots_without_overwriting_other_keys() {
        let mut map = BTreeMap::new();
        for i in 1..=6 {
            let key = VK_A + i as u16;
            assert_eq!(slot_for(&map, key), Some((i, false)));
            map.insert(
                i,
                Chord {
                    key,
                    modifiers: MOD_CONTROL,
                },
            );
            assert_eq!(slot_for(&map, key), Some((i, true)));
        }
        assert_eq!(slot_for(&map, VK_Z), None);
        assert_eq!(keys::choices().len(), 84);
    }

    #[test]
    fn bindings_survive_restart() {
        let mut s = openperipherals::model::Settings::default();
        let input = Chord {
            key: VK_K,
            modifiers: MOD_CONTROL | MOD_ALT,
        };
        let output = Chord {
            key: VK_M,
            modifiers: MOD_CONTROL | MOD_SHIFT,
        };
        s.hotkeys.insert(2, input);
        for id in [KEYBOARD, HEADSET, "test-mouse"] {
            s.button_maps
                .entry(id.into())
                .or_default()
                .insert(2, CUSTOM);
            s.custom_keys
                .entry(id.into())
                .or_default()
                .insert(2, output);
        }
        let mut loaded: openperipherals::model::Settings =
            serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        loaded.sanitize();
        assert_eq!(loaded.hotkeys, s.hotkeys);
        assert_eq!(loaded.button_maps, s.button_maps);
        assert_eq!(loaded.custom_keys, s.custom_keys);
    }
    #[test]
    fn headset_follows_windows_by_default() {
        assert_eq!(mapped(None, true, 1), 1);
        assert!(!enabled(None, false));
        let map = BTreeMap::from([(1, 0)]);
        assert!(!enabled(Some(&map), true));
        assert_eq!(mapped(None, true, 2), 0);
    }
}
