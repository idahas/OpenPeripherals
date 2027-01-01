//! The page of the keyboard on which single keys get something to do, a colour, or a test.
use super::{
    State, engine,
    extras::{
        Job,
        keymap::{self, Ask, Does, Map, Special},
        qk,
    },
    put, shortcuts::keys, with,
};
use crate::{Extras, Studio, StudioKey};
use slint::{Color, Global, ModelRc, SharedString, VecModel};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::atomic::Ordering,
};

#[derive(Default)]
pub(super) struct Runtime {
    pub(super) acts: BTreeMap<u8, u16>,
    map: Map,
    rows: Rc<VecModel<StudioKey>>,
    found: Rc<VecModel<SharedString>>,
    offers: Vec<(String, Does)>,
    /// What the two halves of a special key will do.
    parts: [Does; 2],
    /// Keys that were seen pressed, or measured.
    tested: BTreeSet<u8>,
}

fn rgb(c: Color) -> [u8; 3] {
    [c.red(), c.green(), c.blue()]
}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgb_u8(r, g, b)
}

/// Things to do whose name fits the text. "ctrl + c" also means both together.
fn offers(text: &str) -> Vec<(String, Does)> {
    let want = text.trim().to_lowercase();
    let windows = keys::choices();
    let mut all = keymap::choices(&windows);
    if want.is_empty() {
        let first = ["Esc", "Ctrl", "Win", "Del", "Play / pause", "Volume up", "Volume down", "Mute"];
        return first.iter().filter_map(|n| all.iter().find(|a| a.0 == *n).cloned()).collect();
    }
    let both = want.replace('+', " ").split_whitespace().collect::<Vec<_>>().join(" + ");
    if let Some(c) = keys::parse(&both)
        && let Some(d) = keymap::together(c.modifiers, c.key)
    {
        return vec![(keymap::name(d), d)];
    }
    all.retain(|a| a.0.to_lowercase().contains(&want));
    // The key itself before all that only contain its letter.
    all.sort_by_key(|a| (a.0.to_lowercase() != want, !a.0.to_lowercase().starts_with(&want)));
    all.truncate(8);
    all
}

impl State {
    fn ask_keyboard(&mut self, ask: Ask, note: &str) {
        let ui = Studio::get(&self.ui);
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        ui.set_status(note.into());
        self.light_job(Job::Map(ask));
    }

