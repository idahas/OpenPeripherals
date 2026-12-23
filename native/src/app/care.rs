//! Looking after devices: versions, pairing, the settings of a camera, and matching another mouse.
use super::{State, engine, hub::Action, post, put, with};
use crate::{Desk, DeviceInfo, Hub};
use openperipherals::{
    hid::pair::{self, Receiver},
    model::CameraLook,
    swipe, win,
};
use slint::{Global, ModelRc, SharedString, VecModel};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};


#[derive(Default)]
pub(super) struct Runtime {
    devices: Rc<VecModel<DeviceInfo>>,
    receivers: Rc<VecModel<DeviceInfo>>,
    looks: Rc<VecModel<SharedString>>,
    found: Vec<Receiver>,
    pages: Vec<&'static str>,
    pairing: Option<Arc<AtomicBool>>,
    swipe: Option<Arc<AtomicBool>>,
    old: u32,
    dpi: Option<u16>,
}

/// The page of the maker that brings updates.
fn maker(vendor: u16) -> Option<&'static str> {
    Some(match vendor {
        0x046d => "https://www.logitechg.com/en-us/software/ghub",
        0x03f0 | 0x0951 => "https://hyperx.com/pages/ngenuity",
        0x1532 => "https://www.razer.com/synapse-4",
        0x1b1c => "https://www.corsair.com/us/en/s/icue",
        0x1038 => "https://steelseries.com/gg",
        0x2e3c => "https://he.qwertykey.eu/",
        _ => return None,
    })
}

