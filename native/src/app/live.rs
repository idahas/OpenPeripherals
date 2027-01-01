//! What someone presses right now, shown on the pictures of the devices. And the keyboard's
//! triggers, which can be others while a game runs.
use super::{
    State, engine,
    extras::{DEPTH, Job, LIVE, WATCH, qk},
    post, win,
};
use crate::{Extras, Gear, KeyNow};
use openperipherals::{games, model::KeysBefore};
use slint::{ComponentHandle, Global, Model, ModelRc, VecModel};
use std::{
    rc::Rc,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

/// Where each key of the pictures is, whatever language the keyboard speaks. The order is that of
/// the rows. The last one is Fn or Del.
const PLACES: [&[u16]; 5] = [
    &[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e],
    &[0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x2b],
    &[0x3a, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x1c],
    &[0x2a, 0x2c, 0x2d, 0x2e, 0x2f, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36],
    &[0x1d, 0xe05b, 0x38, 0x39, 0xe038, 0xe05d, 0xe01d, 0xe053],
];
const BUTTONS: [u16; 5] = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];
/// As far as a key goes.
const BOTTOM: f32 = 340.;
/// Programs come and go at the start of a game.
const RETRY: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Runtime {
    keys: Option<Rc<VecModel<KeyNow>>>,
    codes: Vec<u16>,
    buttons: Option<[Rc<VecModel<bool>>; 2]>,
    deepest: (usize, u16),
    /// Reused every frame, so showing the keys costs no new memory while it moves.
    now: Vec<KeyNow>,
    seen: Vec<u8>,
}

fn down(key: u16) -> bool {
    key != 0 && unsafe { GetAsyncKeyState(key.into()) } < 0
}

fn show<T: Clone + PartialEq + 'static>(list: &VecModel<T>, new: impl Iterator<Item = T>) {
    for (i, v) in new.enumerate() {
        if list.row_data(i).is_some_and(|old| old != v) {
            list.set_row_data(i, v);
        }
    }
}

impl State {
    /// Ask the keyboard only while someone can see it.
    pub(super) fn watch_keys(&self) -> bool {
        let seen = self.ui.get_keyboard_view() && self.ui.window().is_visible() && !self.leaving && win::in_front();
        let ask = seen && self.ui.get_light_kind() == super::extras::KEYBOARD && !engine::demo();
        if WATCH.swap(ask, Ordering::Relaxed) != ask && ask {
            self.light_job(Job::Look);
        }
        seen
    }

    /// Returns whether something is to be seen that fingers move.
    pub(super) fn live_tick(&mut self) -> bool {
        let (extras, gear) = (Extras::get(&self.ui), Gear::get(&self.ui));
        if self.live.keys.is_none() {
            let keys = Rc::new(VecModel::from(vec![KeyNow::default(); 61]));
            extras.set_presses(ModelRc::from(keys.clone()));
            self.live.keys = Some(keys);
            self.live.codes = PLACES.iter().flat_map(|r| r.iter()).map(|c| unsafe { MapVirtualKeyW((*c).into(), MAPVK_VSC_TO_VK_EX) } as u16).collect();
            let buttons = [(); 2].map(|_| Rc::new(VecModel::from(vec![false; 12])));
            gear.set_down(ModelRc::from(buttons[0].clone()));
            gear.set_headset_down(ModelRc::from(buttons[1].clone()));
            self.live.buttons = Some(buttons);
        }
        let front = self.ui.window().is_visible() && win::in_front();
        let keyboard = self.watch_keys();
        let live = LIVE.load(Ordering::Relaxed);
        if let Some(list) = &self.live.keys {
            let slots = qk::ROWS.iter().flat_map(|r| r.iter()).map(|k| k.0);
            let mut deepest = (0, 0);
            self.live.now.clear();
            for (i, (slot, code)) in slots.zip(&self.live.codes).enumerate() {
                let depth = if live && slot != 0 { DEPTH[slot as usize].load(Ordering::Relaxed) } else { 0 };
                if depth > deepest.1 {
                    deepest = (i, depth);
                }
                // The last key of this keyboard is Fn, which Windows never sees.
                let down = keyboard && !(live && slot == 0) && down(*code);
                self.live.now.push(KeyNow { depth: if depth > 0 { (f32::from(depth) / BOTTOM).min(1.) } else { f32::from(down) }, down });
            }
            let pressed = self.live.now[deepest.0].down && deepest.1 > 0;
            self.live.seen.clear();
            for (k, n) in qk::ROWS.iter().flat_map(|r| r.iter()).zip(&self.live.now) {
                if n.down && k.0 != 0 {
                    self.live.seen.push(k.0);
                }
            }
            show(list, self.live.now.iter().cloned());
            if extras.get_live() != live {
                extras.set_live(live);
            }
            if self.live.deepest != deepest {
                self.live.deepest = deepest;
                let name = qk::ROWS.iter().flat_map(|r| r.iter()).nth(deepest.0).map_or("", |k| k.1);
                extras.set_deepest(f32::from(deepest.1) / 100.);
                extras.set_deepest_key(if deepest.1 == 0 { "" } else { name }.into());
            }
            extras.set_deepest_down(pressed);
        }
        if !self.live.seen.is_empty() {
            let seen = std::mem::take(&mut self.live.seen);
            self.test_keys(seen.iter().copied());
            self.live.seen = seen;
        }
        if let Some([mouse, headset]) = &self.live.buttons {
            let held = |headset: bool, b: u8| self.gear.down.contains(&(headset, b));
            let looked = front && self.ui.get_mouse_shape();
            show(mouse, (0..12).map(|b| looked && (held(false, b) || b > 0 && BUTTONS.get(b as usize - 1).is_some_and(|k| down(*k)))));
            show(headset, (0..12).map(|b| held(true, b)));
        }
        front && (keyboard || self.ui.get_mouse_shape())
    }

