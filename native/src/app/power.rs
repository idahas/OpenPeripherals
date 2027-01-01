//! The page with what every battery did over the last days.
use super::{State, engine, post, win, with};
use crate::{BatteryMark, BatteryPoint, BatteryRow, Power};
use openperipherals::history::{self, DAY, History};
use slint::{ComponentHandle, Global, ModelRc, VecModel};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

const MINUTE: Duration = Duration::from_secs(60);
/// Written to the disk this often while something changes.
const SAVE: Duration = Duration::from_secs(600);
/// The picture of one battery, as in power.slint.
const SIZE: (f32, f32) = (600., 60.);

#[derive(Default)]
pub(super) struct Runtime {
    history: Option<History>,
    look: Option<Instant>,
    saved: Option<Instant>,
    new: bool,
    week: bool,
    /// The devices of the rows, and when they were drawn.
    ids: Vec<String>,
    drawn: u32,
    rows: Rc<VecModel<BatteryRow>>,
}

impl State {
    fn span(&self) -> u32 {
        if self.power.week { 7 * DAY } else { DAY }
    }

    /// Once a minute: write down every battery.
    pub(super) fn power_tick(&mut self) {
        let now = Instant::now();
        if self.leaving || self.power.look.is_some_and(|t| now - t < MINUTE) {
            return;
        }
        self.power.look = Some(now);
        let at = history::now();
        let mut all = self.power.history.take().unwrap_or_else(|| if engine::demo() { pretend(at) } else { History::load(self.store.dir()) });
        for (id, (level, charging)) in self.battery_levels() {
            let (id, name, icon) = self.battery_owner(id);
            all.add(&id, (&name, icon), level, charging, at);
            self.power.new = true;
        }
        self.power.history = Some(all);
        self.keep_history(false);
        if self.ui.window().is_visible() && self.ui().get_sheet() == "batteries" {
            self.show_batteries();
        }
    }

    pub(super) fn keep_history(&mut self, end: bool) {
        let now = Instant::now();
        let p = &mut self.power;
        if engine::demo() || !p.new || !end && p.saved.is_some_and(|t| now - t < SAVE) {
            return;
        }
        p.saved = Some(now);
        // Another program may hold the file. The next time writes all of it.
        if let Some(h) = &p.history && h.save(self.store.dir()).is_ok() {
            p.new = false;
        }
    }

    /// What a battery is kept under, its name and its picture.
    fn battery_owner(&self, id: String) -> (String, String, &'static str) {
        if id.is_empty() {
            return (format!("headset:{}", self.key), self.name.clone().unwrap_or_default(), "headset");
        }
        if crate::Inzone::get(&self.ui).get_id() == id.as_str() {
            return (id, "INZONE H9 II".into(), "headset");
        }
        if let Some((d, _)) = self.bluetooth.iter().find(|(d, _)| d.id == id) {
            let icon = match d.kind { "Keyboard" => "keyboard", "Mouse" => "mouse", "Controller" => "controller", "Headset" => "headset", "Headphones" => "headphones", "Speakers" => "speakers", _ => "battery" };
            return (id, d.name.clone(), icon);
        }
        let name = self.mice().find(|m| *m.0 == id).map(|m| m.1.name.clone()).unwrap_or_default();
        (id, name, "mouse")
    }

    fn show_batteries(&mut self) {
        let now = history::now();
        let span = self.span();
        let left = self.battery_left();
        let here: Vec<(String, String)> = self.battery_levels().into_keys().map(|id| (self.battery_owner(id.clone()).0, left.get(&id).cloned().unwrap_or_default())).collect();
        let Some(h) = &self.power.history else { return };
        let mut rows: Vec<(String, BatteryRow)> = h.tracks.iter().filter_map(|(id, t)| {
            let (seen, level, charging) = t.last()?;
            let there = here.iter().find(|(i, _)| i == id);
            if there.is_none() && seen + span < now {
                return None;
            }
            let d = t.draw(now, span, SIZE);
            Some((id.clone(), BatteryRow {
                name: t.name.as_str().into(),
                icon: t.icon.as_str().into(),
                level: level.into(),
                here: there.is_some(),
                charging: charging && there.is_some(),
                left: there.map(|t| t.1.as_str()).unwrap_or_default().into(),
                line: d.line.into(),
                area: d.area.into(),
                charged: d.charging.into(),
            }))
        }).collect();
        // Those that are on come first.
        rows.sort_by_key(|(_, r)| (!r.here, r.name.clone()));
        let p = &mut self.power;
        p.drawn = now;
        p.ids = rows.iter().map(|r| r.0.clone()).collect();
        p.rows.set_vec(rows.into_iter().map(|r| r.1).collect::<Vec<_>>());
        let ui = Power::get(&self.ui);
        ui.set_rows(p.rows.clone().into());
        ui.set_week(p.week);
        let marks: Vec<BatteryMark> = history::marks(now, span, win::local_offset()).into_iter().map(|(x, t)| BatteryMark { x, text: if span > DAY { "".into() } else { clock(t) }, day: history::weekday(t) }).collect();
        ui.set_marks(ModelRc::from(marks.as_slice()));
    }

    fn battery_at(&self, row: i32, x: f32) -> Option<BatteryPoint> {
        let t = self.power.history.as_ref()?.tracks.get(self.power.ids.get(row as usize)?)?;
        let minute = self.power.drawn.saturating_sub(self.span()) + (x.clamp(0., 1.) * self.span() as f32) as u32;
        let local = (minute as i32 + win::local_offset()).max(0) as u32;
        let (level, charging) = t.at(minute).map_or((-1, false), |(l, c)| (l.into(), c));
        Some(BatteryPoint { text: clock(local), day: history::weekday(local), level, charging })
    }

    pub(super) fn connect_power(&self) {
        let ui = Power::get(&self.ui);
        ui.on_look(|week| {
            // Asked for while the page is being made.
            post(move |s| {
                s.power.week = week;
                s.show_batteries();
            });
        });
        ui.on_at(|row, x| with(|s| s.battery_at(row, x)).flatten().unwrap_or_default());
        ui.on_export(|| {
            with(|s| {
                let Some(h) = &s.power.history else { return };
                let text = h.csv(win::local_offset());
                State::pick("Export battery history", Some("battery-history".into()), ("CSV", "csv"), move |s, path| {
                    s.written(path, text);
                });
            });
        });
        ui.on_clear(|| {
            with(|s| {
                s.power.history = Some(History::default());
                s.power.new = true;
                s.keep_history(true);
                s.show_batteries();
                s.say("Battery history cleared.");
            });
        });
    }
}

fn clock(minute: u32) -> slint::SharedString {
    openperipherals::desk::clock((minute % DAY) as u16).into()
}

/// Something to look at without real devices.
fn pretend(now: u32) -> History {
    let mut h = History::default();
    for m in (0..7 * DAY).step_by(5) {
        let (t, hour) = (now - 7 * DAY + m, m / 60 % 24);
        let part = |every: u32, shift: u32| ((m + shift) % every) as f32 / every as f32;
        if hour > 7 {
            let p = part(2 * DAY, 400);
            h.add("mouse", ("Pretend mouse", "mouse"), if p > 0.9 { 20. + (p - 0.9) * 800. } else { 100. - p * 88. } as u8, p > 0.9, t);
        }
        if hour > 14 {
            let p = part(3 * DAY, 2000);
            h.add("pad", ("Pretend keyboard", "keyboard"), (90. - p * 75.) as u8, false, t);
        }
    }
    h
}