/// Name, version and page of everything here with a maker who offers updates. Opens nothing.
fn versions() -> Vec<(String, String, &'static str)> {
    let Ok(api) = hidapi::HidApi::new() else { return vec![] };
    let mut all: Vec<(String, String, &'static str)> = vec![];
    for d in api.device_list() {
        let (Some(page), Some(name)) = (maker(d.vendor_id()), d.product_string().map(str::trim).filter(|n| !n.is_empty() && !n.contains("Driver"))) else { continue };
        let v = d.release_number();
        if !all.iter().any(|a| a.0 == name) {
            all.push((name.into(), format!("Version {:x}.{:02x}", v >> 8, v & 0xff), page));
        }
    }
    all
}

impl State {
    fn look_devices(&mut self) {
        thread::spawn(|| {
            let (versions, receivers) = (versions(), pair::list());
            post(move |s| {
                let mut all: Vec<_> = s.mice().filter(|(_, r)| !r.firmware.is_empty()).map(|(_, r)| (r.name.clone(), format!("Version {}", r.firmware), "https://www.logitechg.com/en-us/software/ghub")).collect();
                all.extend(versions);
                s.care.pages = all.iter().map(|a| a.2).collect();
                put(&s.care.devices, all.iter().map(|a| DeviceInfo { name: a.0.as_str().into(), about: a.1.as_str().into() }));
                put(&s.care.receivers, receivers.iter().map(|r| DeviceInfo {
                    name: r.name.into(),
                    about: if r.single { "Keeps one device, and forgets the old one for a new one" } else { "Remembers the devices it has" }.into(),
                }));
                s.care.found = receivers;
            });
        });
    }

    fn pair(&mut self, i: i32) {
        let ui = Hub::get(&self.ui);
        if let Some(stop) = self.care.pairing.take() {
            stop.store(true, Ordering::Relaxed);
            ui.set_pairing(-1);
            ui.set_pair_note("Stopped.".into());
            return;
        }
        let Some(r) = self.care.found.get(i as usize).cloned() else { return };
        if engine::demo() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.care.pairing = Some(stop.clone());
        ui.set_pairing(i);
        ui.set_pair_note("Hold the device close to the receiver and switch it off and on. Some have a small button for this at the bottom. It has 30 seconds.".into());
        thread::spawn(move || {
            let done = pair::run(&r, &stop);
            post(move |s| {
                // Stopped by hand, and maybe already begun anew.
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                s.care.pairing = None;
                let ui = Hub::get(&s.ui);
                ui.set_pairing(-1);
                ui.set_pair_note(match done {
                    Ok(true) => "Paired. The device can be used now.".into(),
                    Ok(false) => "No device answered. What was paired before still is.".into(),
                    Err(e) => e.into(),
                });
            });
        });
    }

    // ---------- Settings of a camera ----------

    pub(super) fn show_looks(&self) {
        let looks = self.s.cameras.get(self.ui.get_hardware_id().as_str());
        put(&self.care.looks, looks.into_iter().flatten().map(|l| SharedString::from(l.name.as_str())));
    }

    fn save_look(&mut self, name: &str) {
        let (id, name) = (self.ui.get_hardware_id().to_string(), name.trim().chars().take(30).collect::<String>());
        let values = self.hub.values.clone();
        if !id.starts_with("cam:") || name.is_empty() || values.is_empty() {
            return;
        }
        let looks = self.s.cameras.entry(id).or_default();
        match looks.iter().position(|l| l.name == name) {
            Some(i) => looks[i].values = values,
            None if looks.len() >= 6 => return self.say("Six are kept for each camera. Delete one first."),
            None => looks.push(CameraLook { name, values }),
        }
        self.dirty();
        self.show_looks();
    }

    // ---------- The same feel as another mouse ----------

    fn swipe(&mut self, which: i32) {
        if let Some(stop) = self.care.swipe.take() {
            stop.store(true, Ordering::Relaxed);
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.care.swipe = Some(stop.clone());
        let ui = Desk::get(&self.ui);
        ui.set_swiping(which);
        ui.set_match_dpi(0);
        ui.set_match_note(if which == 1 { "Now move the old mouse once from one end to the other, and stop." } else { "Now move this mouse just as far, and stop." }.into());
        thread::spawn(move || {
            let done = swipe::wait(&stop);
            post(move |s| {
                if !stop.load(Ordering::Relaxed) {
                    s.care.swipe = None;
                    s.swiped(which, done);
                }
            });
        });
    }

    fn swiped(&mut self, which: i32, done: Result<u32, String>) {
        let reading = self.mice().find(|(id, _)| *id == self.ui.get_selected_id().as_str()).map(|(_, r)| (r.dpi, r.steps.clone()));
        let ui = Desk::get(&self.ui);
        ui.set_swiping(0);
        let note = match (which, done, reading) {
            (_, Err(e), _) => e,
            (1, Ok(n), _) => {
                self.care.old = n;
                "Good. Press 2 and move this mouse just as far.".into()
            }
            (_, Ok(n), Some((dpi, can))) => {
                self.care.dpi = swipe::alike(dpi, self.care.old, n, &can);
                match self.care.dpi {
                    Some(m) if m == dpi => "Both already feel the same.".into(),
                    Some(m) => {
                        ui.set_match_dpi(m.into());
                        format!("At {m} DPI this mouse feels like the old one.")
                    }
                    None => "This mouse does not say which DPI it can do.".into(),
                }
            }
            _ => "This mouse does not answer now. Move it and try again.".into(),
        };
        ui.set_old_swipe(self.care.old as i32);
        ui.set_match_note(note.into());
    }

    pub(super) fn connect_care(&self) {
        let (ui, desk) = (Hub::get(&self.ui), Desk::get(&self.ui));
        ui.set_devices(ModelRc::from(self.care.devices.clone()));
        ui.set_receivers(ModelRc::from(self.care.receivers.clone()));
        ui.set_looks(ModelRc::from(self.care.looks.clone()));
        ui.on_look_devices(|| {
            with(State::look_devices);
        });
        ui.on_update_device(|i| {
            with(|s| {
                if let Some(p) = s.care.pages.get(i as usize) {
                    win::open(p);
                }
            });
        });
        ui.on_pair(|i| {
            with(|s| s.pair(i));
        });
        ui.on_bluetooth(|| win::open("ms-settings:bluetooth"));
        ui.on_save_look(|name| {
            with(|s| s.save_look(&name));
        });
        ui.on_wear_look(|i| {
            with(|s| {
                let look = s.s.cameras.get(s.ui.get_hardware_id().as_str()).and_then(|l| l.get(i as usize)).cloned();
                if let Some(l) = look {
                    s.job(Action::Many(l.values));
                }
            });
        });
        ui.on_delete_look(|i| {
            with(|s| {
                let id = s.ui.get_hardware_id().to_string();
                if let Some(l) = s.s.cameras.get_mut(&id).filter(|l| (i as usize) < l.len()) {
                    l.remove(i as usize);
                    s.dirty();
                    s.show_looks();
                }
            });
        });
        desk.set_match_note("".into());
        desk.on_swipe(|i| {
            with(|s| s.swipe(i));
        });
        desk.on_use_match(|| {
            with(|s| {
                let id = s.ui.get_selected_id().to_string();
                let hz = s.mice().find(|m| *m.0 == id).map(|m| m.1.hz);
                if let (Some(dpi), Some(hz)) = (s.care.dpi, hz) {
                    s.set_mouse(&id, dpi, hz);
                    Desk::get(&s.ui).set_match_dpi(0);
                    s.say(format!("Your mouse now uses {dpi} DPI."));
                }
            });
        });
    }
}