    pub(super) fn on_map(&mut self, done: Result<(Map, &'static str), &'static str>) {
        let ui = Studio::get(&self.ui);
        ui.set_busy(false);
        ui.set_measuring(false);
        match done {
            Ok((map, note)) => {
                self.studio.map = map;
                ui.set_ready(true);
                ui.set_status(note.into());
            }
            Err(e) => ui.set_status(e.into()),
        }
        self.show_studio();
    }

    pub(super) fn on_measured(&mut self, keys: Vec<u8>) {
        self.studio.tested = keys.into_iter().collect();
        self.show_studio();
    }

    /// The test page is open and these keys are down.
    pub(super) fn test_keys(&mut self, down: impl Iterator<Item = u8>) {
        let ui = Studio::get(&self.ui);
        if self.ui().get_sheet() != "studio" || ui.get_tab() != 3 || ui.get_measuring() {
            return;
        }
        let before = self.studio.tested.len();
        self.studio.tested.extend(down);
        if self.studio.tested.len() != before {
            self.show_studio();
        }
    }

    fn show_studio(&self) {
        let ui = Studio::get(&self.ui);
        let (r, tab, fun) = (&self.studio, ui.get_tab(), ui.get_fun());
        let colors = keymap::colors(&self.s.key_paint);
        let mut rows = vec![];
        for (i, row) in qk::ROWS.iter().enumerate() {
            let mut x = 0.;
            for (slot, label, wide) in row.iter().copied() {
                let place = if slot == 0 { 122 } else { slot };
                rows.push(StudioKey {
                    slot: slot.into(),
                    label: label.into(),
                    does: if tab < 2 && slot != 0 { r.map.name(fun, slot) } else { String::new() }.into(),
                    x,
                    wide,
                    row: i as i32,
                    tint: color(colors[place as usize]),
                    marked: tab == 3 && r.tested.contains(&place),
                });
                x += wide;
            }
        }
        put(&r.rows, rows);
        ui.set_tested(r.tested.len() as i32);
        let slot = ui.get_selected() as u8;
        let label = qk::keys().find(|k| k.0 == slot).map_or("", |k| k.1);
        ui.set_selected_name(label.into());
        ui.set_assigned(r.map.name(fun, slot).into());
        ui.set_first(keymap::name(r.parts[0]).into());
        ui.set_second(keymap::name(r.parts[1]).into());
        let p = &self.s.key_paint;
        ui.set_base(p.base.into());
        ui.set_from(color(p.colors[0]));
        ui.set_to(color(p.colors[1]));
        put(&r.found, r.offers.iter().map(|o| SharedString::from(o.0.as_str())));
    }

    /// A key of the picture was clicked.
    fn studio_key(&mut self, slot: i32) {
        let ui = Studio::get(&self.ui);
        if ui.get_tab() == 2 {
            // Fn has a lamp too.
            let slot = if slot == 0 { 122 } else { slot as u8 };
            let brush = rgb(ui.get_brush());
            let keys = &mut self.s.key_paint.keys;
            if ui.get_erase() || keys.get(&slot) == Some(&brush) {
                keys.remove(&slot);
            } else {
                keys.insert(slot, brush);
            }
            ui.set_unsaved(true);
            self.dirty();
        } else if slot > 0 {
            ui.set_selected(slot);
            if let Some(s) = self.studio.map.special(ui.get_fun(), slot as u8) {
                match s {
                    Special::TapHold(a, b, time) => {
                        self.studio.parts = [a, b];
                        ui.set_kind(0);
                        ui.set_time(time.into());
                    }
                    Special::Depths(a, b, x, y) => {
                        self.studio.parts = [a, b];
                        ui.set_kind(1);
                        ui.set_near(x.into());
                        ui.set_far(y.into());
                    }
                    Special::Toggle(a) => {
                        self.studio.parts = [a, [0; 4]];
                        ui.set_kind(2);
                    }
                    Special::Deepest(a, b) => {
                        self.studio.parts = [a, b];
                        ui.set_kind(3);
                    }
                }
            } else {
                let own = qk::keys().find(|k| i32::from(k.0) == slot).map(|k| k.1).unwrap_or_default();
                let does = offers(own).into_iter().find(|o| o.0 == own).map_or([0; 4], |o| o.1);
                self.studio.parts = [does, [0; 4]];
            }
        }
        self.show_studio();
    }

    fn studio_pick(&mut self, i: usize) {
        let Some((name, does)) = self.studio.offers.get(i).cloned() else { return };
        let ui = Studio::get(&self.ui);
        let slot = ui.get_selected() as u8;
        if slot == 0 {
            return self.say("Click a key of the picture first.");
        }
        if ui.get_tab() == 0 {
            self.ask_keyboard(Ask::Put(ui.get_fun(), slot, does), "Saving…");
        } else if does[0] == 13 {
            self.say(format!("{name} cannot be part of a special key. Choose a single key."));
        } else {
            self.studio.parts[ui.get_part().clamp(0, 1) as usize] = does;
            ui.set_part(if ui.get_kind() == 2 { 0 } else { 1 - ui.get_part().clamp(0, 1) });
            self.show_studio();
        }
    }

    fn paint_changed(&mut self) {
        self.dirty();
        Studio::get(&self.ui).set_unsaved(true);
        self.show_studio();
    }

    pub(super) fn connect_studio(&self) {
        let ui = Studio::get(&self.ui);
        ui.set_keys(ModelRc::from(self.studio.rows.clone()));
        ui.set_found(ModelRc::from(self.studio.found.clone()));
        ui.on_opened(|| {
            with(|s| {
                let ui = Studio::get(&s.ui);
                s.studio.offers = offers("");
                s.studio.tested.clear();
                s.show_studio();
                if !ui.get_ready() {
                    s.ask_keyboard(Ask::Read, "Reading the keyboard…");
                } else {
                    ui.set_status("".into());
                }
            });
        });
        ui.on_changed_view(|| {
            with(|s| s.show_studio());
        });
        ui.on_key(|slot| {
            with(|s| s.studio_key(slot));
        });
        ui.on_search(|t| {
            with(|s| {
                s.studio.offers = offers(&t);
                s.show_studio();
            });
        });
        ui.on_pick(|i| {
            with(|s| s.studio_pick(i as usize));
        });
        ui.on_normal(|| {
            with(|s| {
                let ui = Studio::get(&s.ui);
                let slot = ui.get_selected() as u8;
                if slot != 0 {
                    s.ask_keyboard(Ask::Put(ui.get_fun(), slot, [0; 4]), "Saving…");
                }
            });
        });
        ui.on_save_special(|| {
            with(|s| {
                let ui = Studio::get(&s.ui);
                let (slot, [a, b]) = (ui.get_selected() as u8, s.studio.parts);
                if slot == 0 {
                    return s.say("Click a key of the picture first.");
                }
                let what = match ui.get_kind() {
                    0 => Special::TapHold(a, b, ui.get_time().clamp(1, 200) as u8),
                    1 => Special::Depths(a, b, ui.get_near().clamp(1, 33) as u8, ui.get_far().clamp(1, 33) as u8),
                    2 => Special::Toggle(a),
                    _ => Special::Deepest(a, b),
                };
                s.ask_keyboard(Ask::Special(ui.get_fun(), slot, what), "Saving…");
            });
        });
        ui.on_set_base(|i| {
            with(|s| {
                s.s.key_paint.base = i.clamp(0, 3) as u8;
                s.paint_changed();
            });
        });
        ui.on_set_end(|second| {
            with(|s| {
                s.s.key_paint.colors[second as usize] = rgb(Studio::get(&s.ui).get_brush());
                s.paint_changed();
            });
        });
        ui.on_clear_keys(|| {
            with(|s| {
                s.s.key_paint.keys.clear();
                s.paint_changed();
            });
        });
        ui.on_paint(|| {
            with(|s| {
                let level = Extras::get(&s.ui).get_level().max(25);
                // A choice made by hand goes before the light of the desk.
                (s.s.desk.keyboard_before, s.desk.keyboard, s.s.desk.keyboard_light) = (None, None, false);
                s.dirty();
                s.sync_desk();
                Studio::get(&s.ui).set_unsaved(false);
                Extras::get(&s.ui).set_mode(qk::LIGHT_CUSTOM as i32);
                s.ask_keyboard(Ask::Paint(keymap::colors(&s.s.key_paint), level), "Painting…");
            });
        });
        ui.on_forget_test(|| {
            with(|s| {
                s.studio.tested.clear();
                s.show_studio();
            });
        });
        ui.on_measure(|| {
            with(|s| {
                let ui = Studio::get(&s.ui);
                if ui.get_measuring() {
                    return keymap::STOP.store(true, Ordering::Relaxed);
                }
                if ui.get_busy() {
                    return;
                }
                s.studio.tested.clear();
                ui.set_measuring(!engine::demo());
                s.ask_keyboard(Ask::Calibrate, "Press every key slowly all the way down, one after the other, and let it go.");
                s.show_studio();
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_meant_comes_first() {
        let first = |t: &str| offers(t).first().map(|o| o.0.clone()).unwrap_or_default();
        assert_eq!([first("a"), first("esc"), first("ctrl"), first("vol")], ["A", "Esc", "Ctrl", "Volume up"].map(String::from));
        assert_eq!((first("ctrl + c"), first("Ctrl C")), ("Ctrl + C".into(), "Ctrl + C".into()));
        assert_eq!(offers("").len(), 8);
        assert!(offers("nothing like it").is_empty());
    }
}
