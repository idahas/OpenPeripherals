//! What the window calls a profile: a sound that follows its changes, and with it the devices,
//! lights, mouse and theme of one moment. They are saved as a `Profile` and a `DeskScene` with the
//! same name, and either may be missing. Also the search in the settings, and undo.
use super::{EFFECTS, State, put};
use crate::{App, Desk, MainWindow, Place, ProfileRow};
use openperipherals::{engine, model::*, undo::Past, win};
use slint::{ComponentHandle, Global, Model, ModelRc, SharedString, VecModel};
use std::{rc::Rc, time::Instant};

#[derive(Default)]
pub(super) struct Runtime {
    rows: Rc<VecModel<ProfileRow>>,
    found: Rc<VecModel<Place>>,
    past: Past,
    /// The settings are changing without the user, as when a rule applies.
    pub(super) alone: bool,
    copies: Vec<std::path::PathBuf>,
}

/// Sound, devices, lights, mouse, theme.
type Parts = [bool; 5];

fn parts(profile: bool, scene: Option<&DeskScene>) -> Parts {
    let s = |f: fn(&DeskScene) -> bool| scene.is_some_and(f);
    [
        profile || s(|s| s.sound.is_some()),
        s(|s| s.output.is_some() || s.input.is_some()),
        s(|s| s.light.is_some()),
        s(|s| !s.mice.is_empty()),
        s(|s| s.look.is_some()),
    ]
}

/// Take one part of `now` into the scene, or out of it.
fn set_part(scene: &mut DeskScene, now: DeskScene, i: usize) {
    match i {
        0 => (scene.sound, scene.profile, scene.voice_on) = (now.sound, now.profile, now.voice_on),
        1 => (scene.output, scene.input) = (now.output, now.input),
        2 => scene.light = now.light,
        3 => scene.mice = now.mice,
        _ => scene.look = now.look,
    }
}

fn sound_about(p: &Profile) -> String {
    let voice = p.custom.as_ref().map_or(p.voice.label(), |c| c.name.as_str());
    let light = p.light.map(|l| EFFECTS.iter().find(|e| e.1 == l.effect).map_or("", |e| e.0)).filter(|n| *n != "Solid");
    let parts = [Some(p.eq.preset.as_str()), light, (voice != "Normal").then_some(voice)];
    parts.into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("  ·  ")
}

/// Open the place a search has found. What the window calls meanwhile needs the state, so it is
/// not borrowed here.
fn go(w: &MainWindow, to: &str) {
    let ui = App::get(w);
    match to.split(':').collect::<Vec<_>>()[..] {
        ["settings", tab] => ui.set_settings_tab(tab.parse().unwrap_or(0)),
        ["input", page] => ui.set_input_page(page.parse().unwrap_or(1)),
        ["desk", tab] => {
            Desk::get(w).set_tab(tab.parse().unwrap_or(2));
            ui.set_sheet("desk".into());
        }
        ["sheet", name] => ui.set_sheet(name.into()),
        ["setup"] => ui.invoke_open_setup(),
        ["show", page] => {
            super::with(|s| s.open_page(page));
        }
        ["page", page] => {
            w.invoke_select_device(0);
            ui.set_page(page.into());
        }
        ["device", kind, menu] => {
            let Some(i) = w.get_devices().iter().position(|d| d.kind == kind) else { return };
            w.invoke_select_device(i as i32);
            if let Some(m) = w.get_menus().iter().position(|m| m == menu) {
                w.invoke_choose_menu(m as i32);
            }
        }
        _ => {}
    }
}

impl State {
    /// The names of all, those with a sound that follows first.
    pub(super) fn setups(&self) -> Vec<String> {
        let mut all: Vec<String> = self.s.profiles.iter().map(|p| p.name.clone()).collect();
        for s in &self.s.desk.scenes {
            if !all.contains(&s.name) {
                all.push(s.name.clone());
            }
        }
        all
    }

    fn profile_named(&self, name: &str) -> Option<&Profile> {
        self.s.profiles.iter().find(|p| p.name == name)
    }

    fn scene_named(&self, name: &str) -> Option<&DeskScene> {
        self.s.desk.scenes.iter().find(|s| s.name == name)
    }

    /// The one in use.
    pub(super) fn setup(&self) -> Option<String> {
        self.s.desk.scene.clone().or_else(|| self.s.profile.clone())
    }

    fn parts_of(&self, name: &str) -> Parts {
        parts(self.profile_named(name).is_some(), self.scene_named(name))
    }

