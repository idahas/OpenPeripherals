use super::deep_focus::Focus;
use super::{
    State, engine, post,
    sony_audio::{Audio, Curve},
    with,
};
use crate::Inzone;
use openperipherals::{
    autoeq, eq,
    hid::inzone::{Receiver, Status},
    setup, store,
};
use slint::{Global, Model, SharedString};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering::Relaxed},
};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};
const TIMES: [u8; 6] = [0, 5, 15, 30, 60, 180];

#[derive(Default)]
pub(super) struct Panel {
    volume: Arc<AtomicU8>,
    worker: Option<thread::JoinHandle<()>>,
    tx: Option<Sender<(String, u8)>>,
    audio: Option<Audio>,
    draft: Curve,
    profiles: Vec<(String, Curve)>,
    previous: Option<Curve>,
    alternate: Option<Curve>,
    downloads: std::collections::HashMap<String, [i32; 10]>,
    index: Vec<autoeq::Entry>,
    hits: Vec<autoeq::Entry>,
    request: Option<std::sync::Arc<()>>,
}
impl Panel {
    fn shutdown(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn file() -> PathBuf {
    store::default_dir().join("inzone-profiles.json")
}
fn current(s: &Status, k: &str) -> u8 {
    match k {
        "volume" => s.volume,
        "balance" => s.balance,
        "ambient" => s.ambient,
        "focus" => s.focus as u8,
        "mode" => s.mode,
        "startup" => s.startup,
        "bluetooth" => s.bluetooth,
        "language" => s.language,
        "alerts" => s.alerts as u8,
        "timer" => s.timer,
        "cycle" => s.cycle[0] | (s.cycle[1] << 1) | (s.cycle[2] << 2),
        _ => 255,
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
struct Noise {
    mode: u8,
    level: u8,
    voice: bool,
}
impl Noise {
    fn read(s: &Status) -> Self {
        Self {
            mode: s.mode,
            level: s.ambient,
            voice: s.focus,
        }
    }
    fn quick(value: u8, saved: Option<Self>) -> Option<Self> {
        match value {
            0 => saved,
            1 | 2 => Some(Self {
                mode: 2,
                level: 20,
                voice: value == 2,
            }),
            _ => None,
        }
    }
}
fn set_mode(d: &mut Receiver, s: &Status, mode: u8) -> bool {
    if s.mode == mode {
        return true;
    }
    if !d.change("mode", mode, s) {
        return false;
    }
    (0..3).any(|_| {
        thread::sleep(Duration::from_millis(140));
        d.read().is_some_and(|r| r.mode == mode)
    })
}
fn stop_focus(d: &mut Receiver, focus: &mut Option<Focus>) -> bool {
    let Some(active) = focus.take() else {
        return true;
    };
    let previous = active.previous;
    drop(active);
    // Respect a manual NC/AMB button press during playback.
    let Some(s) = d.read().or_else(|| d.read()) else {
        return false;
    };
    s.mode != 1 || set_mode(d, &s, previous)
}
fn worker(id: String, rx: mpsc::Receiver<(String, u8)>, volume: Arc<AtomicU8>) {
    let mut focus: Option<Focus> = None;
    let mut device = None;
    let mut state: Option<Status> = None;
    let mut version = String::new();
    let mut pending: Option<(String, u8)> = None;
    let mut saved_noise = None;
    loop {
        if device.is_none() {
            device = Receiver::open();
        }
        let mut failed = false;
        let mut audio_error = false;
        let mut requested_noise = None;
        if let Some(d) = device.as_mut() {
            if focus.as_ref().is_some_and(Focus::failed) {
                failed = !stop_focus(d, &mut focus);
                audio_error = true;
            }
            if let Some((key, value)) = pending.as_ref() {
                if key == "deep" {
                    if *value == 0 {
                        failed = !stop_focus(d, &mut focus);
                    } else if focus.is_none() {
                        if let Some(before) = d.read() {
                            if set_mode(d, &before, 1) {
                                focus = Focus::start(&id, volume.clone(), before.mode);
                                audio_error = focus.is_none();
                            } else {
                                failed = true;
                            }
                            if focus.is_none()
                                && before.mode != 1
                                && let Some(s) = d.read()
                                && s.mode == 1
                            {
                                failed |= !set_mode(d, &s, before.mode);
                            }
                        } else {
                            failed = true;
                        }
                    }
                    pending = None;
                } else if focus.is_some() && matches!(key.as_str(), "listen" | "mode") {
                    failed = !stop_focus(d, &mut focus);
                    state = d.read();
                }
            }
            if let Some((ref k, v)) = pending {
                if let Some(ref s) = state {
                    failed = if k == "listen" {
                        requested_noise = Noise::quick(v, saved_noise);
                        if let Some(target) = requested_noise {
                            if v != 0 {
                                saved_noise.get_or_insert(Noise::read(s));
                            }
                            // Mode, ambient level and voice focus share one receiver report.
                            let mut next = s.clone();
                            next.ambient = target.level;
                            next.focus = target.voice;
                            !d.change("mode", target.mode, &next)
                        } else {
                            true
                        }
                    } else {
                        !d.change(k, v, s)
                    };
                    thread::sleep(Duration::from_millis(140))
                } else {
                    failed = true
                }
            }
            state = d.read().or_else(|| d.read());
            if state.as_ref().is_none_or(|s| s.mode != 1) {
                focus.take();
            }
            if state.is_some() && version.is_empty() {
                version = d.firmware().unwrap_or_default()
            }
            if state.is_none() {
                device = None;
                version.clear()
            }
        }
        if let Some((ref k, v)) = pending {
            if k == "listen" {
                failed |= state.is_none() || state.as_ref().map(Noise::read) != requested_noise;
                if !failed && v == 0 {
                    saved_noise = None;
                }
            } else {
                failed |= state.as_ref().is_none_or(|s| current(s, k) != v)
            }
        }
        let can_return = saved_noise.is_some();
        let active = focus.is_some();
        let (report, fw, target) = (state.clone(), version.clone(), id.clone());
        post(move |s| {
            let u = Inzone::get(&s.ui);
            if u.get_id() != target.as_str() {
                return;
            }
            let old = (u.get_online(), u.get_battery(), u.get_charging());
            u.set_checking(false);
            u.set_deep(active);
            u.set_can_return(can_return);
            u.set_online(report.is_some());
            if let Some(r) = report {
                u.set_battery(r.battery.into());
                u.set_charging(r.charging);
                u.set_volume(r.volume.into());
                u.set_balance(r.balance.into());
                u.set_mode(r.mode.into());
                u.set_ambient(r.ambient.into());
                u.set_focus_voice(r.focus);
                u.set_cycle(current(&r, "cycle").into());
                u.set_startup(r.startup.into());
                u.set_bluetooth(r.bluetooth.into());
                u.set_bt(
                    if r.connected {
                        "Connected"
                    } else if r.bt_on {
                        "On"
                    } else {
                        "Off"
                    }
                    .into(),
                );
                u.set_language(r.language.into());
                u.set_alerts(r.alerts);
                u.set_firmware(fw.into());
                u.set_timer(
                    TIMES
                        .iter()
                        .position(|v| *v == r.timer)
                        .map_or(-1, |i| i as i32),
                );
            }
            if old != (u.get_online(), u.get_battery(), u.get_charging()) {
                s.sync()
            }
            if audio_error {
                s.say("Deep Focus stopped. Check the H9 II Game output.")
            } else if failed {
                s.say("The headset did not confirm the change. Check the connection and try again.")
            }
        });
        pending = match rx.recv_timeout(if active {
            Duration::from_millis(650)
        } else {
            Duration::from_secs(3)
        }) {
            Err(RecvTimeoutError::Disconnected) => {
                if let Some(d) = device.as_mut() {
                    stop_focus(d, &mut focus);
                }
                break;
            }
            Err(RecvTimeoutError::Timeout) => None,
            Ok(cmd) => Some(cmd),
        };
    }
}
impl State {
    pub(super) fn stop_inzone(&mut self) {
        self.sony.shutdown();
    }
    pub(super) fn connect_inzone(&mut self) {
        let u = Inzone::get(&self.ui);
        u.on_change(|k, v| {
            with(|s| {
                let Ok(mut v) = u8::try_from(v) else { return };
                if k == "brown" {
                    s.sony.volume.store(v.min(100), Relaxed);
                    return;
                }
                if k == "timer" {
                    let Some(&t) = TIMES.get(v as usize) else {
                        return;
                    };
                    v = t
                }
                if let Some(tx) = &s.sony.tx {
                    let _ = tx.send((k.to_string(), v));
                }
            });
        });
        u.on_edit(|k, v| {
            with(|s| s.sony_edit(&k, v));
        });
        u.on_search(|q| {
            with(|s| s.sony_search(&q));
        });
        u.on_save(|name| {
            with(|s| s.sony_save(name.trim()));
        });
        u.on_setup_game(|| {
            with(|s| {
                let id = Inzone::get(&s.ui).get_id();
                let Some(on) = s
                    .windows
                    .as_ref()
                    .and_then(|w| {
                        w.outputs
                            .iter()
                            .find(|d| d.id == id.as_str() && setup::inzone_game(d))
                    })
                    .cloned()
                else {
                    return s.say("Connect the H9 II receiver in PC mode.");
                };
                s.install(setup::Wanted {
                    on: Some(on),
                    ..Default::default()
                });
            });
        });
    }
    pub(super) fn inzone_audio(&mut self, initial: bool) {
        if engine::demo() {
            return;
        }
        let u = Inzone::get(&self.ui);
        let id = self
            .windows
            .as_ref()
            .and_then(|w| {
                w.outputs
                    .iter()
                    .find(|d| crate::picker::is_inzone(&d.label()))
            })
            .map(|d| d.id.clone())
            .unwrap_or_default();
        if id == u.get_id().as_str() {
            return;
        }
        u.set_id(id.as_str().into());
        u.set_online(false);
        u.set_driver(false);
        self.sony.shutdown();
        self.sony = Default::default();
        u.set_deep(false);
        self.sony.volume.store(u.get_brown_volume() as u8, Relaxed);
        u.set_browsing(false);
        u.set_can_restore(false);
        u.set_can_compare(false);
        u.set_can_return(false);
        u.set_active_hit(-1);
        if id.is_empty() {
            return;
        }
        u.set_checking(true);
        let (tx, rx) = mpsc::channel();
        self.sony.tx = Some(tx);
        self.sony.profiles = fs::read(file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        self.sony.profiles.retain(|(_, c)| c.valid());
        self.sony_edit("reload", 0);
        if initial
            && !self.ui().get_headset_here()
            && self.ui.get_selected_id().is_empty()
            && let Some(i) = self
                .ui
                .get_devices()
                .iter()
                .position(|d| d.id == id.as_str())
        {
            self.ui.invoke_select_device(i as i32);
        }
        // Coalesce slider drags. A request is confirmed before showing the next hardware state.
        let (send, commands) = mpsc::channel();
        let level = self.sony.volume.clone();
        self.sony.worker = Some(thread::spawn(move || worker(id, commands, level)));
        thread::spawn(move || {
            let mut queue = std::collections::VecDeque::new();
            while let Some((key, mut value)) = queue.pop_front().or_else(|| rx.recv().ok()) {
                if matches!(key.as_str(), "volume" | "ambient" | "balance") {
                    while let Ok((k, v)) = rx.recv_timeout(Duration::from_millis(45)) {
                        if k == key {
                            value = v
                        } else {
                            queue.push_back((k, v));
                            break;
                        }
                    }
                }
                if send.send((key, value)).is_err() {
                    break;
                }
            }
        });
    }
    fn sony_save(&mut self, name: &str) {
        if name.is_empty() || name.chars().count() > 40 {
            return self.say("Use a profile name of 1–40 characters.");
        }
        let mut profiles = self.sony.profiles.clone();
        if profiles.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            return self.say("Choose a new profile name.");
        }
        profiles.push((name.into(), self.sony.draft.clone()));
        if store::write_atomic(&file(), &serde_json::to_vec_pretty(&profiles).unwrap()).is_err() {
            return self.say("Could not save this sound profile.");
        }
        self.sony.profiles = profiles;
        self.sony_edit("saved", 0);
    }
    fn sony_search(&mut self, query: &str) {
        let u = Inzone::get(&self.ui);
        let p = &mut self.sony;
        p.request = None;
        p.hits.clear();
        u.set_results(Default::default());
        if p.index.is_empty() {
            let token = std::sync::Arc::new(());
            p.request = Some(token.clone());
            u.set_note("Loading AutoEq…".into());
            let query = query.to_string();
            thread::spawn(move || {
                let result = autoeq::index(&store::default_dir());
                post(move |s| {
                    if !s
                        .sony
                        .request
                        .as_ref()
                        .is_some_and(|t| std::sync::Arc::ptr_eq(t, &token))
                    {
                        return;
                    }
                    s.sony.request = None;
                    match result {
                        Ok(index) => {
                            s.sony.index = index;
                            s.sony_search(&query);
                        }
                        Err(e) => Inzone::get(&s.ui).set_note(e.into()),
                    }
                });
            });
            return;
        }
        let exact = query.trim().is_empty();
        let matches = if exact {
            autoeq::all(&p.index, "Sony INZONE H9 II")
        } else {
            autoeq::search(&p.index, query, 5)
        };
        p.hits = matches.into_iter().take(5).cloned().collect();
        let titles: Vec<SharedString> = p.hits.iter().map(|e| e.title().into()).collect();
        u.set_results(titles.as_slice().into());
        u.set_note(
            match (p.hits.is_empty(), exact) {
                (true, true) => {
                    "No exact H9 II measurement in AutoEq. Search another model to try its tuning."
                }
                (true, false) => "No matches. Try fewer words.",
                (false, true) => "H9 II measurements • Select to apply.",
                (false, false) => {
                    "Select to apply. Other models are tuned for different headphones."
                }
            }
            .into(),
        );
        self.mark_download();
    }

    fn mark_download(&self) {
        let p = &self.sony;
        let selected = p.hits.iter().position(|entry| {
            !p.draft.immersive && p.downloads.get(&entry.path) == Some(&p.draft.gains)
        });
        Inzone::get(&self.ui).set_active_hit(selected.map_or(-1, |i| i as i32));
    }
    fn play_download(&mut self, entry: &autoeq::Entry, gains: [i32; 10]) {
        let mut curve = self.sony.draft.clone();
        curve.gains = gains;
        curve.immersive = false;
        if let Err(e) = Self::sony_activate(&mut self.sony, &curve) {
            Inzone::get(&self.ui).set_note(e.into());
            return;
        }
        self.sony.downloads.insert(entry.path.clone(), gains);
        self.sony.draft = curve;
        self.sony_edit("downloaded", 0);
    }
    fn sony_download(&mut self, i: usize) {
        let Some(entry) = self.sony.hits.get(i).cloned() else {
            return;
        };
        if let Some(gains) = self.sony.downloads.get(&entry.path).copied() {
            return self.play_download(&entry, gains);
        }
        let token = std::sync::Arc::new(());
        self.sony.request = Some(token.clone());
        Inzone::get(&self.ui).set_note("Downloading equalizer…".into());
        thread::spawn(move || {
            let result = autoeq::load(&entry);
            post(move |s| {
                let u = Inzone::get(&s.ui);
                if !s
                    .sony
                    .request
                    .as_ref()
                    .is_some_and(|t| std::sync::Arc::ptr_eq(t, &token))
                {
                    return;
                }
                s.sony.request = None;
                if s.ui.get_selected_id() != u.get_id() || !u.get_browsing() {
                    u.set_note("Download canceled. Select a profile to try again.".into());
                    return;
                }
                match result {
                    Ok(e) => {
                        let gains = eq::gains_at(
                            &e,
                            &[
                                31.5, 63., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
                            ],
                        );
                        let mut bands = [0; 10];
                        for (dst, gain) in bands.iter_mut().zip(gains) {
                            *dst = i32::from(gain).clamp(-12, 12);
                        }
                        s.play_download(&entry, bands);
                    }
                    Err(e) => u.set_note(e.into()),
                }
            });
        });
    }

    fn sony_activate(p: &mut Panel, curve: &Curve) -> Result<(), &'static str> {
        let a = p.audio.as_mut().ok_or("Select the Game output.")?;
        if a.curve != *curve {
            let old = a.curve.clone();
            a.apply(curve)?;
            p.previous.get_or_insert_with(|| old.clone());
            p.alternate = Some(old);
        }
        Ok(())
    }

    pub(super) fn sony_edit(&mut self, key: &str, v: i32) {
        let u = Inzone::get(&self.ui);
        // A preset may be tried while the catalog is still loading. Only a
        // pending curve download could overwrite it.
        if !self.sony.index.is_empty() || matches!(key, "query" | "browse" | "reload") {
            self.sony.request = None;
        }
        if key == "query" {
            self.sony.hits.clear();
            u.set_results(Default::default());
            u.set_note("Press Enter or Search to find equalizers.".into());
            return;
        }
        if key == "browse" {
            u.set_browsing(v != 0);
            if v != 0 {
                self.sony_search("");
            }
            return;
        }
        if key == "download" {
            return self.sony_download(v as usize);
        }
        let p = &mut self.sony;
        let mut next = p.draft.clone();
        let c = &mut next;
        let mut selected = -1;
        match key {
            "reload" => {
                p.audio = Audio::load(&u.get_id());
                u.set_driver(p.audio.is_some());
                if let Some(a) = &p.audio {
                    *c = a.curve.clone()
                }
            }
            "compare" if p.alternate.is_some() => *c = p.alternate.clone().unwrap(),
            "band" if (0..250).contains(&v) => c.gains[(v / 25) as usize] = v % 25 - 12,
            "immersive" => c.immersive = v != 0,
            "spatial" => c.spatial = v != 0,
            "width" => c.width = v.clamp(0, 100),
            "drc" => c.drc = v,
            "preset" if (v as usize) < super::sony_audio::PRESETS.len() => c.preset(v as usize),
            "restore" if p.previous.is_some() => *c = p.previous.clone().unwrap(),
            "downloaded" => {}
            "saved" => selected = p.profiles.len() as i32 - 1,
            "prev" | "next" if !p.profiles.is_empty() => {
                let old = u.get_profile();
                let n = p.profiles.len() as i32;
                selected = if key == "next" {
                    (old + 1) % n
                } else {
                    (old.max(0) + n - 1) % n
                };
                *c = p.profiles[selected as usize].1.clone();
            }
            _ => return,
        }
        if !matches!(key, "reload" | "saved" | "downloaded") {
            if let Err(e) = Self::sony_activate(p, c) {
                return self.say(e);
            }
        }
        let p = &mut self.sony;
        if matches!(key, "restore" | "reload") {
            p.previous = None;
            p.alternate = None;
        }
        p.draft = c.clone();
        u.set_can_restore(p.previous.is_some());
        u.set_can_compare(p.alternate.is_some());
        if u.get_browsing() && !p.hits.is_empty() {
            u.set_note("Select a result to listen. A/B swaps the last two settings.".into());
        }
        if matches!(key, "reload" | "saved") {
            let names: Vec<SharedString> =
                p.profiles.iter().map(|(n, _)| n.as_str().into()).collect();
            u.set_profiles(names.as_slice().into());
        }
        let preset = c.preset_index();
        u.set_preset(preset.map_or(-1, |i| i as i32));
        u.set_profile(selected);
        u.set_gains(c.gains.as_slice().into());
        u.set_spatial(c.spatial);
        u.set_width_percent(c.width);
        u.set_drc(c.drc);
        u.set_immersive(c.immersive);
        self.mark_download();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listening_shortcuts_preserve_return_state() {
        let saved = Noise::read(&Status {
            mode: 1,
            ambient: 7,
            focus: true,
            ..Default::default()
        });
        for value in [1, 2] {
            assert_eq!(
                Noise::quick(value, Some(saved)),
                Some(Noise {
                    mode: 2,
                    level: 20,
                    voice: value == 2
                })
            );
        }
        assert_eq!(Noise::quick(0, Some(saved)), Some(saved));
        assert_eq!(Noise::quick(0, None), None);
        assert_eq!(Noise::quick(3, Some(saved)), None);
    }
}
