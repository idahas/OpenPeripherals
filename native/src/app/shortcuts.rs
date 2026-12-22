use super::{State, post, with};
use crate::{Gear, mouse};
use openperipherals::{
    engine,
    hid::gear::{Command, Event, HEADSET, Reading, Worker},
    sound::{self, Volume},
};
use slint::{Global, ModelRc};
use std::collections::{BTreeMap, HashMap};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

struct Device {
    worker: Worker,
    generation: u64,
    reading: Reading,
    status: String,
    listening: bool,
    requested: bool,
}

#[derive(Default)]
pub(super) struct Manager {
    devices: HashMap<String, Device>,
    generation: u64,
    shown: String,
    mapping: String,
}

fn mapped(map: Option<&BTreeMap<u8, u8>>, headset: bool, button: u8) -> u8 {
    map.and_then(|m| m.get(&button))
        .copied()
        .unwrap_or(if headset && button == 1 { 1 } else { 0 })
}

fn enabled(map: Option<&BTreeMap<u8, u8>>, headset: bool) -> bool {
    (1..=if headset { 2 } else { 11 }).any(|b| mapped(map, headset, b) != 0)
}

fn send_key(key: u16) -> Result<(), String> {
    let events = [0, KEYEVENTF_KEYUP].map(|flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
    // SAFETY: two initialized keyboard records, press followed by release.
    if unsafe { SendInput(2, events.as_ptr(), size_of::<INPUT>() as i32) } == 2 {
        Ok(())
    } else {
        Err("Windows blocked this shortcut.".into())
    }
}

fn run_action(action: u8) -> Result<String, String> {
    match action {
        3 => {
            send_key(VK_F13)?;
            return Ok("Sent F13 to the Discord keybind".into());
        }
        4 => {
            send_key(VK_MEDIA_PLAY_PAUSE)?;
            return Ok("Play / pause".into());
        }
        5 => {
            send_key(VK_VOLUME_MUTE)?;
            return Ok("Toggled output mute".into());
        }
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

impl State {
    pub(super) fn refresh_gear(&mut self) {
        if engine::demo() || self.leaving {
            return;
        }
        let mut ids: Vec<_> = self
            .usb
            .iter()
            .filter(|d| d.kind == "Mouse" && d.name.to_ascii_uppercase().contains("G502"))
            .map(|d| d.id.clone())
            .collect();
        let headset = self.key == HEADSET && self.status.online;
        Gear::get(&self.ui).set_g733(headset);
        if headset {
            ids.push(HEADSET.into());
        }
        self.gear.devices.retain(|key, _| ids.contains(key));
        for id in ids {
            if self.gear.devices.contains_key(&id) {
                continue;
            }
            self.gear.generation += 1;
            let generation = self.gear.generation;
            let requested = enabled(self.s.button_maps.get(&id), id == HEADSET);
            let name = id.clone();
            let worker = Worker::start(id.clone(), requested, move |event| {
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
                    status: "Connecting…".into(),
                    listening: false,
                },
            );
        }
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
        let panel = Gear::get(&self.ui);
        match event {
            Event::Update(r) => {
                d.reading = r;
                d.status.clear();
            }
            Event::Offline(reason) => {
                d.status = reason;
                d.reading = Reading::default();
                d.listening = false;
            }
            Event::Listening(v) => d.listening = v,
            Event::Error(e) => {
                self.say(e);
                return;
            }
            Event::Pressed(b) => {
                if !d.requested || b > d.reading.count {
                    return;
                }
                if self.gear.mapping == key && panel.get_learning() {
                    panel.set_selected(b.into());
                    panel.set_last(format!("Identified button {b}").into());
                    self.learn(false);
                    return;
                }
                let action = mapped(self.s.button_maps.get(&key), key == HEADSET, b);
                if action == 0 {
                    return;
                }
                let msg = run_action(action).unwrap_or_else(|e| e);
                if self.gear.mapping == key {
                    panel.set_last(msg.as_str().into());
                }
                self.say(msg);
                return;
            }
        }
        if self.gear.shown == key {
            mouse::show(&self.ui, &key, &d.reading, &d.status);
        }
        if self.gear.mapping == key {
            self.sync_buttons();
        }
    }

    fn sync_buttons(&self) {
        let key = &self.gear.mapping;
        let Some(device) = self.gear.devices.get(key) else {
            return;
        };
        let panel = Gear::get(&self.ui);
        panel.set_keys(device.reading.count.into());
        panel.set_listening(device.listening);
        let actions: Vec<i32> = (0..=11)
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
        if let Some(device) = self.gear.devices.get_mut(key) {
            let on = learn || enabled(self.s.button_maps.get(key), key == HEADSET);
            if device.requested != on {
                device.requested = on;
                device.worker.send(Command::Listen(on));
            }
        }
    }

    pub(super) fn gear_tick(&mut self) {
        let id = self.ui.get_selected_id();
        if self.gear.shown != id.as_str() {
            self.gear.shown = id.to_string();
            if let Some(d) = self.gear.devices.get(id.as_str()) {
                mouse::show(&self.ui, &id, &d.reading, &d.status);
            } else {
                mouse::show(&self.ui, "", &Reading::default(), "");
            }
        }
        if !self.gear.mapping.is_empty() {
            if self.ui().get_sheet() != "buttons"
                || !self.gear.devices.contains_key(&self.gear.mapping)
                || (self.gear.mapping != HEADSET && self.gear.mapping != id.as_str())
            {
                self.learn(false);
                self.gear.mapping.clear();
                if self.ui().get_sheet() == "buttons" {
                    self.ui().set_sheet("".into());
                }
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
        panel.on_open_buttons(|headset| {
            with(|s| {
                let key = if headset {
                    HEADSET.into()
                } else {
                    s.ui.get_selected_id().to_string()
                };
                if s.gear
                    .devices
                    .get(&key)
                    .is_none_or(|d| d.reading.count == 0)
                {
                    return s.say("Waiting for button support from the device.");
                }
                s.gear.mapping = key;
                let panel = Gear::get(&s.ui);
                panel.set_selected(if headset { 1 } else { 4 });
                panel.set_headset(headset);
                panel.set_last("".into());
                panel.set_learning(false);
                s.sync_buttons();
                s.ui().set_sheet("buttons".into());
            });
        });
        panel.on_learn(|learn| {
            with(|s| s.learn(learn));
        });
        panel.on_assign(|button, action| {
            with(|s| {
                let key = s.gear.mapping.clone();
                let Some(d) = s.gear.devices.get(&key) else {
                    return;
                };
                let min = if key == HEADSET { 1 } else { 3 };
                if !(min..=i32::from(d.reading.count)).contains(&button)
                    || !(0..=5).contains(&action)
                {
                    return;
                }
                s.s.button_maps
                    .entry(key)
                    .or_default()
                    .insert(button as u8, action as u8);
                s.learn(false);
                s.sync_buttons();
                Gear::get(&s.ui).set_last("Shortcut saved".into());
                s.dirty();
            });
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headset_follows_windows_by_default() {
        assert_eq!(mapped(None, true, 1), 1);
        assert!(!enabled(None, false));
        let map = BTreeMap::from([(1, 0)]);
        assert!(!enabled(Some(&map), true));
        assert_eq!(mapped(None, true, 2), 0);
    }
}