    pub(super) fn wear(&mut self, name: &str) {
        if self.scene_named(name).is_some() {
            self.choose_scene(name);
        } else if self.profile_named(name).is_some() {
            // It says nothing about the lights and devices of the one before. The user decided,
            // so a rule that ends later puts nothing back.
            self.s.desk.before = None;
            self.leave_scene();
            self.use_profile(name);
        }
    }

    /// Chosen once more it is left again.
    fn wear_or_leave(&mut self, name: &str) {
        if self.setup().as_deref() != Some(name) {
            return self.wear(name);
        }
        self.leave_scene();
        if self.s.profile.as_deref() == Some(name) {
            self.leave_profile();
        }
        self.sync();
    }

    pub(super) fn next_setup(&mut self) {
        let (all, now) = (self.setups(), self.setup());
        let at = all.iter().position(|n| Some(n) == now.as_ref()).map_or(0, |i| i + 1);
        match all.get(at).or(all.first()) {
            Some(n) => {
                if self.scene_named(n).is_none() {
                    self.pop(format!("Profile · {n}"), false);
                }
                self.wear(&n.clone())
            }
            None => {
                self.pop("Save a profile first", false);
                self.say("Save a profile first.");
            }
        }
    }

    /// Returns whether it was saved.
    fn save_setup(&mut self, name: &str, keep: Parts) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        if self.setups().iter().any(|n| n == name) {
            self.say(format!("“{name}” already exists. Use another name."));
            return false;
        }
        if !keep.contains(&true) {
            self.say("Choose what the profile should keep.");
            return false;
        }
        if keep[0] {
            self.save_profile(name);
        }
        // From here on it is this one that is in use, and the desk stays as it is.
        (self.s.desk.scene, self.s.desk.home) = (None, None);
        if keep[1..].contains(&true) {
            let scene = self.capture(name, keep);
            self.s.desk.put(scene);
            self.s.desk.scene = Some(name.into());
        }
        self.dirty();
        self.say(format!("Profile “{name}” saved"));
        self.sync();
        true
    }

    /// A scene for what so far is only a sound.
    fn scene_for(&self, name: &str) -> DeskScene {
        self.scene_named(name).cloned().unwrap_or_else(|| DeskScene {
            name: name.into(),
            profile: self.profile_named(name).map(|p| p.name.clone()),
            sound: self.profile_named(name).cloned(),
            ..DeskScene::default()
        })
    }

    /// Rules choose a scene, so this one gets one.
    pub(super) fn rule_scene(&mut self, name: &str) {
        let scene = self.scene_for(name);
        self.s.desk.put(scene);
    }

    fn drop_profile(&mut self, name: &str) {
        self.s.profiles.retain(|p| p.name != name);
        self.s.profile.take_if(|n| n == name);
        for d in self.s.devices.values_mut() {
            d.profile.take_if(|n| n == name);
        }
    }

    /// Whether a profile keeps one of its parts, as it is now.
    fn keep_part(&mut self, name: &str, i: usize) {
        let has = self.parts_of(name);
        if i >= has.len() {
            return;
        }
        if has[i] {
            if has.iter().filter(|h| **h).count() == 1 {
                return self.say("A profile keeps at least one thing.");
            }
            if i == 0 {
                self.drop_profile(name);
            }
            if let Some(mut scene) = self.scene_named(name).cloned() {
                set_part(&mut scene, DeskScene::default(), i);
                self.s.desk.put(scene);
            }
            // Only a sound is left, which needs no scene.
            let bare = !parts(false, self.scene_named(name))[1..].contains(&true);
            if bare && self.profile_named(name).is_some() && self.s.desk.rules.iter().all(|r| r.scene != name) {
                self.s.desk.scenes.retain(|s| s.name != name);
                if self.s.desk.scene.take_if(|s| s == name).is_some() {
                    self.s.desk.home = None;
                }
            }
        } else {
            let mut only = [false; 5];
            only[i] = true;
            if i == 0 {
                self.save_profile(name);
            }
            let now = self.capture(name, only);
            if !parts(false, Some(&now))[i] {
                return self.say(if i == 3 { "No mouse whose DPI can be kept is connected." } else { "Windows names no sound devices right now." });
            }
            let mut scene = self.scene_for(name);
            set_part(&mut scene, now, i);
            let used = self.setup().as_deref() == Some(name);
            self.s.desk.put(scene);
            if used {
                self.s.desk.scene = Some(name.into());
            }
        }
        self.dirty();
        self.sync();
    }

    /// All it keeps, as it is now.
    fn renew(&mut self, name: &str) {
        let has = self.parts_of(name);
        if has[0] && self.profile_named(name).is_some() {
            self.save_profile(name);
        }
        if let Some(mut scene) = self.scene_named(name).cloned() {
            let now = self.capture(name, has);
            for i in (0..has.len()).filter(|i| has[*i] && parts(false, Some(&now))[*i]) {
                set_part(&mut scene, now.clone(), i);
            }
            self.s.desk.put(scene);
        }
        self.dirty();
        self.say(format!("“{name}” now keeps everything as it is"));
        self.sync();
    }

    fn delete_setup(&mut self, name: &str) {
        self.drop_profile(name);
        self.s.desk.remove(name);
        self.say(format!("Profile “{name}” deleted. Undo brings it back."));
        self.dirty();
        self.sync();
    }

    pub(super) fn sync_setups(&self) {
        let ui = App::get(&self.ui);
        let used = self.setup();
        put(&self.setups.rows, self.setups().into_iter().map(|name| {
            let (profile, scene) = (self.profile_named(&name), self.scene_named(&name));
            let light = profile.and_then(|p| p.light).filter(|l| l.effect != Effect::Off).map(|l| l.color);
            let color = match scene.and_then(|s| s.light) {
                Some(Paint::Color(c)) if c != RAINBOW => Some(c),
                _ => light,
            };
            let mut about: Vec<String> = vec![];
            match (profile, scene) {
                (Some(p), _) => about.push(sound_about(p)),
                (None, Some(s)) => about.extend(s.sound.as_ref().map(|p| s.profile.clone().unwrap_or_else(|| sound_about(p)))),
                _ => {}
            }
            about.extend(scene.map(super::desk::about));
            let keeps = parts(profile.is_some(), scene);
            let [r, g, b] = color.unwrap_or_default();
            ProfileRow {
                on: used.as_ref() == Some(&name),
                name: name.into(),
                about: about.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("  ·  ").into(),
                color: slint::Color::from_rgb_u8(r, g, b),
                lit: color.is_some(),
                sound: keeps[0], devices: keeps[1], lights: keeps[2], mouse: keeps[3], theme: keeps[4],
                shares: profile.is_some(),
            }
        }));
        let names: Vec<SharedString> = self.setups().iter().map(Into::into).collect();
        ui.set_profile_at(names.iter().position(|n| Some(n.as_str()) == used.as_deref()).map_or(-1, |i| i as i32));
        ui.set_profile(used.unwrap_or_default().into());
        let desk = Desk::get(&self.ui);
        if !desk.get_profiles().iter().eq(names.iter().cloned()) {
            desk.set_profiles(ModelRc::from(names.as_slice()));
        }
        let (undo, redo) = self.setups.past.can();
        ui.set_can_undo(undo);
        ui.set_can_redo(redo);
    }

    // ---------- Undo ----------

    /// The settings were saved. What was changed in the window becomes a step.
    pub(super) fn remember(&mut self) {
        let by_hand = !std::mem::take(&mut self.setups.alone) && (engine::demo() || win::in_front());
        self.setups.past.saw(&self.s, by_hand);
        let (undo, redo) = self.setups.past.can();
        let ui = App::get(&self.ui);
        ui.set_can_undo(undo);
        ui.set_can_redo(redo);
    }

    pub(super) fn step_back(&mut self, again: bool) {
        // What is not saved yet is the last step.
        self.save_now();
        let Some((new, what)) = self.setups.past.back(&self.s, again) else {
            self.say(if again { "Nothing to do again." } else { "Nothing to undo." });
            return self.sync();
        };
        let old = std::mem::replace(&mut self.s, new);
        if old.prefs.start_with_windows != self.s.prefs.start_with_windows && !engine::demo() {
            let _ = win::set_autostart(self.s.prefs.start_with_windows);
        }
        if old.prefs.language != self.s.prefs.language {
            self.speak();
        }
        if old.prefs.hide_screens != self.s.prefs.hide_screens {
            self.refresh_picker();
        }
        if old.voice != self.s.voice {
            self.voice_changed();
            self.hear(false);
        }
        self.apo_due.get_or_insert(Instant::now());
        self.send();
        let keys = |s: &Settings| (s.hotkeys.clone(), s.custom_keys.clone(), s.button_maps.clone(), s.control.shortcuts.clone(), s.control.panel_key);
        if keys(&old) != keys(&self.s) {
            let edited = self.control.edit;
            if engine::demo() { self.restart_control() } else { self.restart_hotkeys() }
            self.control.edit = edited.filter(|i| *i < self.s.control.shortcuts.len());
        }
        self.music_tick();
        self.paint(false);
        self.dirty();
        self.setups.alone = true;
        self.sync();
        self.tint();
        self.say(format!("{} · {what}", if again { "Done again" } else { "Undone" }));
    }

    /// Settings from elsewhere took their place, so the steps no longer fit.
    pub(super) fn forget_steps(&mut self) {
        self.setups.past.forget();
        self.setups.past.saw(&self.s, false);
    }

    // ---------- The search in the settings ----------

    fn search_places(&self, text: &str) {
        let text = text.trim().to_lowercase();
        let kinds: Vec<String> = self.ui.get_devices().iter().map(|d| d.kind.to_string()).collect();
        let there = |to: &str| match to.split(':').collect::<Vec<_>>()[..] {
            ["device", kind, ..] => kinds.iter().any(|k| k == kind),
            _ => true,
        };
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut hits: Vec<(u8, Place)> = App::get(&self.ui).get_places().iter().filter(|p| there(&p.to)).filter_map(|p| {
            let (name, all) = (p.name.to_lowercase(), format!("{} {} {}", p.name, p.about, p.words).to_lowercase());
            let fits = !words.is_empty() && words.iter().all(|w| all.contains(w));
            fits.then(|| (if name.starts_with(&text) { 0 } else if name.contains(&text) { 1 } else { 2 }, p))
        }).collect();
        hits.sort_by_key(|h| h.0);
        put(&self.setups.found, hits.into_iter().take(9).map(|h| h.1));
    }

    // ---------- Daily copies ----------

    fn show_copies(&mut self) {
        self.setups.copies = self.store.daily();
        let names: Vec<SharedString> = self.setups.copies.iter().filter_map(|p| {
            let name = p.file_stem()?.to_str()?.strip_prefix("settings-")?.to_string();
            Some(name.into())
        }).collect();
        App::get(&self.ui).set_copies(ModelRc::from(names.as_slice()));
    }

    pub(super) fn connect_setups(&self) {
        let ui = App::get(&self.ui);
        ui.set_profiles(ModelRc::from(self.setups.rows.clone()));
        ui.set_found_places(ModelRc::from(self.setups.found.clone()));
        macro_rules! on {
            ($name:ident($($arg:ident),*) => |$s:ident| $body:expr) => {
                ui.$name(move |$($arg),*| {
                    super::with(|$s| { $body; });
                });
            };
        }
        // `on!` for a row, by its name.
        macro_rules! row {
            ($name:ident($i:ident $(, $arg:ident)*) => |$s:ident, $n:ident| $body:expr) => {
                on!($name($i $(, $arg)*) => |$s| if let Some($n) = $s.setups().get($i.max(0) as usize).cloned() { $body })
            };
        }
        row!(on_choose_profile(i) => |s, n| s.wear_or_leave(&n));
        row!(on_keep_part(i, part) => |s, n| s.keep_part(&n, part.max(0) as usize));
        row!(on_renew_profile(i) => |s, n| s.renew(&n));
        row!(on_delete_profile(i) => |s, n| s.delete_setup(&n));
        ui.on_save_profile(|name, a, b, c, d, e| super::with(|s| s.save_setup(&name, [a, b, c, d, e])).unwrap_or(false));
        on!(on_undo() => |s| s.step_back(false));
        on!(on_redo() => |s| s.step_back(true));
        ui.on_search_places(|t| { super::with(|s| s.search_places(&t)); });
        let w = self.ui.as_weak();
        ui.on_go(move |to| if let Some(w) = w.upgrade() { go(&w, &to) });
        on!(on_look_copies() => |s| s.show_copies());
        on!(on_use_copy(i) => |s| if let Some(p) = s.setups.copies.get(i.max(0) as usize).cloned() { s.restore(p) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_shows_what_it_keeps() {
        assert_eq!(parts(true, None), [true, false, false, false, false]);
        let mut s = DeskScene { light: Some(Paint::Own), ..Default::default() };
        assert_eq!(parts(false, Some(&s)), [false, false, true, false, false]);
        let now = DeskScene { mice: [("m".to_string(), (800, 1000))].into(), output: Some(DeskDevice::default()), ..Default::default() };
        set_part(&mut s, now.clone(), 3);
        assert_eq!(parts(true, Some(&s)), [true, false, true, true, false]);
        set_part(&mut s, now, 1);
        set_part(&mut s, DeskScene::default(), 2);
        assert_eq!(parts(false, Some(&s)), [false, true, false, true, false]);
    }
}
