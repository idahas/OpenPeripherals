use super::{State, post, with};
use crate::{HardwareRow, Hub, Port};
use openperipherals::{
    discovery::Device,
    hardware::{self, camera, display, native, openrgb, pad},
};
use slint::{ComponentHandle, Global, ModelRc};
use std::{
    sync::mpsc::{self, Sender},
    time::{Duration, Instant},
};

enum Action {
    Read,
    Set(i32, i32, bool),
    Light([u8; 3], bool, u8),
    Rumble,
}
#[derive(Default)]
pub(super) struct Runtime {
    pub devices: Vec<Device>,
    selected: String,
    serial: u64,
    next: Option<Instant>,
    scanning: bool,
    tx: Option<Sender<(String, u64, Action)>>,
}
fn rows(values: Vec<hardware::Control>) -> ModelRc<HardwareRow> {
    let items = values
        .into_iter()
        .map(|r| {
            let ports = r
                .options
                .into_iter()
                .map(|(value, label)| Port {
                    value,
                    label: label.into(),
                })
                .collect::<Vec<_>>();
            HardwareRow {
                key: r.key,
                title: r.title.into(),
                low: r.low,
                high: r.high,
                value: r.value,
                step: r.step,
                automatic: r.auto,
                switchable: r.switchable,
                ports: ports.as_slice().into(),
            }
        })
        .collect::<Vec<_>>();
    items.as_slice().into()
}
fn execute(id: &str, job: Action) -> Result<(Vec<hardware::Control>, &'static str), String> {
    match job {
        Action::Light(color, cycle, level) => {
            if id.starts_with("native:") {
                native::set(id, color, cycle, level)?
            } else if id.starts_with("orgb:") {
                openrgb::set(id, color, cycle, level)?
            } else {
                return Err("Select an RGB device.".into());
            }
            Ok((vec![], "Lighting command sent."))
        }
        Action::Rumble => {
            let slot = id
                .strip_prefix("pad:")
                .and_then(|v| v.parse().ok())
                .ok_or("Select a controller.")?;
            pad::rumble(slot)?;
            Ok((vec![], "Vibration test finished."))
        }
        Action::Read | Action::Set(..) => {
            let write = match job {
                Action::Set(k, v, a) => Some((k, v, a)),
                _ => None,
            };
            let values = if id.starts_with("ddc:") {
                display::controls(id, write.map(|(k, v, _)| (k, v)))?
            } else if id.starts_with("cam:") {
                camera::controls(id, write)?
            } else {
                return Ok((vec![], ""));
            };
            Ok((
                values,
                match write {
                    Some((96, _, _)) => "Input switch sent. Refresh after reconnecting.",
                    Some(_) => "Read back from device.",
                    None => "",
                },
            ))
        }
    }
}
fn com(f: impl FnOnce()) {
    use windows::Win32::System::Com::*;
    let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    f();
    if ok {
        unsafe { CoUninitialize() }
    }
}
impl State {
    pub(super) fn connect_hub(&mut self) {
        let (tx, rx) = mpsc::channel::<(String, u64, Action)>();
        self.hub.tx = Some(tx);
        std::thread::spawn(move || {
            com(|| {
                for (id, serial, job) in rx {
                    let result = execute(&id, job);
                    post(move |s| {
                        if serial != s.hub.serial || id != s.ui.get_hardware_id().as_str() {
                            return;
                        }
                        let p = Hub::get(&s.ui);
                        p.set_busy(false);
                        match result {
                            Ok((values, note)) => {
                                p.set_rows(rows(values));
                                p.set_status(note.into())
                            }
                            Err(message) => p.set_status(message.into()),
                        }
                    });
                }
            })
        });
        let p = Hub::get(&self.ui);
        p.on_write(|k, v, a| {
            with(|s| s.job(Action::Set(k, v, a)));
        });
        p.on_refresh(|| {
            with(|s| {
                s.hub.next = None;
                s.job(Action::Read);
            });
        });
        p.on_rumble(|| {
            with(|s| s.job(Action::Rumble));
        });
        p.on_light(|c, cycle, level| {
            with(|s| {
                s.job(Action::Light(
                    [c.red(), c.green(), c.blue()],
                    cycle,
                    level.clamp(0, 100) as u8,
                ))
            });
        });
        p.on_configure(|hide, enabled| {
            with(|s| {
                s.s.prefs.hide_screens = hide;
                s.s.prefs.openrgb = enabled;
                s.hub.next = None;
                if !enabled {
                    Hub::get(&s.ui).set_rgb_count(0);
                    s.hub.devices.retain(|d| !d.id.starts_with("orgb:"))
                }
                s.refresh_picker();
                s.dirty();
                s.sync();
            });
        });
    }
    fn job(&mut self, job: Action) {
        let id = self.ui.get_hardware_id().to_string();
        if id.is_empty() || id != self.hub.selected || openperipherals::engine::demo() {
            return;
        }
        let panel = Hub::get(&self.ui);
        if panel.get_busy() {
            return;
        }
        self.hub.serial = self.hub.serial.wrapping_add(1);
        if self
            .hub
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send((id, self.hub.serial, job)).is_ok())
        {
            panel.set_busy(true);
            panel.set_status("Checking device…".into());
        }
    }
    pub(super) fn hub_tick(&mut self) {
        if openperipherals::engine::demo() {
            return;
        }
        let now = Instant::now();
        if !self.hub.scanning && self.hub.next.is_none_or(|t| t <= now) {
            self.hub.next = Some(now + Duration::from_secs(8));
            self.hub.scanning = true;
            let rgb = self.s.prefs.openrgb;
            std::thread::spawn(move || {
                com(|| {
                    let mut devices = display::list();
                    devices.extend(camera::list());
                    devices.extend(pad::list());
                    devices.extend(native::list());
                    if rgb {
                        devices.extend(openrgb::list());
                    }
                    post(move |s| {
                        s.hub.scanning = false;
                        if rgb != s.s.prefs.openrgb {
                            return;
                        }
                        Hub::get(&s.ui).set_rgb_count(
                            devices.iter().filter(|d| d.id.starts_with("orgb:")).count() as i32,
                        );
                        if s.hub.devices != devices {
                            s.hub.devices = devices;
                            s.refresh_picker();
                        }
                    });
                })
            });
        }
        let id = self.ui.get_hardware_id().to_string();
        let p = Hub::get(&self.ui);
        if self.hub.selected != id {
            self.hub.selected = id.clone();
            self.hub.serial = self.hub.serial.wrapping_add(1);
            p.set_rows(ModelRc::default());
            p.set_busy(false);
            p.set_status("".into());
            p.set_pad_note("".into());
            if id.starts_with("cam:") || id.starts_with("ddc:") {
                self.job(Action::Read);
                return;
            }
        }
        if self.ui.window().is_visible()
            && let Some(i) = id.strip_prefix("pad:").and_then(|v| v.parse().ok())
        {
            let (axes, note) = pad::read(i).unwrap_or(([0.; 6], "Controller disconnected".into()));
            p.set_axes(axes.as_slice().into());
            p.set_pad_note(note.into());
        }
    }
}
