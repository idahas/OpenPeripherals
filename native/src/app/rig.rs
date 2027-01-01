//! The lights of every other device: one thread keeps them moving, so that a slow one never holds
//! up the window.
use super::{State, engine, extras, post};
use openperipherals::{
    hardware::{self, rgb::Rig},
    model::Light,
};
use std::{
    sync::{
        OnceLock,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

/// After a device came, all of its doors open within this time.
const SETTLE: Duration = Duration::from_millis(900);
/// How often to look for one that did not answer.
const RETRY: Duration = Duration::from_secs(20);

pub(super) enum Job {
    /// The own light of one device, or whatever it does by itself.
    Choose(String, Option<Light>),
    /// A light for all but some, or their own again.
    Paint(Option<Light>, Vec<String>),
    /// How bright each device shows the light of the desk.
    Dim(std::collections::BTreeMap<String, u8>),
    /// A colour for this moment.
    Pulse([u8; 3], Vec<String>),
    /// Every light off for now, or as it was again.
    Dark(bool),
    /// Something was plugged in or out.
    Look,
    /// The app ends. Whatever moves is handed back to the device.
    Rest(Sender<()>),
}

static DOOR: OnceLock<Sender<Job>> = OnceLock::new();

/// Windows says when a device with reports comes or goes, so nobody has to keep looking.
fn watch(tx: Sender<Job>) {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    unsafe extern "system" fn changed(_: HCMNOTIFICATION, _: *const core::ffi::c_void, _: CM_NOTIFY_ACTION, _: *const CM_NOTIFY_EVENT_DATA, _: u32) -> u32 {
        if let Some(t) = DOOR.get() {
            let _ = t.send(Job::Look);
        }
        0
    }
    if DOOR.set(tx).is_err() {
        return;
    }
    let mut filter: CM_NOTIFY_FILTER = unsafe { std::mem::zeroed() };
    filter.cbSize = size_of::<CM_NOTIFY_FILTER>() as u32;
    filter.FilterType = CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE;
    // Everything that speaks HID.
    filter.u.DeviceInterface.ClassGuid = windows_sys::core::GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
    let mut handle = std::ptr::null_mut();
    // SAFETY: the filter is complete, and the callback and its channel live as long as the app.
    unsafe { CM_Register_Notification(&filter, std::ptr::null(), Some(changed), &mut handle) };
}

fn work(rx: Receiver<Job>) {
    let mut rig = Rig::default();
    let mut look = Some(Instant::now());
    let mut lights = Duration::from_secs(3600);
    loop {
        let wait = look.map_or(lights, |t| lights.min(t.saturating_duration_since(Instant::now())));
        let before = Instant::now();
        let mut job = match rx.recv_timeout(wait) {
            Ok(j) => Some(j),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // The computer slept, and the devices have forgotten.
        if before.elapsed() > wait + Duration::from_secs(10) {
            rig.renew();
        }
        // Take all that waits, so that only the last colour counts.
        while let Some(j) = job {
            match j {
                Job::Choose(id, light) => rig.choose(&id, light),
                Job::Paint(light, not) => rig.paint(light, not),
                Job::Dim(levels) => rig.dim(levels),
                Job::Pulse(color, not) => rig.pulse(color, not),
                Job::Dark(on) => rig.dark(on),
                Job::Look => look = Some(Instant::now() + SETTLE),
                Job::Rest(done) => {
                    rig.rest();
                    let _ = done.send(());
                    return;
                }
            }
            job = rx.try_recv().ok();
        }
        if look.is_some_and(|t| t <= Instant::now()) {
            let changed = rig.scan();
            look = rig.retry().then(|| Instant::now() + RETRY);
            if changed {
                let list = rig.list();
                post(move |s| s.rig_found(list));
            }
        }
        let (rest, lost) = rig.step();
        lights = rest;
        if lost {
            look = Some(look.map_or(Instant::now() + SETTLE, |t| t.min(Instant::now() + SETTLE)));
        }
    }
}

impl State {
    pub(super) fn connect_rig(&mut self) -> Sender<Job> {
        let (tx, rx) = channel();
        for (id, light) in self.s.lamps.iter().filter(|(id, _)| id.starts_with("rgb:")) {
            let _ = tx.send(Job::Choose(id.clone(), Some(*light)));
        }
        let _ = tx.send(Job::Dim(self.s.desk.levels.clone()));
        if engine::demo() {
            #[cfg(debug_assertions)]
            self.rig_found(Rig::pretend());
            std::thread::spawn(move || {
                for job in rx {
                    if let Job::Rest(done) = job {
                        let _ = done.send(());
                    }
                }
            });
        } else {
            watch(tx.clone());
            std::thread::spawn(move || work(rx));
        }
        tx
    }

    pub(super) fn rig_job(&self, job: Job) {
        if let Some(t) = &self.desk.rig {
            let _ = t.send(job);
        }
    }

    /// Devices that Windows already lists as a mouse or a keyboard get their lights there.
    fn rig_found(&mut self, list: Vec<hardware::rgb::Found>) {
        self.hub.homes = list.iter().filter_map(|f| Some((f.id.clone(), f.home.clone()?))).collect();
        self.hub.lights = list.into_iter().map(|f| hardware::device(f.id, "RGB", f.name)).collect();
        self.refresh_picker();
    }

    pub(super) fn rest_rig(&self) {
        let (tx, rx) = channel();
        self.rig_job(Job::Rest(tx));
        let _ = rx.recv_timeout(Duration::from_millis(800));
    }

    /// The page of a device with lights was opened.
    pub(super) fn show_rig(&self) {
        if self.ui.get_light_kind() == extras::RGB {
            self.show_extras(super::extras::qk::View::Light);
        }
    }
}