    // ---------- The triggers of a game ----------

    /// The keyboard here is one whose triggers can be set.
    pub(super) fn trigger_board(&self) -> bool {
        self.usb.iter().any(|d| d.kind == "Keyboard" && d.name == "QK61HE-AL")
    }

    pub(super) fn game_plan(&self, exe: &str) -> u8 {
        self.s.control.game_keys.get(exe).copied().unwrap_or(games::forbids_socd(exe) as u8)
    }

    pub(super) fn next_game_keys(&mut self, i: usize) {
        let Some(exe) = self.s.control.known_games.get(i).cloned() else { return };
        let next = (self.game_plan(&exe) + 1) % 4;
        self.s.control.game_keys.insert(exe.clone(), next);
        self.control.keys_next = None;
        self.dirty();
        self.sync_tools();
        if games::forbids_socd(&exe) && next == 0 {
            self.say(format!("{} can kick or ban you for SOCD. Now you have to switch it off yourself.", games::name(&exe)));
        }
    }

    /// The game that runs and wants other triggers. One that forbids things goes first.
    fn game_wish(&self) -> Option<(String, u8)> {
        // Where SOCD is forbidden it stays off as long as the game runs at all.
        let front = self.s.control.front_only;
        let runs = |g: &&str| self.desk.facts.apps.contains(*g) && (!front || games::forbids_socd(g) || self.front() == *g);
        let known = self.s.control.known_games.iter().map(String::as_str);
        games::FORBID.into_iter().chain(known).filter(runs).map(|g| (g.to_string(), self.game_plan(g))).find(|(_, plan)| *plan != 0)
    }

    pub(super) fn game_keys_tick(&mut self, now: Instant) {
        if engine::demo() || self.control.keys_busy || !self.trigger_board() || self.control.keys_next.is_some_and(|t| t > now) {
            return;
        }
        let wish = self.game_wish();
        let t = &self.s.triggers;
        if t.game == wish && (wish.is_some() || t.before.is_none()) {
            return;
        }
        self.control.keys_busy = true;
        let job = Job::Game(wish, t.before.clone(), t.rapid.unwrap_or((10, 3)), self.trigger_keys());
        self.light_job(job);
    }

    pub(super) fn on_game_keys(&mut self, wish: Option<(String, u8)>, before: Option<KeysBefore>, result: Result<bool, &'static str>) {
        self.control.keys_busy = false;
        let was = std::mem::replace(&mut self.s.triggers.before, before);
        let game = |w: &Option<(String, u8)>| w.as_ref().map(|w| games::name(&w.0)).unwrap_or_default();
        match result {
            Ok(changed) => {
                (self.control.keys_failed, self.control.keys_next) = (0, None);
                let socd = self.s.triggers.before.as_ref().is_some_and(|b| b.socd);
                match &wish {
                    Some((_, 1)) if socd => self.pop(format!("SOCD is off for {}", game(&wish)), true),
                    Some((_, plan)) if *plan > 1 => self.pop(format!("Keys set for {}", game(&wish)), true),
                    None if changed && was.is_some() => self.pop("Your keys are as before", false),
                    _ => {}
                }
                self.s.triggers.game = wish;
            }
            Err(e) => {
                self.s.triggers.game = None;
                self.control.keys_failed += 1;
                self.control.keys_next = Some(Instant::now() + RETRY * self.control.keys_failed.min(12));
                if self.control.keys_failed == 1 {
                    let what = if wish.is_some() { format!("The keyboard could not be set for {}. SOCD may still be on", game(&wish)) } else { "Your keys could not be put back yet".into() };
                    self.pop(what.clone(), true);
                    self.say(format!("{what}. {e}"));
                }
            }
        }
        self.dirty();
        if self.ui.get_trigger_view() {
            post(|s| s.show_extras(super::extras::qk::View::Triggers));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_of_the_picture_has_a_place() {
        assert!(PLACES.iter().zip(qk::ROWS).all(|(a, b)| a.len() == b.len()));
        let code = |row: usize, name: &str| {
            let i = qk::ROWS[row].iter().position(|k| k.1 == name).unwrap();
            unsafe { MapVirtualKeyW(PLACES[row][i].into(), MAPVK_VSC_TO_VK_EX) as u16 }
        };
        assert_eq!((code(4, "Space"), code(1, "Tab"), code(2, "Enter")), (VK_SPACE, VK_TAB, VK_RETURN));
        assert_eq!((code(4, "Win"), code(4, "Menu")), (VK_LWIN, VK_APPS));
    }
}
