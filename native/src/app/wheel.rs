//! Two buttons together, the wheel in each program, and clicks that count twice: what the user
//! chose for every mouse, handed to `clicks.rs`.
use super::{State, post, shortcuts::TOGETHER, with};
use crate::{Wheel, WheelApp};
use openperipherals::{clicks::{self, COMBINATIONS, Wish}, engine, games, model::{Control, Turn}, win};
use slint::{Global, ModelRc};
use std::collections::BTreeMap;

/// More programs than this do not fit on the page.
const PROGRAMS: usize = 7;

/// In a game two buttons together rest: there, a button must be pressed the moment it is.
fn wish(c: &Control, combinations: Option<&BTreeMap<u8, u8>>, front: &str, game: bool) -> Wish {
    let turn = c.wheel.get(front).or_else(|| c.wheel.get("")).copied().unwrap_or_default();
    let together = combinations.filter(|_| !game && !c.paused).map_or(0, |m| {
        m.iter().filter(|(b, a)| (1..=COMBINATIONS).contains(*b) && **a != 0).fold(0, |all, (b, _)| all | 1 << (b - 1))
    });
    Wish { bounce: c.bounce, wheel: i32::from(turn.speed) * if turn.reverse { -1 } else { 1 }, together }
}

impl State {
    pub(super) fn wheel_tick(&mut self) {
        let ui = self.ui();
        if ui.get_page() == "preview" {
            self.sync_wheel();
        }
        if engine::demo() {
            return;
        }
        // Over this window the wheel does what it does everywhere.
        let own = win::in_front();
        let front = if own { "" } else { self.front() };
        clicks::want(if self.leaving { Wish::default() } else {
            wish(&self.s.control, self.s.button_maps.get(TOGETHER), front, self.in_game() && !own)
        });
    }

    pub(super) fn sync_wheel(&self) {
        let ui = Wheel::get(&self.ui);
        let c = &self.s.control;
        let at = self.wheel_at.as_str();
        let turn = c.wheel.get(at).copied().unwrap_or_default();
        let mut apps = vec![WheelApp { exe: "".into(), name: "".into() }];
        apps.extend(c.wheel.keys().filter(|k| !k.is_empty()).map(|k| WheelApp { exe: k.as_str().into(), name: games::name(k).as_str().into() }));
        let front = self.front();
        let offer = if front.is_empty() || c.wheel.contains_key(front) || apps.len() > PROGRAMS { String::new() } else { games::name(front) };
        // Only when something is new: the page is drawn again for it.
        if ui.get_chosen() != at {
            ui.set_chosen(at.into());
        }
        if !slint::Model::iter(&ui.get_apps()).eq(apps.iter().cloned()) {
            ui.set_apps(ModelRc::from(apps.as_slice()));
        }
        ui.set_offer(offer.as_str().into());
        ui.set_reverse(turn.reverse);
        ui.set_speed(turn.speed.into());
        ui.set_bounce(c.bounce.into());
        ui.set_stopped(clicks::stopped() as i32);
    }

    fn change_wheel(&mut self, f: impl FnOnce(&mut Turn)) {
        f(self.s.control.wheel.entry(self.wheel_at.clone()).or_default());
        self.wheel_changed();
    }

    fn wheel_changed(&mut self) {
        self.dirty();
        self.sync_wheel();
    }

    pub(super) fn connect_wheel(&self) {
        clicks::tell(|n| post(move |s| s.combination(n)));
        let ui = Wheel::get(&self.ui);
        ui.on_choose(|exe| {
            with(|s| {
                s.wheel_at = exe.into();
                s.sync_wheel();
            });
        });
        ui.on_add(|| {
            with(|s| {
                let exe = s.front().to_string();
                if !exe.is_empty() && s.s.control.wheel.len() <= PROGRAMS {
                    // It begins as the wheel is everywhere.
                    let like = s.s.control.wheel.get("").copied().unwrap_or_default();
                    s.s.control.wheel.entry(exe.clone()).or_insert(like);
                    s.wheel_at = exe;
                    s.wheel_changed();
                }
            });
        });
        ui.on_remove(|| {
            with(|s| {
                let exe = std::mem::take(&mut s.wheel_at);
                s.s.control.wheel.remove(&exe);
                s.wheel_changed();
            });
        });
        ui.on_set_reverse(|on| {
            with(|s| s.change_wheel(|t| t.reverse = on));
        });
        ui.on_set_speed(|v| {
            with(|s| s.change_wheel(|t| t.speed = v.clamp(25, 400) as u16));
        });
        ui.on_set_bounce(|ms| {
            with(|s| {
                s.s.control.bounce = ms.clamp(0, 200) as u16;
                s.wheel_changed();
            });
        });

    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_has_its_own_wheel_and_games_no_combinations() {
        let mut c = Control::default();
        assert_eq!(wish(&c, None, "chrome.exe", false), Wish::default());
        c.wheel.insert(String::new(), Turn { reverse: true, speed: 100 });
        c.wheel.insert("chrome.exe".into(), Turn { reverse: false, speed: 200 });
        c.bounce = 40;
        let map = BTreeMap::from([(1, 7), (2, 0), (12, 4), (13, 4)]);
        assert_eq!(wish(&c, Some(&map), "chrome.exe", false), Wish { bounce: 40, wheel: 200, together: 1 | 1 << 11 });
        assert_eq!(wish(&c, Some(&map), "game.exe", true), Wish { bounce: 40, wheel: -100, together: 0 });
        c.paused = true;
        assert_eq!(wish(&c, Some(&map), "", false).together, 0);
    }
}
