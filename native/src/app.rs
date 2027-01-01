//! Connects the window, the tray, the headset worker, the voice changer and the settings file.
use crate::{App, Choice, Dot, FoundEq, MainWindow, Node, SoundDevice, Theme};
use crate::{Endpoint, endpoint};
mod board;
mod calibration;
mod mictest;
mod power;
mod control;
mod desk;
mod extras;
mod live;
mod shortcuts;
mod input;
mod wheel;
mod hub;
mod inzone;
mod deep_focus;
mod sony_audio;
mod care;
mod hands;
mod studio;
mod setups;
mod rig;
#[cfg(debug_assertions)]
mod frames;
use openperipherals::{
    apo::{self, ApoError},
    autoeq::{self, Entry},
    discovery,
    engine::{self, Engine},
    eq,
    hid::{Caps, Sidetone, Status},
    model::*,
    setup::{self, Installed, Wanted},
    sound::{self, Device, Kind, Meter, Sound},
    stage::{self, Pace, Scene, Target},
    store::{Loaded, Store},
    tray::{self, Action, Tray},
    voice::{self, Monitor},
    win,
};
use slint::{ComponentHandle, Global, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    io,
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    thread,
    time::{Duration, Instant},
};

const FRAME: Duration = Duration::from_millis(16);
/// For a light that breathes while nothing else moves.
const SLOW_FRAME: Duration = Duration::from_millis(33);
/// The window is open but nothing moves.
const REST: Duration = Duration::from_millis(100);
const IDLE: Duration = Duration::from_millis(250);
const NO_HEADSET: &str = "none";
const CUSTOM: &str = "Custom";
const COLOURS: [(&str, [u8; 3]); 8] = [
    ("Amber", [0xff, 0xb0, 0x2e]),
    ("Red", [0xff, 0x4d, 0x4d]),
    ("Pink", [0xff, 0x7a, 0xc2]),
    ("Violet", [0xa8, 0x8b, 0xff]),
    ("Blue", [0x4a, 0xa8, 0xff]),
    ("Cyan", [0x35, 0xdb, 0xe0]),
    ("Green", [0x53, 0xdd, 0x86]),
    ("White", [0xf4, 0xf7, 0xf8]),
];

/// The colours to choose from, with the rainbow at the end.
fn dots(on: impl Fn([u8; 3]) -> bool, rainbow: bool) -> impl Iterator<Item = Dot> {
    let one = COLOURS.map(|(name, [r, g, b])| Dot { color: slint::Color::from_rgb_u8(r, g, b), name: name.into(), on: on([r, g, b]), rainbow: false });
    one.into_iter().chain([Dot { name: "Rainbow".into(), on: rainbow, rainbow: true, ..Default::default() }])
}
const EFFECTS: [(&str, Effect); 4] =
    [("Solid", Effect::Solid), ("Breathing", Effect::Breathing), ("Rainbow", Effect::Cycle), ("Off", Effect::Off)];
const AUTO_OFF: [(&str, u16); 4] = [("10 min", 10), ("20 min", 20), ("30 min", 30), ("Never", 0)];
const HEAR_RETRY: Duration = Duration::from_secs(3);
/// Enough to see that a search needs another word.
const MOST_HITS: usize = 60;
/// How often Windows' sound devices are looked at.
const SOUND_EVERY: Duration = Duration::from_secs(2);
const SOUND_FULL: Duration = Duration::from_secs(30);

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Work with the app's state. Only for the window's thread.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The same from any thread, a moment later.
fn post(f: impl FnOnce(&mut State) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with(f);
    });
}

/// Writes the settings on its own thread, so the disk can take its time without holding up the window.
struct Saver {
    jobs: Sender<(Settings, Sender<io::Result<()>>)>,
}

impl Saver {
    fn start(store: Store) -> Saver {
        let (jobs, waiting) = channel::<(Settings, Sender<io::Result<()>>)>();
        thread::spawn(move || {
            while let Ok((settings, done)) = waiting.recv() {
                let _ = done.send(store.save(&settings));
            }
        });
        Saver { jobs }
    }

    fn save(&self, settings: Settings) -> Receiver<io::Result<()>> {
        let (done, waited) = channel();
        let _ = self.jobs.send((settings, done));
        waited
    }
}

#[derive(Clone, Copy)]
struct Drag {
    band: usize,
    x: f32,
    y: f32,
    freq: f32,
    gain: f32,
}

/// The lists shown in the window. Rows that did not change are left alone, so nothing flickers.
#[derive(Default)]
struct Lists {
    nodes: Rc<VecModel<Node>>,
    presets: Rc<VecModel<Choice>>,
    kinds: Rc<VecModel<Choice>>,
    voices: Rc<VecModel<Choice>>,
    found: Rc<VecModel<FoundEq>>,
    effects: Rc<VecModel<Choice>>,
    auto_off: Rc<VecModel<Choice>>,

    sound_outputs: Rc<VecModel<SoundDevice>>,
    sound_inputs: Rc<VecModel<SoundDevice>>,
}

fn put<T: Clone + PartialEq + 'static>(list: &VecModel<T>, new: impl IntoIterator<Item = T>) {
    let mut n = 0;
    for v in new {
        match list.row_data(n) {
            Some(old) if old == v => {}
            Some(_) => list.set_row_data(n, v),
            None => list.push(v),
        }
        n += 1;
    }
    while list.row_count() > n {
        list.remove(list.row_count() - 1);
    }
}

fn choice(text: impl Into<SharedString>, on: bool) -> Choice {
    Choice { text: text.into(), on }
}

/// What keeps the changed voice from reaching other programs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gap {
    /// Not looked yet.
    Unknown,
    NoMicrophone,
    /// Windows listens to a virtual cable.
    Cable,
    /// The voice changer is not in this microphone.
    Setup,
    /// This microphone has effects of its own, which go first.
    Own,
}

/// An equalizer in the AutoEq database, with its curve once that is loaded.
#[derive(Clone)]
struct Found {
    entry: Entry,
    eq: Option<EqState>,
    line: String,
}

impl Found {
    fn new(entry: Entry) -> Found {
        Found { entry, eq: None, line: String::new() }
    }
}

/// All entries for a headset, and the curve of the best one if it was asked for.
type Fitting = (Vec<Entry>, Result<Option<EqState>, String>);

/// The list of equalizers to choose from.
#[derive(Default)]
struct Finder {
    /// Those for the connected headset, and whether they were looked up.
    own: Vec<Found>,
    looked_up: bool,
    /// The whole database, only while the list is open.
    index: Vec<Entry>,
    text: String,
    hits: Vec<Found>,
    error: Option<String>,
    /// Being loaded because it was clicked.
    clicked: Option<String>,
    /// The last one taken from a search, and the name it got.
    taken: Option<(String, String)>,
}

impl Finder {
    fn searching(&self) -> bool {
        !self.text.trim().is_empty()
    }
    fn shown(&self) -> &[Found] {
        if self.searching() { &self.hits } else { &self.own }
    }
}

struct State {
    gear: shortcuts::Manager,
    /// The program whose wheel is being set. Empty for everywhere.
    wheel_at: String,
    hub: hub::Runtime,
    desk: desk::Runtime,
    power: power::Runtime,
    board: board::Runtime,
    control: control::Runtime,
    hands: hands::Runtime,
    studio: studio::Runtime,
    care: care::Runtime,
    setups: setups::Runtime,
    live: live::Runtime,
    ui: MainWindow,
    lists: Lists,
    tray: Option<Tray>,
    store: Store,
    saver: Saver,
    /// A save that is being written, and the answer still to come.
    saving: Option<Receiver<io::Result<()>>>,
    s: Settings,
    engine: Engine,

    key: String,
    /// The headset that is known but switched off. The default output has its place meanwhile.
    away: Option<String>,
    name: Option<String>,
    caps: Caps,
    status: Status,
    /// What the headset had stored, shown until the user changes something.
    current: DeviceSettings,

    /// The user wants the changed voice. It works once there is no `voice_gap`.
    voice_on: bool,
    monitor: Option<Monitor>,
    monitor_id: u32,
    /// The own voice is played again if a device was not ready or went away.
    hear_retry: Option<Instant>,
    voice_error: Option<String>,
    /// Equalizer APO still changes the voice although it was switched off.
    voice_stuck: bool,
    /// The user's own filters in Equalizer APO work on the microphone as well.
    other_filters: bool,
    /// For the microphone with this id.
    meter: Option<(String, Option<Meter>)>,
    windows: Option<Sound>,
    usb: Vec<discovery::Device>,
    /// Those with a battery that Windows knows about.
    bluetooth: Vec<(discovery::Device, u8)>,
    bluetooth_look: Option<Instant>,
    /// The keys with Rapid Trigger, as the keyboard says.
    rapid: Vec<u8>,
    light_apps: bool,
    light_look: Option<Instant>,
    controls: Option<endpoint::Controls>,
    calibration: Option<calibration::Session>,
    mic_test: Option<mictest::Session>,
    leaving: bool,
    noise: Option<Sender<()>>,

    scene: Scene,
    hover: Option<usize>,
    selected: usize,
    drag: Option<Drag>,
    editing: bool,
    /// The arrow keys are in use, so the chosen band is marked.
    keyed: bool,

    matching: bool,
    match_after: Instant,
    finder: Finder,

    installed: Option<Installed>,
    want_apo: Option<bool>,
    want_voice: Option<bool>,
    setup_busy: bool,
    setup_note: String,
    setup_failed: bool,

    apo_text: Option<String>,
    apo_error: Option<ApoError>,
    /// Not before this moment: the headset should be found first.
    apo_due: Option<Instant>,
    apo_retry: Instant,

    save_due: Option<Instant>,
    save_failed: bool,
    saved_until: Option<Instant>,
    message_until: Option<Instant>,
    hide_at: Option<Instant>,
    sized: bool,
    /// The device and page from the last time were put back, or there was no time left to wait for them.
    restored: bool,
    restore_until: Option<Instant>,
    last_frame: Instant,
    sony: inzone::Panel,
    timer: Timer,
}

/// `asked` when this start came with something to do.
pub fn run(background: bool, asked: bool) -> Result<(), slint::PlatformError> {
    if !win::single_instance(|| post(State::called)) {
        return Ok(());
    }
    if !asked {
        // Left over from a copy that ended before it could look.
        openperipherals::store::asked();
    }
    let (store, s, loaded) = openperipherals::store::open_default();
    if loaded == Loaded::Fine {
        let _ = store.keep_daily(win::today().0);
    }
    let ui = MainWindow::new()?;
    #[cfg(debug_assertions)]
    frames::start(&ui);
    let engine = Engine::spawn(|e| post(move |s| s.alone(|s| s.on_headset(e))));
    let tray = Tray::new(|a| post(move |s| s.on_tray(a)));
    let saver = Saver::start(store.clone());
    let now = Instant::now();
    let mut state = State {
        gear: Default::default(),
        wheel_at: String::new(),
        hub: Default::default(),
        desk: Default::default(),
        power: Default::default(),
        live: Default::default(),
        board: Default::default(),
        control: Default::default(),
        hands: Default::default(),
        studio: Default::default(),
        care: Default::default(),
        setups: Default::default(),
        lists: Lists::default(),
        tray: None,
        store,
        saver,
        saving: None,
        s,
        engine,
        key: NO_HEADSET.into(),
        away: None,
        name: None,
        caps: Caps::default(),
        status: Status::default(),
        current: DeviceSettings::default(),
        voice_on: false,
        monitor: None,
        monitor_id: 0,
        hear_retry: None,
        voice_error: None,
        voice_stuck: false,
        other_filters: false,
        meter: None,
        windows: None,
        usb: Vec::new(),
        bluetooth: vec![],
        bluetooth_look: None,
        rapid: vec![],
        light_apps: false,
        light_look: None,
        controls: None,
        calibration: None,
        mic_test: None,
        leaving: false,
        noise: None,
        scene: Scene::default(),
        hover: None,
        selected: 5,
        drag: None,
        editing: false,
        keyed: false,
        matching: false,
        match_after: now,
        finder: Finder::default(),
        installed: None,
        want_apo: None,
        want_voice: None,
        setup_busy: false,
        setup_note: String::new(),
        setup_failed: false,
        apo_text: None,
        apo_error: None,
        apo_due: Some(now + Duration::from_secs(3)),
        apo_retry: now,
        save_due: None,
        save_failed: false,
        saved_until: None,
        message_until: None,
        hide_at: None,
        sized: false,
        restored: false,
        restore_until: Some(now + Duration::from_secs(3)),
        last_frame: now,
        sony: Default::default(),
        timer: Timer::default(),
        ui,
    };
    // Without a tray icon a hidden window could never be found again.
    let show = !background || tray.is_err();
    match tray {
        Ok(t) => state.tray = Some(t),
        Err(e) => state.say(format!("The icon next to the clock could not be created: {e}")),
    }
    state.connect();
    match loaded {
        Loaded::Fine => {}
        Loaded::Damaged => state.say("The settings file was damaged. A copy was kept and the defaults are in use."),
        Loaded::Locked => {
            state.say("Another program is using the settings file. Nothing is saved until you quit and open Perimate again.")
        }
    }
    // After Locked the settings in use are not the user's, so autostart stays as it is.
    if loaded != Loaded::Locked
        && let Err(e) = win::set_autostart(state.s.prefs.start_with_windows)
    {
        state.say(format!("Start with Windows could not be set: {e}"));
    }
    state.s.link_profile();
    state.keep_profile(true);
    thread::spawn(|| {
        let mut watch = None;
        let mut previous = Vec::new();
        let mut seen = vec![];
        let mut full = Instant::now();
        loop {
            if !engine::demo() && let Some(devices) = discovery::inputs() && devices != previous {
                previous = devices.clone();
                post(move |s| {
                    s.usb = devices;
                    s.bluetooth_look = None;
                    s.refresh_gear();
                    s.refresh_picker();
                    s.paint(true);
                });
            }
            if watch.is_none() {
                watch = sound::Watch::new();
            }
            let look = watch.as_ref().map(sound::Watch::look).unwrap_or_default();
            // Now and then all the same: another program may have switched the equalizer on.
            if look != seen || full <= Instant::now() {
                seen = look;
                full = Instant::now() + SOUND_FULL;
                let now = sound::read();
                post(|s| s.on_sound(now));
            }
            if engine::demo() {
                return;
            }
            thread::sleep(SOUND_EVERY);
        }
    });
    state.voice_on = state.s.voice.autostart;
    state.check_installed();
    state.forget_steps();
    state.sync();
    if show {
        state.show();
    }
    state.set_timer(if show { FRAME } else { IDLE });
    STATE.with(|s| *s.borrow_mut() = Some(state));
    let window = win::session_window(|| {
        with(|s| {
            s.leave();
            s.sync();
        });
    }, |id, data| post(move |s| s.hotkey_pressed(id, data)));
    with(|s| s.start_hotkeys(window));
    with(State::start_desk);
    with(State::start_control);
    if asked {
        with(State::called);
    }
    let result = slint::run_event_loop_until_quit();
    // Dropped here so the tray icon ends before the process does.
    let state = STATE.with(|s| s.borrow_mut().take());
    if let Some(mut s) = state {
        s.leave();
    }
    result
}

impl State {
    fn ui(&self) -> App<'_> {
        App::get(&self.ui)
    }

    /// The last things to do, before the program or Windows ends.
    fn leave(&mut self) {
        self.stop_inzone();
        self.hands_off();
        self.gear.stop();
        self.calibration = None;
        self.remember_window();
        self.remember_view();
        self.save_now();
        self.leaving = true;
        self.keep_history(true);
        self.stop_sounds();
        self.rest_lights();
        self.rest_rig();
        // Nobody should talk with a changed voice and not see why.
        if std::mem::take(&mut self.voice_on) || self.s.board.mic || !self.s.endpoint_fx.is_empty() {
            for _ in 0..10 {
                self.write_apo(true);
                if !self.voice_stuck {
                    break;
                }
                // Another program is just reading the file.
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn set_timer(&mut self, every: Duration) {
        if self.timer.running() && self.timer.interval() == every {
            return;
        }
        self.timer.start(TimerMode::Repeated, every, || {
            with(State::tick);
        });
    }

    // ---------- Window ----------

    fn show(&mut self) {
        self.hide_at = None;
        let w = self.ui.window();
        if !w.is_visible() {
            // Only at first; later the user may have chosen a size.
            if !std::mem::replace(&mut self.sized, true) {
                // The size it was left at, if that still fits; otherwise the widest that does.
                let saved = self.s.prefs.window_size.filter(|(w, h)| *w >= 720 && *h >= 454);
                let (want_w, want_h) = saved.map_or((1080., 680.), |(w, h)| (w as f32, h as f32));
                if let Some((width, height)) = win::work_area() {
                    let fit = (width * 0.96 / want_w).min((height - 40.) * 0.96 / want_h).min(1.);
                    w.set_size(slint::LogicalSize::new(want_w * fit, want_h * fit));
                } else if saved.is_some() {
                    w.set_size(slint::LogicalSize::new(want_w, want_h));
                }
            }
            if let Err(e) = self.ui.show() {
                eprintln!("{e}");
            }
            self.keep_on_top();
            self.last_frame = Instant::now();
            self.set_timer(FRAME);
        }
        State::present(100);
        self.paint(true);
        self.apo_retry = Instant::now();
        self.offer_setup();
    }

    /// Colour the window and bring it to the front. The native one exists only after the event loop
    /// has run, sometimes a little later.
    fn present(tries: u8) {
        Timer::single_shot(Duration::from_millis(if tries == 100 { 1 } else { 20 }), move || {
            with(|s| {
                if s.tint() {
                    s.keep_on_top();
                    win::to_front(&s.ui.window().window_handle());
                } else if tries > 0 && s.ui.window().is_visible() {
                    State::present(tries - 1);
                }
            });
        });
    }

    /// Keep the window above the others, as chosen in the settings.
    fn keep_on_top(&self) {
        win::keep_on_top(&self.ui.window().window_handle(), self.s.prefs.always_on_top);
    }

    fn daylight(&self) -> bool {
        if self.s.prefs.daylight_auto { self.light_apps } else { self.s.prefs.daylight }
    }

    /// The app follows Windows between light and dark, if that is wanted.
    fn follow_light(&mut self) {
        if !self.s.prefs.daylight_auto || self.light_look.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.light_look = Some(Instant::now());
        let light = win::light_apps();
        if light != self.light_apps {
            self.light_apps = light;
            Theme::get(&self.ui).set_daylight(light);
            self.show_accent();
            self.tint();
        }
    }

    /// The user's own colour, as far as it can be read on this theme.
    fn show_accent(&self) {
        let theme = Theme::get(&self.ui);
        let color = |[r, g, b]: [u8; 3]| slint::Color::from_rgb_u8(r, g, b);
        theme.set_own(self.s.prefs.accent.is_some());
        if let Some(c) = self.s.prefs.accent {
            theme.set_accent(color(readable(c, self.daylight())));
            self.ui().set_accent(color(c));
        }
    }

    /// Give the title bar the colours of the theme.
    fn tint(&self) -> bool {
        let theme = Theme::get(&self.ui);
        let rgb = |c: slint::Color| [c.red(), c.green(), c.blue()];
        win::tint(&self.ui.window().window_handle(), !theme.get_daylight(), rgb(theme.get_bg()), rgb(theme.get_text()))
    }

    /// Keep how big the window is, so it opens the same way next time.
    fn remember_window(&mut self) {
        if !self.ui.window().is_visible() {
            return;
        }
        let size = self.ui.window().size();
        let scale = self.ui.window().scale_factor();
        if scale <= 0. {
            return;
        }
        let (w, h) = ((size.width as f32 / scale).round() as u32, (size.height as f32 / scale).round() as u32);
        if w >= 720 && h >= 454 && self.s.prefs.window_size != Some((w, h)) {
            self.s.prefs.window_size = Some((w, h));
            self.dirty();
        }
    }

    fn hide(&mut self) {
        self.calibration = None;
        self.hide_at = None;
        self.noise = None;
        self.remember_window();
        self.remember_view();
        self.ui().set_sheet("".into());
        self.sync();
        let _ = self.ui.hide();
        self.set_timer(IDLE);
    }

    fn close_requested(&mut self) {
        if self.calibration.is_some() { self.calibration("cancel"); }
        if self.s.prefs.tray_tip_shown || self.tray.is_none() {
            return self.hide();
        }
        self.s.prefs.tray_tip_shown = true;
        self.dirty();
        self.say("Perimate keeps running next to the clock. Open it again from its icon there.");
        self.hide_at = Some(Instant::now() + Duration::from_millis(3500));
    }

    fn say(&mut self, text: impl Into<SharedString>) {
        self.ui().set_message(text.into());
        self.message_until = Some(Instant::now() + Duration::from_secs(7));
    }

    fn on_tray(&mut self, a: Action) {
        if let Some(t) = &mut self.tray {
            t.refresh();
        }
        match a {
            Action::Open => self.show(),
            Action::ToggleEq => {
                let on = !self.eq().on;
                self.edit_eq(|e| e.on = on);
            }
            Action::Profile(name) => self.wear(&name),
            Action::Autopilot => self.set_autopilot(!self.s.desk.autopilot),
            Action::UseDevice(id) => self.use_device(id),
            Action::Quit => return self.quit(),
        }
        self.sync();
    }

    /// The window goes at once. What `leave` still has to do may take a moment.
    fn quit(&self) {
        let _ = self.ui.hide();
        let _ = slint::quit_event_loop();
    }

    // ---------- Saving ----------

    fn dirty(&mut self) {
        self.save_due = Some(Instant::now() + Duration::from_millis(400));
    }

    /// What `f` changes happens without the user, so there is nothing to undo.
    fn alone(&mut self, f: impl FnOnce(&mut State)) {
        let waiting = self.save_due.is_some();
        f(self);
        self.setups.alone |= !waiting && self.save_due.is_some();
    }

    fn on_saved(&mut self, result: io::Result<()>) {
        match result {
            Ok(()) => {
                self.remember();
                self.save_failed = false;
                self.ui().set_saved(true);
                self.saved_until = Some(Instant::now() + Duration::from_millis(1400));
            }
            Err(e) => {
                self.save_due = Some(Instant::now() + Duration::from_secs(5));
                if !std::mem::replace(&mut self.save_failed, true) {
                    self.say(format!("Your settings could not be saved: {e}"));
                }
            }
        }
    }

    /// The answer of the writer, if it is back already.
    fn poll_save(&mut self) {
        let Some(waiting) = &self.saving else { return };
        let result = match waiting.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(io::Error::other("the settings writer stopped")),
        };
        self.saving = None;
        self.on_saved(result);
    }

    /// Has the settings written in the background while the window stays free.
    fn save_soon(&mut self) {
        if self.saving.is_some() {
            return;
        }
        let Some(_) = self.save_due.take() else { return };
        self.saving = Some(self.saver.save(self.s.clone()));
    }

    /// Writes at once, for the moments that go on without waiting for it: quitting, undo, or a backup.
    fn save_now(&mut self) {
        if let Some(waiting) = self.saving.take() {
            let result = waiting.recv().unwrap_or_else(|_| Err(io::Error::other("the settings writer stopped")));
            self.on_saved(result);
        }
        if self.save_due.take().is_none() {
            return;
        }
        let result = self.store.save(&self.s);
        self.on_saved(result);
    }

    // ---------- Headset ----------

    fn on_headset(&mut self, e: engine::Event) {
        match e {
            engine::Event::Connected { key, name, caps } => {
                self.key = key;
                self.away = None;
                self.name = Some(name);
                self.forget_found();
                self.caps = caps;
                self.status = Status::default();
                self.current = DeviceSettings::default();
                // Its own profile, not that of the speakers.
                if let Some(p) = self.device().profile {
                    self.s.profile = Some(p);
                }
                self.keep_profile(false);
                self.send();
                self.apo_due.get_or_insert(Instant::now());
            }
            engine::Event::Status { status, caps, current } => {
                self.status = status;
                self.caps = caps;
                if let Some(c) = current {
                    self.current = *c;
                    if self.device().eq.is_none() {
                        self.keep_profile(true);
                        self.send();
                    }
                }
                self.apo_due.get_or_insert(Instant::now());
            }
            engine::Event::Disconnected => {
                self.key = NO_HEADSET.into();
                self.away = None;
                self.name = None;
                self.forget_found();
                self.caps = Caps::default();
                self.status = Status::default();
                self.current = DeviceSettings::default();
                self.s.profile = self.device().profile;
                self.apo_due.get_or_insert(Instant::now());
            }
            engine::Event::Error(e) => self.say(e),
        }
        self.refresh_gear();
        self.sync();
    }

    fn device(&self) -> DeviceSettings {
        self.s.devices.get(&self.key).cloned().unwrap_or_default()
    }

    /// Send what is saved for this headset. The worker leaves out what it already has.
    fn send(&self) {
        let mut d = self.device();
        if let Some(l) = self.painted_light() {
            d.light = Some(l);
        }
        self.engine.send(engine::Command::Apply(self.key.clone(), d));
    }

    fn edit(&mut self, f: impl FnOnce(&mut DeviceSettings)) {
        let before = self.device();
        f(self.s.devices.entry(self.key.clone()).or_default());
        // The headset still had its own curve, so this is not a change to the profile's.
        let leaving = before.eq.is_none() && self.own_eq() && self.device().eq.is_some() && self.s.profile.is_some();
        if leaving {
            self.leave_profile();
        }
        self.s.follow(&before, &self.key);
        self.send();
        self.dirty();
        // Leaving a profile changes its name in the corner; everything else only moves live parts.
        if leaving { self.sync() } else { self.sync_fast() }
    }

    /// Whether the equalizer in the window is that of a headset with one of its own.
    fn own_eq(&self) -> bool {
        self.caps.eq && self.key != NO_HEADSET
    }

    fn home(&self) -> Output {
        if self.own_eq() { Output::Headset } else { Output::System }
    }

    /// The output whose own curve the equalizer shows. None: a headset plays the curve itself, or
    /// one curve is for every output.
    fn curve_of(&self) -> Option<String> {
        let output = self.windows.as_ref().and_then(|w| w.output.clone());
        output.filter(|_| !self.own_eq() && !self.s.same_curve)
    }

    /// After a curve was chosen: the output in use keeps it.
    fn keep_curve(&mut self) {
        if let Some((id, e)) = self.curve_of().zip(self.device().eq) {
            self.s.curves.insert(id, EqState { output: Output::System, ..e });
        }
    }

    /// An output seen for the first time goes on with the curve in use, and has its own from then on.
    fn meet_output(&mut self) {
        let Some(id) = self.curve_of().filter(|id| !self.s.curves.contains_key(id) && !self.store.locked()) else { return };
        // The curve of a headset that has not told yet who it is.
        let worn = self.listening().is_some_and(|d| matches!(d.kind, Kind::Headset | Kind::Headphones));
        if worn && self.key == NO_HEADSET && self.s.devices.iter().any(|(k, d)| k != NO_HEADSET && d.eq.is_some()) {
            return;
        }
        let e = self.eq();
        self.s.curves.insert(id, e);
        self.alone(State::dirty);
    }

    /// Whether all outputs share one curve. The one in use now is what they share.
    fn share_curve(&mut self, all: bool) {
        let e = self.eq();
        self.s.same_curve = all;
        if !self.own_eq() {
            self.s.devices.entry(self.key.clone()).or_default().eq = Some(e);
            self.keep_curve();
        }
        self.dirty();
        self.sync();
    }

    fn eq(&self) -> EqState {
        let saved = |key: &str| self.s.devices.get(key).and_then(|d| d.eq.clone());
        let mut e = self
            .curve_of()
            .and_then(|id| self.s.curves.get(&id).cloned())
            .or_else(|| saved(&self.key))
            .or_else(|| self.current.eq.clone().filter(|_| self.key != NO_HEADSET))
            // A headset without its own equalizer goes on with the system-wide one in use.
            .or_else(|| if self.own_eq() { None } else { saved(NO_HEADSET) })
            .unwrap_or_else(|| EqState { output: self.home(), ..EqState::default() });
        if !self.own_eq() {
            e.output = Output::System;
        }
        e
    }

    fn light(&self) -> Light {
        self.device().light.unwrap_or_default()
    }

    fn edit_eq(&mut self, f: impl FnOnce(&mut EqState)) {
        let mut e = self.eq();
        f(&mut e);
        e.sanitize();
        // What is still being loaded would replace this.
        self.finder.clicked = None;
        if self.voice_on {
            self.voice_changed();
        } else {
            self.apo_due.get_or_insert(Instant::now() + Duration::from_millis(80));
        }
        if let Some(id) = self.curve_of() {
            self.s.curves.insert(id, e.clone());
        }
        self.edit(|d| d.eq = Some(e));
    }

    fn edit_band(&mut self, i: usize, f: impl FnOnce(&mut Band)) {
        self.edit_eq(|e| {
            f(&mut e.bands[i]);
            e.preset = CUSTOM.into();
        });
    }

    fn edit_light(&mut self, f: impl FnOnce(&mut Light)) {
        self.light_up();
        let mut l = self.light();
        f(&mut l);
        // Its own light again, not the one for the whole desk. The other devices keep that.
        self.s.desk.own_headset |= self.desk_paints();
        self.edit(|d| d.light = Some(l));
    }

    // ---------- Equalizer ----------

    /// The output in use, if the system-wide equalizer could work on it but is not switched on.
    fn silent_output(&self) -> Option<&Device> {
        self.listening().filter(|d| !d.equalizer && !d.is_cable())
    }

    fn has_own_effects(&self, d: &Device) -> bool {
        openperipherals::endpoint_fx::overrides(&self.s.endpoint_fx, &d.id)
    }

    /// The output in use, if its own effects keep the system-wide equalizer from it.
    fn separate_output(&self) -> Option<&Device> {
        let e = self.eq();
        self.listening().filter(|d| e.on && e.output == Output::System && self.has_own_effects(d))
    }

    /// Let a device follow the shared equalizer or voice again. What was set for it is kept.
    fn share_effects(&mut self, id: &str) {
        let Some(fx) = self.s.endpoint_fx.get_mut(id) else { return };
        fx.shared = true;
        self.dirty();
        self.write_apo(false);
        self.hear(false);
        self.sync();
    }

    /// Keep Equalizer APO in step: our curve, or flat while the headset does the work itself, and
    /// the changed voice for the microphone.
    fn write_apo(&mut self, again: bool) {
        if self.store.locked() {
            return;
        }
        let e = self.eq();
        let system = e.output == Output::System;
        // Other microphones still get the voice if the one in use has its own effects.
        let voice = self.voice_on && matches!(self.voice_gap(), None | Some(Gap::Own));
        let dir = apo::config_dir();
        let exists = apo::our_file(&dir).exists();
        let chosen = self.device().eq.is_some() || self.s.devices.get(NO_HEADSET).is_some_and(|d| d.eq.is_some());
        let installed = self.installed.unwrap_or_default();
        let custom = installed.equalizer && self.s.endpoint_fx.values().any(|fx| !fx.shared);
        let sounds = self.board_in_mic();
        let tools = self.tools_in_mic();
        let room = self.room_lines();
        if !exists && !(system && chosen) && !voice && !custom && !sounds && !tools && room.is_empty() {
            self.apo_error = None;
            self.voice_stuck = false;
            return;
        }
        let shared_eq = apo::to_text(&if system { e } else { EqState { on: false, ..e } }) + &room;
        // Without the voice changer the soundboard and the tools bring nothing but themselves.
        let plain = VoiceSettings { denoise: false, tools: if tools { self.s.voice.tools } else { Default::default() }, ..VoiceSettings::default() };
        let plugin = installed.library.filter(|_| !self.leaving).map(|file| apo::Plugin { file, able: installed.current, board: sounds });
        let text = openperipherals::endpoint_fx::config(
            &self.s.endpoint_fx, &shared_eq, voice.then_some(&self.s.voice).or((sounds || tools).then_some(&plain)), plugin,
        );
        if !again && self.apo_text.as_ref() == Some(&text) {
            return;
        }
        if sounds {
            self.prepare_board();
        }
        let used = system || voice || custom || sounds || tools || !room.is_empty();
        let written = apo::write(&dir, &text);
        self.voice_stuck = !text.contains("VSTPlugin:") && written.is_err() && apo::changes_voice(&dir);
        self.other_filters = voice && apo::others_on_microphone(&dir);
        let result = written.and_then(|included| if included || !used { Ok(()) } else { apo::include(&dir) });
        let result = result.and_then(|_| if system && self.silent_output().is_some() { Err(ApoError::NoDevice) } else { Ok(()) });
        self.apo_error = result.err();
        // After an error the next call tries again.
        self.apo_text = self.apo_error.is_none().then_some(text);
    }

    fn system_fix(&mut self) {
        match self.apo_error {
            Some(ApoError::NotInstalled) => {
                self.want_apo = Some(true);
                self.open_setup(0);
                self.sync();
            }
            Some(ApoError::NoDevice) => {
                let on = self.silent_output().cloned();
                self.install(Wanted { on, ..Wanted::default() });
            }
            Some(ApoError::Denied) => {
                self.run_setup(|| setup::allow().map(|_| "The system-wide equalizer is ready.".into()))
            }
            None if let Some(id) = self.separate_output().map(|d| d.id.clone()) => self.share_effects(&id),
            _ => {
                self.write_apo(true);
                self.sync();
            }
        }
    }

    fn nearest(&self, x: f32, y: f32) -> usize {
        let e = self.eq();
        if !self.editing && eq::is_graphic(&e) {
            return ((x - 90.) / 100.).round().clamp(0., 9.) as usize;
        }
        let far = |i: &usize| {
            let (nx, ny) = self.scene.node(*i);
            (nx - x).powi(2) + (ny - y).powi(2) * 0.3
        };
        (0..10).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
    }

    fn press(&mut self, x: f32, y: f32) {
        let i = self.nearest(x, y);
        let b = self.eq().bands[i];
        self.selected = i;
        self.keyed = false;
        self.drag = Some(Drag { band: i, x, y, freq: b.freq, gain: b.gain });
        self.sync();
    }

    fn pull(&mut self, x: f32, y: f32) {
        let Some(d) = self.drag else { return };
        let b = self.eq().bands[d.band];
        let step = self.gain_step();
        let gain = ((d.gain + (d.y - y) / stage::SCALE) / step).round() * step;
        let gain = if b.kind.has_gain() { gain.clamp(-MAX_GAIN, MAX_GAIN) } else { b.gain };
        let mut freq = b.freq;
        if self.editing && (x - d.x).abs() > 6. {
            let f = stage::freq_at(stage::x_of(d.freq) + x - d.x).clamp(20., 20000.);
            // Two or three digits are enough: 47, 250, 3400.
            let unit = 10f32.powf(f.log10().floor() - 1.).max(1.);
            freq = (f / unit).round() * unit;
        }
        if (gain, freq) != (b.gain, b.freq) {
            self.edit_band(d.band, |b| (b.gain, b.freq) = (gain, freq));
        }
    }

    /// Headsets store whole dB, so the points snap to what will really be heard.
    fn gain_step(&self) -> f32 {
        if self.eq().output == Output::Headset { 1. } else { 0.5 }
    }

    fn step_band(&mut self, side: i32, gain: f32) {
        self.keyed = true;
        self.selected = (self.selected as i32 + side).clamp(0, 9) as usize;
        if gain != 0. {
            let i = self.selected;
            let step = self.gain_step();
            return self.edit_band(i, |b| b.gain = ((b.gain + gain * step) / step).round() * step);
        }
        self.sync_fast();
    }

    /// The row of presets: those for speakers or those for headsets, and the user's own.
    fn preset_row(&self, now: &str) -> Vec<EqState> {
        let built = || BUILT_IN.iter().map(|(name, gains)| EqState::from_gains(name, gains));
        let named = |n: &'static str| built().filter(move |e| e.preset == n);
        let speakers = !self.headset_here() && !self.listening().is_some_and(|d| matches!(d.kind, Kind::Headphones | Kind::Headset));
        let mut all: Vec<EqState> = self.device().matched.into_iter().map(|m| m.eq).collect();
        if speakers {
            all.extend(named("Flat").chain(openperipherals::endpoint_fx::speaker_curves()).chain(named("Bass boost")).chain(named("V-shape")));
            // The one in use is always there.
            if !all.iter().any(|e| e.preset == now) {
                all.extend(built().filter(|e| e.preset == now));
            }
        } else {
            all.extend(built());
        }
        all.extend(self.s.presets.iter().map(|p| EqState { preset: p.name.clone(), ..p.eq.clone() }));
        all
    }

    /// Once: the default output lost its own page, so the equalizer takes over what it had there.
    fn join_default_output(&mut self) {
        let Some(id) = self.listening().map(|d| d.id.clone()).filter(|_| !engine::demo() && !self.s.one_output) else { return };
        self.s.one_output = true;
        self.dirty();
        let Some(fx) = self.s.endpoint_fx.get_mut(&id).filter(|f| !f.shared) else { return };
        fx.shared = true;
        let new = openperipherals::endpoint_fx::as_shared(fx);
        let d = self.s.devices.entry(NO_HEADSET.into()).or_default();
        d.profile = None;
        if self.key == NO_HEADSET {
            self.s.profile = None;
        }
        let e = &mut d.eq;
        // A curve nobody has heard is not thrown away either.
        let old = e.take().filter(|e| e.preset == CUSTOM && *e.bands != *new.bands);
        *e = Some(new);
        if let Some(old) = old {
            let name = self.free_name("Earlier equalizer");
            self.s.presets.push(UserPreset { name: name.clone(), eq: EqState { preset: name, ..old } });
        }
        if self.key == NO_HEADSET {
            self.keep_curve();
        }
    }

    fn choose_preset(&mut self, i: usize) {
        let mut all = self.preset_row(&self.eq().preset);
        if i < all.len() {
            self.use_eq(all.swap_remove(i));
        }
    }

    /// Take over a curve but not where it runs.
    fn use_eq(&mut self, new: EqState) {
        self.edit_eq(|e| *e = EqState { output: e.output, on: true, ..new });
    }

    fn save_preset(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if name == CUSTOM || name == MATCHED || openperipherals::endpoint_fx::SPEAKER_NAMES.contains(&name) || BUILT_IN.iter().any(|(n, _)| *n == name) {
            return self.say(format!("“{name}” is a built-in name. Choose another one."));
        }
        let eq = EqState { preset: name.into(), ..self.eq() };
        let done = match self.s.presets.iter_mut().find(|p| p.name == name) {
            Some(p) => {
                p.eq = eq;
                "replaced"
            }
            None => {
                self.s.presets.push(UserPreset { name: name.into(), eq });
                "saved"
            }
        };
        self.edit_eq(|e| e.preset = name.into());
        self.say(format!("Preset “{name}” {done}"));
    }

    fn delete_preset(&mut self) {
        let name = self.eq().preset;
        self.s.presets.retain(|p| p.name != name);
        self.edit_eq(|e| e.preset = CUSTOM.into());
        self.say(format!("Preset “{name}” deleted"));
    }

    fn toggle_noise(&mut self) {
        if self.noise.take().is_none() {
            let (tx, rx) = channel::<()>();
            self.noise = Some(tx);
            thread::spawn(move || match voice::pink_noise() {
                // Plays until the sender is dropped.
                Ok(_sound) => drop(rx.recv()),
                Err(e) => post(|s| {
                    s.noise = None;
                    s.say(e);
                    s.sync();
                }),
            });
        }
        self.sync();
    }

    // ---------- Equalizer for this headset ----------

    fn forget_found(&mut self) {
        self.finder.own.clear();
        self.finder.looked_up = false;
        self.finder.clicked = None;
    }

    /// Look up all corrections for the connected headset. The first time it is seen, the best one
    /// is used unless the user already has a sound of their own.
    fn match_headset(&mut self) {
        let wanted = self.status.online
            && !self.store.locked()
            && self.key != NO_HEADSET
            && !self.matching
            && self.match_after <= Instant::now()
            && !self.finder.looked_up;
        let Some(name) = self.name.clone().filter(|_| wanted) else { return };
        self.matching = true;
        let (key, dir) = (self.key.clone(), self.store.dir().to_path_buf());
        // Some Logitech headsets report only their model.
        let bare = key.starts_with("logitech") && !name.starts_with("Logitech");
        let name = if bare { format!("Logitech {name}") } else { name };
        let known = self.device().matched.is_some();
        thread::spawn(move || {
            let found = autoeq::index(&dir).map(|list| {
                let found: Vec<Entry> = autoeq::all(&list, &name).into_iter().cloned().collect();
                let best = found.first().filter(|_| !known).map(autoeq::load).transpose();
                (found, best)
            });
            post(move |s| s.matched(key, found));
        });
    }

    fn matched(&mut self, key: String, found: Result<Fitting, String>) {
        self.matching = false;
        // Another headset was connected meanwhile; that one is looked up next.
        if key != self.key {
            return;
        }
        // Usually no connection.
        let later = Instant::now() + Duration::from_secs(300);
        let Ok((found, best)) = found else {
            self.match_after = later;
            return self.sync();
        };
        // Without the curve of the best one the others can be chosen all the same.
        self.finder.looked_up = best.is_ok();
        if best.is_err() {
            self.match_after = later;
        }
        if !self.finder.own.iter().map(|f| &f.entry).eq(&found) {
            self.finder.own = found.into_iter().map(Found::new).collect();
        }
        if let (Ok(Some(best)), Some(first)) = (best, self.finder.own.first().map(|f| f.entry.clone())) {
            let m = self.keep_match(&first, &best);
            let free = if self.own_eq() {
                // Not readable means not known, and then it is not overwritten.
                self.current.eq.as_ref().is_some_and(flat)
            } else {
                flat(&self.eq())
            };
            let more = match self.finder.own.len() {
                1 => String::new(),
                n => format!(". There are {n} to choose from"),
            };
            if self.device().eq.is_none() && free {
                self.use_eq(m);
                self.say(format!("Equalizer matched to your {}{more}", self.name.as_deref().unwrap_or("headset")));
            } else {
                self.say(format!("“{MATCHED}” is now in the equalizer's presets{more}"));
            }
        }
        if self.ui().get_sheet() == "found" {
            self.load_curves();
        }
        self.sync();
    }

    /// A headset plays ten fixed bands, so show and keep exactly those.
    fn shaped(&self, eq: &EqState) -> EqState {
        let mut e = if self.own_eq() { autoeq::ten_bands(eq) } else { eq.clone() };
        e.sanitize();
        e
    }

    /// Make this the headset's own preset.
    fn keep_match(&mut self, entry: &Entry, eq: &EqState) -> EqState {
        let eq = EqState { preset: MATCHED.into(), ..self.shaped(eq) };
        let m = Matched { eq: eq.clone(), source: entry.title() };
        self.s.devices.entry(self.key.clone()).or_default().matched = Some(m);
        self.dirty();
        eq
    }

    fn open_found(&mut self) {
        self.ui().set_sheet("found".into());
        self.ui().set_message("".into());
        self.finder.error = None;
        self.match_after = Instant::now();
        let dir = self.store.dir().to_path_buf();
        thread::spawn(move || {
            let index = autoeq::index(&dir);
            post(move |s| {
                match index {
                    Ok(i) => s.finder.index = i,
                    Err(e) => s.finder.error = Some(e),
                }
                let text = s.finder.text.clone();
                s.search(text);
            });
        });
        self.load_curves();
        self.sync();
    }

    /// Small pictures of the curves for the connected headset.
    fn load_curves(&self) {
        let missing: Vec<Entry> = self.finder.own.iter().filter(|f| f.eq.is_none()).map(|f| f.entry.clone()).collect();
        if missing.is_empty() {
            return;
        }
        thread::spawn(move || {
            for e in missing {
                let Ok(eq) = autoeq::load(&e) else { continue };
                post(move |s| {
                    s.loaded(&e, &eq);
                    s.sync();
                });
            }
        });
    }

    fn loaded(&mut self, entry: &Entry, eq: &EqState) {
        let eq = self.shaped(eq);
        let line = small_curve(&eq);
        for f in self.finder.own.iter_mut().chain(&mut self.finder.hits).filter(|f| f.entry == *entry) {
            f.eq = Some(eq.clone());
            f.line = line.clone();
        }
    }

    fn search(&mut self, text: String) {
        self.finder.hits = autoeq::search(&self.finder.index, &text, MOST_HITS).into_iter().cloned().map(Found::new).collect();
        self.finder.text = text;
        self.sync();
    }

    fn choose_found(&mut self, i: usize) {
        let Some(f) = self.finder.shown().get(i).cloned() else { return };
        let path = f.entry.path.clone();
        if let Some(eq) = f.eq {
            self.finder.clicked = None;
            return self.use_found(&f.entry, &eq);
        }
        self.finder.clicked = Some(path.clone());
        thread::spawn(move || {
            let eq = autoeq::load(&f.entry);
            post(move |s| {
                // Another one may have been clicked since.
                let still = s.finder.clicked.take_if(|c| *c == path).is_some();
                match eq {
                    Ok(eq) => {
                        s.loaded(&f.entry, &eq);
                        if still {
                            s.use_found(&f.entry, &eq);
                        }
                    }
                    Err(e) if still => s.say(e),
                    Err(_) => {}
                }
                s.sync();
            });
        });
        self.sync();
    }

    fn use_found(&mut self, entry: &Entry, eq: &EqState) {
        let eq = if self.finder.own.iter().any(|f| f.entry == *entry) {
            self.keep_match(entry, eq)
        } else {
            let name = self.free_name(&entry.name);
            self.finder.taken = Some((entry.path.clone(), name.clone()));
            EqState { preset: name, ..self.shaped(eq) }
        };
        self.use_eq(eq);
    }

    /// Not the name of a saved preset, which would look as if that one was in use.
    fn free_name(&self, name: &str) -> String {
        let used = |n: &str| {
            n == MATCHED || openperipherals::endpoint_fx::SPEAKER_NAMES.contains(&n) || BUILT_IN.iter().any(|(b, _)| *b == n) || self.s.presets.iter().any(|p| p.name == n)
        };
        let mut free = name.to_string();
        let mut i = 2;
        while used(&free) {
            free = format!("{name} ({i})");
            i += 1;
        }
        free
    }

    /// The line above the list.
    fn found_note(&self) -> String {
        let f = &self.finder;
        let name = self.name.as_deref().unwrap_or_default();
        match f.own.len() {
            _ if f.searching() && !f.hits.is_empty() => match f.hits.len() {
                1 => "1 equalizer found.".into(),
                MOST_HITS => format!("The first {MOST_HITS} are shown. Type more to narrow them down."),
                n => format!("{n} equalizers found."),
            },
            _ if f.searching() && f.error.is_some() => f.error.clone().unwrap_or_default(),
            _ if f.searching() && f.index.is_empty() => "Loading the list…".into(),
            _ if f.searching() => "Nothing found. Try fewer words, like “Cloud II”.".into(),
            _ if self.name.is_none() => "Connect your headset and its equalizers appear here, or type its name.".into(),
            0 if !f.looked_up && f.error.is_some() => f.error.clone().unwrap_or_default(),
            0 if !f.looked_up && !self.status.online => format!("Switch your {name} on and its equalizers appear here."),
            0 if !f.looked_up => format!("Looking for your {name}…"),
            0 => format!("Nobody has measured the {name} yet. Type the name of a similar headset."),
            1 => format!("One equalizer fits your {name}."),
            n => format!("{n} equalizers fit your {name}. They sound a little different: try them and keep the one you like."),
        }
    }

    // ---------- Installing helpers ----------

    fn check_installed(&self) {
        if engine::demo() && self.installed.is_some() {
            return;
        }
        thread::spawn(|| {
            let i = setup::installed();
            post(move |s| {
                if s.installed != Some(i) {
                    s.installed = Some(i);
                    s.apo_due.get_or_insert(Instant::now());
                    s.hear(false);
                }
                s.offer_setup();
                s.sync();
            });
        });
    }

    /// Once, the first time the window is seen and something is missing.
    fn offer_setup(&mut self) {
        let missing = self.installed.is_some_and(|i| !i.equalizer || !i.voice);
        if missing && !self.s.prefs.setup_shown && self.ui.window().is_visible() {
            self.open_setup(0);
        }
    }

    fn open_setup(&mut self, step: i32) {
        self.s.prefs.setup_shown = true;
        self.dirty();
        self.ui().set_setup_step(if self.setup_busy { 3 } else { step });
        self.ui().set_sheet("setup".into());
        self.check_installed();
    }

    /// Equalizer APO is of no use to a headset with its own equalizer, unless the user says so.
    fn wants_apo(&self) -> bool {
        self.want_apo.unwrap_or_else(|| {
            self.listening().is_some_and(|d| !d.is_cable() && (!self.own_eq() || d.kind != Kind::Headset))
        })
    }

    /// The microphone in use, unless it is only the end of a cable.
    fn microphone(&self) -> Option<&Device> {
        self.windows.as_ref()?.speaking().filter(|d| !d.is_cable())
    }

    /// Offered if there is any microphone to put it in, unless the user says otherwise.
    fn wants_voice(&self) -> bool {
        self.want_voice.unwrap_or_else(|| self.windows.as_ref().is_some_and(|w| w.inputs.iter().any(|d| !d.is_cable())))
    }

    /// The last step of the setup.
    fn finish_setup(&mut self) {
        let on = self.listening().cloned().filter(|_| self.wants_apo());
        if self.wants_apo() && on.as_ref().is_none_or(Device::is_cable) {
            self.ui().set_setup_step(0);
            return self.say("Choose what you listen with first, so the equalizer knows where to work.");
        }
        let voice = self.microphone().cloned().filter(|_| self.wants_voice());
        if self.wants_voice() && voice.is_none() {
            self.ui().set_setup_step(1);
            return self.say("Choose your microphone first, so the voice changer knows where to work.");
        }
        let there = self.installed.unwrap_or_default();
        self.install(Wanted {
            on: on.filter(|d| !(d.equalizer && there.equalizer)),
            voice: voice.filter(|d| !(d.equalizer && there.voice)),
            raw: self.s.board.raw,
        });
    }

    fn run_setup(&mut self, job: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.setup_busy {
            // Show what is going on.
            return self.open_setup(3);
        }
        self.setup_busy = true;
        self.setup_failed = false;
        self.setup_note = "Say yes when Windows asks for permission.".into();
        self.open_setup(3);
        thread::spawn(move || {
            let result = if engine::demo() {
                thread::sleep(Duration::from_secs(4));
                if std::env::var_os("OPENPERIPHERALS_DEMO_FAILS").is_some() {
                    Err("This is how a problem is shown.".into())
                } else {
                    Ok("This is how the result is shown.".into())
                }
            } else {
                job()
            };
            let now = sound::read();
            post(move |s| {
                s.setup_busy = false;
                s.setup_failed = result.is_err();
                let (Ok(note) | Err(note)) = result;
                s.setup_note = note;
                // The audio service may have been started again.
                s.meter = None;
                s.controls = None;
                if !engine::demo() {
                    s.on_sound(now);
                } else if !s.setup_failed {
                    s.installed = Some(ALL_THERE);
                    let all = s.windows.iter_mut().flat_map(|w| w.outputs.iter_mut().chain(&mut w.inputs));
                    all.for_each(|d| d.equalizer = true);
                }
                if !s.setup_failed && !crate::Inzone::get(&s.ui).get_id().is_empty() {
                    s.sony_edit("reload",0);
                }
                s.ui().set_setup_step(3);
                s.ui().set_sheet("setup".into());
                s.write_apo(true);
                s.check_installed();
                s.sync();
            });
        });
        self.sync();
    }

    fn install(&mut self, wanted: Wanted) {
        self.run_setup(move || {
            setup::run(wanted, &|note| {
                post(move |s| {
                    s.setup_note = note;
                    s.sync();
                })
            })
        });
    }

    // ---------- Windows' sound devices ----------

    fn listening(&self) -> Option<&Device> {
        self.windows.as_ref()?.listening()
    }

    fn refresh_picker(&mut self) {
        let (mut devices,targets)=openperipherals::hardware::merge(discovery::inventory(&self.awake(),self.windows.as_ref()),&[&self.hub.devices[..],&self.hub.lights].concat(),&self.hub.homes,self.s.prefs.hide_screens);
        if !self.ui().get_headset_here() {
            crate::picker::without_default(&mut devices, &targets, self.windows.as_ref());
        }
        let levels = self.battery_levels();
        crate::picker::update_targets(&self.ui,&devices,&targets,&levels,&self.battery_left());
        self.restore_view();
    }

    /// Put back the device and the headset page from last time, once the device list is there.
    /// A device that comes in after the start has a few seconds to appear before the first row stays.
    fn restore_view(&mut self) {
        if self.restored {
            return;
        }
        let current = self.ui.get_selected_id();
        if !current.is_empty() && current.as_str() != self.s.prefs.last_device.as_str() {
            // The user already chose another device: leave it.
            self.restored = true;
            return;
        }
        let rows = self.ui.get_devices();
        let count = Model::row_count(&rows);
        let want = self.s.prefs.last_device.clone();
        let found = if want.is_empty() {
            (count > 0).then_some(0)
        } else {
            (0..count).find(|i| Model::row_data(&rows, *i).is_some_and(|p| p.id.as_str() == want.as_str()))
        };
        match found {
            Some(index) => {
                self.restored = true;
                self.ui.invoke_select_device(index as i32);
                if index == 0 && !self.s.prefs.headset_page.is_empty() {
                    self.ui.invoke_restore_page(self.s.prefs.headset_page.clone().into());
                }
            }
            None if self.restore_until.is_some_and(|t| Instant::now() >= t) => {
                // Not here now: stay on the first row rather than jump later.
                self.restored = true;
            }
            None => {}
        }
    }

    /// Keep what the user just chose, so the next start opens the same way.
    fn remember_view(&mut self) {
        if !self.restored {
            // The device from last time is still being put back; do not overwrite it meanwhile.
            if self.restore_until.is_some_and(|t| Instant::now() >= t) {
                self.restored = true;
            } else {
                return;
            }
        }
        let (id, page) = (self.ui.get_selected_id(), self.ui().get_page());
        let mut changed = false;
        if self.s.prefs.last_device.as_str() != id.as_str() {
            self.s.prefs.last_device = id.to_string();
            changed = true;
        }
        // Only the headset has pages of its own; the rest show the preview.
        let saved_page = if self.s.prefs.headset_page.is_empty() { "eq" } else { self.s.prefs.headset_page.as_str() };
        if id.is_empty() && page != "settings" && page != "preview" && page.as_str() != saved_page {
            self.s.prefs.headset_page = page.to_string();
            changed = true;
        }
        if changed {
            self.dirty();
        }
    }

    fn selected_audio(&self) -> Option<&Device> {
        endpoint::selected(&self.ui, self.windows.as_ref()?)
    }

    fn poll_audio(&mut self) {
        let panel = Endpoint::get(&self.ui);
        let Some(w) = self.windows.as_ref() else { return };
        let Some(d) = endpoint::selected(&self.ui, w) else {
            if self.controls.take().is_some() { panel.set_id("".into()); }
            return;
        };
        if engine::demo() {
            panel.set_id(d.id.as_str().into());
            panel.set_ready(false);
            panel.set_current(true);
            return;
        }
        if self.controls.as_ref().is_none_or(|c| c.id != d.id) {
            self.controls = Some(endpoint::Controls::new(&d.id, |e| post(move |s| s.say(e))));
        }
        if let Some(c) = &self.controls {
            c.refresh(&self.ui, w);
        }
        let ready = d.equalizer && self.installed.is_some_and(|i| i.equalizer && (d.kind != Kind::Microphone || i.voice));
        panel.set_installed(ready);
        let error = self.apo_error.as_ref().filter(|e| ready && !matches!(e, ApoError::NoDevice));
        panel.set_error(error.map(ToString::to_string).unwrap_or_default().into());
        endpoint::show_fx(&self.ui, self.s.endpoint_fx.get(&d.id));
    }

    fn change_volume(&mut self, level: Option<i32>, muted: Option<bool>) {
        if engine::demo() || self.selected_audio().is_none() { return; }
        if let Some(c) = &self.controls && self.windows.as_ref().and_then(|w| endpoint::selected(&self.ui, w)).is_some_and(|d| d.id == c.id) {
            c.change(level, muted);
        }
    }

    fn edit_endpoint(&mut self, field: &str, value: i32) {
        let Some(d) = self.selected_audio() else { return };
        if d.id != Endpoint::get(&self.ui).get_id().as_str() || engine::demo() { return; }
        let id = d.id.clone();
        let mic = d.kind == Kind::Microphone;
        let mut fx = self.s.endpoint_fx.get(&id).cloned().unwrap_or_default();
        let gain = value.clamp(-12, 12) as i8;
        match field {
            "mode" => { fx.shared = value == 0; fx.bypass = value == 1; }
            "bass" => fx.tone[0] = gain,
            "mids" => fx.tone[1] = gain,
            "treble" => fx.tone[2] = gain,
            "preset" => {
                let Some(preset) = openperipherals::endpoint_fx::preset(mic, value) else { return };
                fx = preset;
                self.ui().set_sheet("".into());
            }
            "pitch" if mic => fx.pitch = gain,
            "character" if mic => {
                let Some(&v) = VoicePreset::ALL.get(value as usize) else {return};
                fx.character = v;
                fx.pitch = v.pitch();
                fx.shared = false;
                fx.bypass = false;
            }
            "trim" if mic => fx.voice_level = Some(value.clamp(60, 150) as u8),
            "denoise" if mic => fx.denoise = value != 0,
            "flat" => fx.flat(),
            "reset" => fx = EndpointFx::default(),
            "restore-band" if !mic && (0..10).contains(&value) => fx.speaker_trim[value as usize] = 0,
            _ => return,
        }
        self.store_effects(id, fx);
    }

    fn store_effects(&mut self, id: String, fx: EndpointFx) {
        endpoint::show_fx(&self.ui, Some(&fx));
        self.s.endpoint_fx.insert(id, fx);
        self.dirty();
        self.apo_due = Some(Instant::now() + Duration::from_millis(180));
        self.sync();
    }

    fn transfer_effects(&mut self, action: &str) {
        let Some(d) = self.selected_audio() else { return };
        let mic = d.kind == Kind::Microphone;
        let id = d.id.clone();
        let json = ("Perimate preset", "json");
        if action == "export" {
            let fx = self.s.endpoint_fx.get(&id).cloned().unwrap_or_default();
            let text = match openperipherals::endpoint_fx::export(mic, fx) {
                Ok(text) => text,
                Err(e) => return self.say(e),
            };
            Self::pick("Export custom settings", Some(d.maker.clone()), json, move |s, path| s.written(path, text));
            return;
        }
        let apo = action == "apo" && !mic;
        let kind = if apo { ("Equalizer APO filters", "txt") } else { json };
        Self::pick("Import a preset", None, kind, move |s, path| {
            if s.selected_audio().is_none_or(|d| d.id != id) {
                return s.say("The selected device changed. Import cancelled.");
            }
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > 262144) {
                return s.say("Choose a preset smaller than 256 KB.");
            }
            let mut note = None;
            match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|text| {
                if apo {
                    note = apo::parse_all(&text).and_then(|(_, n)| apo::left_out_note(n));
                }
                openperipherals::endpoint_fx::import(mic, &text, apo)
            }) {
                Ok(fx) => {
                    s.store_effects(id, fx);
                    s.ui().set_sheet("".into());
                    if let Some(note) = note {
                        s.say(note);
                    }
                }
                Err(e) => s.say(e),
            }
        });
    }

    fn on_sound(&mut self, now: Option<Sound>) {
        let Some(now) = now else { return };
        if self.windows.as_ref() == Some(&now) {
            return;
        }
        let changed = |f: fn(&Sound) -> &Option<String>| self.windows.as_ref().is_some_and(|w| f(w) != f(&now));
        let (output, input) = (changed(|s| &s.output), changed(|s| &s.input));
        crate::picker::audio_headset(&self.ui, &now);
        let initial = self.windows.is_none();
        self.windows = Some(now);
        self.join_default_output();
        self.meet_output();
        self.show_mic();
        self.refresh_picker();
        self.inzone_audio(initial);
        // Another device may not be set up yet.
        self.apo_text = None;
        self.apo_due.get_or_insert(Instant::now());
        // Hearing yourself uses the devices that were Windows' choice when it started.
        self.hear(output || input);
        if output
            && !self.setup_busy
            && self.ui.window().is_visible()
            && let Some(d) = self.listening()
        {
            self.say(format!("Now playing through {}", d.label()));
        }
        self.sync();
    }

    fn use_device(&mut self, id: String) {
        let Some(w) = &self.windows else { return };
        if Some(&id) == w.output.as_ref() || Some(&id) == w.input.as_ref() {
            return;
        }
        if engine::demo() {
            let mut now = w.clone();
            let output = now.outputs.iter().any(|d| d.id == id);
            *(if output { &mut now.output } else { &mut now.input }) = Some(id);
            self.on_sound(Some(now));
            return self.go_on_with_voice(!output);
        }
        let input = w.inputs.iter().any(|d| d.id == id);
        self.switch_to(id, input);
    }

    fn switch_to(&self, id: String, input: bool) {
        thread::spawn(move || {
            let result = sound::use_device(&id);
            let now = sound::read();
            post(move |s| {
                s.on_sound(now);
                match result {
                    Ok(()) => s.go_on_with_voice(input),
                    Err(e) => s.say(e),
                }
            });
        });
    }

    // ---------- Voice ----------

    fn voice_gap(&self) -> Option<Gap> {
        let (Some(w), Some(there)) = (&self.windows, self.installed) else { return Some(Gap::Unknown) };
        match w.speaking() {
            None => Some(Gap::NoMicrophone),
            Some(m) if m.is_cable() => Some(Gap::Cable),
            Some(m) if !(m.equalizer && there.equalizer && there.voice) => Some(Gap::Setup),
            Some(m) if self.has_own_effects(m) => Some(Gap::Own),
            _ => None,
        }
    }

    fn set_voice(&mut self, on: bool) {
        self.voice_on = on;
        // Effects chosen for this microphone are only given up when asked.
        if on && self.voice_gap() != Some(Gap::Own) {
            self.fix_voice();
        }
        self.hear(false);
        self.write_apo(false);
        self.sync();
    }

    /// With the voice changer on, a microphone chosen in the window is set up for it at once.
    fn go_on_with_voice(&mut self, input: bool) {
        if input && self.voice_on && self.ui.window().is_visible() && self.voice_gap() == Some(Gap::Setup) {
            self.fix_voice();
        }
    }

    fn fix_voice(&mut self) {
        if self.voice_stuck {
            return self.system_fix();
        }
        match self.voice_gap() {
            None if self.needs_update() => self.update_addon(),
            // What is missing is installed right away: that is what starting it means.
            Some(Gap::Setup) => {
                let voice = self.microphone().cloned();
                self.install(Wanted { on: None, voice, raw: self.s.board.raw });
            }
            Some(Gap::Cable) => self.ui().set_sheet("sound".into()),
            Some(Gap::Own) => {
                if let Some(id) = self.microphone().map(|d| d.id.clone()) {
                    self.share_effects(&id);
                }
            }
            None if matches!(self.apo_error, Some(ApoError::Denied)) => self.system_fix(),
            None if self.other_for_calls().is_some() => {
                let Some(id) = self.windows.as_ref().and_then(|w| w.input.clone()) else { return };
                self.switch_to(id, true);
            }
            _ => {}
        }
    }

    /// Play the user's own voice while that is wanted.
    fn hear(&mut self, again: bool) {
        self.voice_error = None;
        self.hear_retry = None;
        // A test must not listen to the real microphone.
        // With its own effects the microphone can still be heard, just as other programs hear it.
        let silent = self.voice_gap().is_some_and(|g| g != Gap::Own);
        if !self.voice_on || !self.s.voice.monitor || silent || engine::demo() {
            self.monitor = None;
            return;
        }
        if self.monitor.is_some() && !again {
            return;
        }
        self.monitor_id += 1;
        let id = self.monitor_id;
        self.monitor = Some(Monitor::start(move |why| {
            post(move |s| {
                // A late word from one that was already replaced.
                if s.monitor_id == id && s.monitor.take().is_some() {
                    s.voice_error = Some(why);
                    s.hear_retry = Some(Instant::now() + HEAR_RETRY);
                    s.sync();
                }
            })
        }));
    }

    /// Equalizer APO starts the voice anew for every change of the voice or the equalizer, so wait
    /// until a slider rests.
    fn voice_changed(&mut self) {
        if self.voice_on || self.s.voice.tools != Default::default() {
            let soon = Instant::now() + Duration::from_millis(200);
            self.apo_due = Some(self.apo_due.map_or(soon, |t| t.max(soon)));
        }
    }

    fn edit_voice(&mut self, f: impl FnOnce(&mut VoiceSettings)) {
        f(&mut self.s.voice);
        self.s.follow(&self.device(), &self.key.clone());
        self.voice_changed();
        self.hear(false);
        self.dirty();
        self.sync_fast();
    }

    /// The microphone Windows gives to call programs, if the changed voice is not in that one.
    fn other_for_calls(&self) -> Option<&Device> {
        self.windows.as_ref()?.calling().filter(|d| !d.equalizer || self.has_own_effects(d))
    }

    fn voice_note(&self) -> String {
        if self.voice_stuck {
            let why = self.apo_error.as_ref().map(ToString::to_string).unwrap_or_default();
            return format!("Your voice is still changed. {why}");
        }
        if !self.voice_on {
            return "Change how you sound in games and chats, live.".into();
        }
        let name = self.microphone().map(Device::label).unwrap_or_default();
        match self.voice_gap() {
            Some(Gap::Unknown) => "Starting…".into(),
            Some(Gap::NoMicrophone) => "Windows shows no microphone. Plug one in.".into(),
            Some(Gap::Cable) => "Windows listens to the virtual cable, not to a microphone.".into(),
            Some(Gap::Setup) if self.setup_busy => format!("Setting up {name}…"),
            Some(Gap::Setup) => format!("The voice changer is not in {name} yet."),
            Some(Gap::Own) => format!("{name} has its own settings, so it does not use this voice."),
            None if self.store.locked() => {
                "Your settings could not be read, so nothing is changed. Start Perimate again.".into()
            }
            None if self.needs_update() => "The voice add-on needs an update for voices of your own.".into(),
            None => match (&self.apo_error, &self.voice_error) {
                (Some(ApoError::Denied | ApoError::Other(_) | ApoError::NotInstalled), _) => {
                    self.apo_error.as_ref().map(ToString::to_string).unwrap_or_default()
                }
                (_, Some(e)) => e.clone(),
                _ if let Some(other) = self.other_for_calls() => {
                    format!("Windows uses another microphone for calls: {}.", other.label())
                }
                _ if self.other_filters => {
                    format!("On, through {name}. Your own Equalizer APO filters work on it as well.")
                }
                _ => format!("Every app hears your changed voice through {name}."),
            },
        }
    }

    fn voice_action(&self) -> &'static str {
        match self.voice_gap() {
            _ if self.setup_busy => "",
            _ if self.voice_stuck => if self.apo_error == Some(ApoError::Denied) { "Allow" } else { "Try again" },
            _ if !self.voice_on => "",
            Some(Gap::Setup) => "Set it up",
            Some(Gap::Cable) => "Choose microphone",
            Some(Gap::Own) => "Use this voice",
            None if self.needs_update() => "Update",
            None if matches!(self.apo_error, Some(ApoError::Denied)) => "Allow",
            None if self.other_for_calls().is_some() => "Use yours for calls",
            _ => "",
        }
    }

    /// How loud the changed voice is, while the Voice page shows it.
    fn voice_level(&mut self, shown: bool) -> Option<f32> {
        let id = self.windows.as_ref().and_then(|w| w.input.clone()).filter(|_| shown && self.voice_on);
        let Some(id) = id else {
            self.meter = None;
            return self.voice_on.then_some(0.);
        };
        if self.meter.as_ref().is_none_or(|(of, _)| *of != id) {
            let m = Meter::new(&id);
            self.meter = Some((id, m));
        }
        Some(self.meter.as_ref().and_then(|(_, m)| m.as_ref()).map_or(0., Meter::level))
    }

    // ---------- Profiles ----------

    /// Which profile applies when the app starts or a headset connects or leaves. The chosen one
    /// goes along, but never replaces what was made for a headset alone, nor a headset's own
    /// equalizer unless that is known to be flat. `reported` is false while the headset has not
    /// told yet what it holds.
    fn keep_profile(&mut self, reported: bool) {
        let d = self.device();
        if d.tuned() && d.profile.is_none() {
            return self.leave_profile();
        }
        let exists = |n: &String| self.s.profiles.iter().any(|p| p.name == *n);
        let Some(name) = self.s.profile.clone().or(d.profile).filter(exists) else {
            return self.leave_profile();
        };
        if self.own_eq() && d.eq.is_none() {
            match &self.current.eq {
                None if !reported => return,
                Some(e) if flat(e) => {}
                own => {
                    if own.is_some() {
                        self.say("Your headset's own equalizer was kept. Choose a profile to replace it.");
                    }
                    return self.leave_profile();
                }
            }
        }
        if self.s.apply_profile(&name, &self.key.clone(), self.home()) {
            self.voice_changed();
            self.dirty();
        }
    }

    fn leave_profile(&mut self) {
        if self.s.profile.is_some() || self.device().profile.is_some() {
            self.s.leave_profile(&self.key);
            self.dirty();
        }
    }

    fn use_profile(&mut self, name: &str) {
        if !self.s.apply_profile(name, &self.key.clone(), self.home()) {
            return;
        }
        if !self.s.locks.eq {
            self.keep_curve();
        }
        self.voice_changed();
        self.apo_due.get_or_insert(Instant::now());
        self.send();
        self.dirty();
        self.sync();
    }

    fn save_profile(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let mut p = self.s.snapshot(name, &self.key);
        p.eq = EqState { output: Output::System, ..self.eq() };
        // Keep the lighting a profile has when it is saved with a headset without lights.
        let old = self.s.profiles.iter().find(|x| x.name == name);
        p.light = p.light.or(old.and_then(|o| o.light));
        p.sidetone = p.sidetone.or(self.current.sidetone).or(old.and_then(|o| o.sidetone));
        self.s.put_profile(p);
        self.use_profile(name);
    }

    // ---------- Files ----------

    /// Ask for a file on another thread; a dialog here would stop the animation.
    fn pick(title: &str, save_as: Option<String>, kind: (&'static str, &'static str), then: impl FnOnce(&mut State, PathBuf) + Send + 'static) {
        let d = rfd::FileDialog::new().set_title(title).add_filter(kind.0, &[kind.1]);
        thread::spawn(move || {
            let path = match save_as {
                Some(name) => d.set_file_name(format!("{}.{}", file_name(&name), kind.1)).save_file(),
                None => d.pick_file(),
            };
            if let Some(p) = path {
                post(move |s| then(s, p));
            }
        });
    }

    fn import_eq(&mut self, path: PathBuf) {
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read(&path).map(|b| apo::parse_all(&String::from_utf8_lossy(&b))) {
            Ok(Some((e, left_out))) => {
                let name = self.free_name(&name);
                self.use_eq(EqState { preset: name.clone(), ..e });
                self.say(match apo::left_out_note(left_out) {
                    Some(note) => format!("Now using {name}. {note}"),
                    None => format!("Now using {name}"),
                });
            }
            Ok(None) => self.say("That file has no equalizer filters. Use an Equalizer APO or AutoEq text file."),
            Err(e) => self.say(format!("The file could not be opened: {e}")),
        }
        self.sync();
    }

    fn import_profile(&mut self, path: PathBuf) {
        let read = std::fs::read(&path).map_err(|e| e.to_string());
        match read.and_then(|b| serde_json::from_slice::<Profile>(&b).map_err(|_| "it is not a profile".into())) {
            Ok(p) => self.add_profile(p),
            Err(e) => self.say(format!("The profile could not be read: {e}")),
        }
    }

    fn add_profile(&mut self, mut p: Profile) {
        match p.name.trim().is_empty() {
            false => {
                p.eq.output = Output::System;
                // Never over one of the user's own.
                let name = p.name.trim().to_string();
                let all = self.setups();
                let taken = |n: &str| all.iter().any(|p| p == n);
                p.name = match taken(&name) {
                    true => (2..).map(|i| format!("{name} ({i})")).find(|n| !taken(n)).unwrap_or(name),
                    false => name,
                };
                self.s.put_profile(p.clone());
                self.s.sanitize();
                openperipherals::endpoint_fx::tidy_all(&mut self.s);
                self.wear(&p.name);
                self.say(format!("Profile “{}” added", p.name));
            }
            true => self.say("That file is not a Perimate profile."),
        }
    }

    /// The window in the chosen language.
    fn speak(&self) {
        let at = LANGUAGES.iter().position(|l| l.0 == self.s.prefs.language).unwrap_or(0);
        if let Err(e) = slint::select_bundled_translation(LANGUAGES[at].0) {
            eprintln!("language: {e}");
        }
        self.ui().set_language(at as i32);
    }

    /// Macros and DPI steps that another program has saved.
    fn bring(&mut self, path: PathBuf) {
        let found = match openperipherals::bring::read(&path) {
            Ok(f) => f,
            Err(e) => return self.say(e),
        };
        let (macros, steps) = (found.macros.len(), found.steps.len());
        let own = &mut self.s.control.macros;
        let new: Vec<_> = found.macros.into_iter().filter(|m| !own.contains(m)).collect();
        own.extend(new);
        let mice: Vec<String> = self.mice().map(|(id, _)| id.clone()).collect();
        if steps > 0 {
            for id in &mice {
                self.s.mice.entry(id.clone()).or_default().stages = found.steps.clone();
            }
        }
        self.s.sanitize();
        self.dirty();
        self.sync_macros();
        self.sync_mouse();
        let mut parts = vec![];
        if macros > 0 { parts.push(format!("{macros} {}", if macros == 1 { "macro" } else { "macros" })) }
        if steps > 0 && !mice.is_empty() { parts.push(format!("{steps} DPI steps")) }
        self.say(match parts.is_empty() {
            true => "It only has DPI steps, and no mouse here can use them now.".into(),
            false => format!("Brought over: {}. Everything else stays in the other app.", parts.join(" and ")),
        });
    }

    fn written(&mut self, path: PathBuf, text: String) {
        match std::fs::write(&path, text) {
            Ok(()) => self.say(format!("Saved to {}", path.display())),
            Err(e) => self.say(format!("The file could not be saved: {e}")),
        }
    }

    // ---------- Keeping the window up to date ----------

    fn tick(&mut self) {
        #[cfg(debug_assertions)]
        let _span = frames::span("tick");
        #[cfg(debug_assertions)]
        let span = frames::span;
        #[cfg(not(debug_assertions))]
        let span = |_: &'static str| ();
        { let _s = span("gear"); self.gear_tick(); }
        { let _s = span("hub"); self.hub_tick(); }
        { let _s = span("desk"); self.desk_tick(); }
        { let _s = span("quick"); self.quick_tick(); }
        self.drain_tick();
        self.power_tick();
        let watched = { let _s = span("live"); self.live_tick() };
        { let _s = span("light"); self.follow_light(); }
        self.poll_calibration();
        self.poll_mic_test();
        let now = Instant::now();
        let past = |t: &mut Option<Instant>| t.take_if(|t| *t <= now).is_some();
        if past(&mut self.hide_at) {
            return self.hide();
        }
        self.poll_save();
        if self.save_due.is_some_and(|t| t <= now) {
            self.save_soon();
        }
        if past(&mut self.saved_until) {
            self.ui().set_saved(false);
        }
        if !self.ui.window().is_visible() {
            // A message waits until someone can read it.
            self.message_until = self.message_until.map(|_| now + Duration::from_secs(7));
        } else if past(&mut self.message_until) {
            self.ui().set_message("".into());
        }
        if past(&mut self.hear_retry) {
            self.hear(false);
            self.sync();
        }
        if !self.finder.index.is_empty() && self.ui().get_sheet() != "found" {
            self.finder.index = vec![];
        }
        self.match_headset();
        let retry = self.apo_error.is_some() && self.apo_retry <= now;
        if past(&mut self.apo_due) || retry {
            self.apo_retry = now + Duration::from_secs(5);
            let before = self.apo_error.take();
            self.write_apo(false);
            if self.apo_error != before {
                self.sync();
            }
        }
        if !self.ui.window().is_visible() || self.ui.window().is_minimized() {
            self.controls = None;
            self.last_frame = now;
            return self.set_timer(IDLE);
        }
        { let _s = span("audio"); self.poll_audio(); }
        let _s = span("animate");
        let passed = now.duration_since(self.last_frame).as_secs_f32() * 60.;
        let frames = (passed.round() as u32).clamp(1, 6);
        self.last_frame = now;
        let pace = self.animate(frames);
        // Behind another window the eye is elsewhere: half the frames, and full speed as soon as it is in front.
        let pace = match pace {
            Pace::Fast if !win::in_front() => Pace::Slow,
            other => other,
        };
        self.set_timer(match pace {
            Pace::Fast => FRAME,
            // Fingers are quicker than the eye.
            _ if watched => FRAME,
            Pace::Slow => SLOW_FRAME,
            Pace::Still => REST,
        });
    }

    fn animate(&mut self, frames: u32) -> Pace {
        let mut e = self.eq();
        let speaker = self.ui.get_speaker_eq();
        let mut trim = [0; 10];
        if speaker {
            let fx = self.s.endpoint_fx.get(self.ui.get_selected_id().as_str());
            if let Some(f) = fx.filter(|f| !f.shared) {
                if f.bypass {
                    e = EqState::default();
                } else {
                    e = openperipherals::endpoint_fx::speaker_eq(f);
                    trim = f.speaker_trim;
                }
            } else if e.output != Output::System || !e.on {
                e = EqState::default();
            }
        }
        let page = self.ui().get_page();
        let level = self.voice_level(page == "voice");
        let voice = (page == "voice").then_some((self.s.voice.preset, level));
        let busy = self.show_spectrum(page == "eq" && !speaker);
        let light = self.steady_light();
        let t = Target { eq: &e, light: self.caps.light.then_some(light), voice, still: self.s.prefs.reduce_motion };
        let pace = self.scene.step_trimmed(frames, &t, trim);
        let [r, g, b] = self.scene.colour();
        Theme::get(&self.ui).set_glow_color(slint::Color::from_rgb_u8(r, g, b));
        let ui = self.ui();
        ui.set_glow(self.scene.glow());
        if page == "eq" || page == "voice" || speaker {
            let (line, area) = self.scene.paths(&t);
            if ui.get_line() != line.as_str() {
                ui.set_line(line.into());
                ui.set_area(area.into());
            }
        }
        if speaker {
            put(&self.lists.nodes, FREQS.iter().enumerate().map(|(i, f)| {
                let (x, y) = self.scene.speaker_node(i);
                Node {
                    x, y, gain: signed((stage::BASE - y) / stage::SCALE).into(),
                    freq: hertz(*f).into(), on: true, active: false,
                }
            }));
        } else if page == "eq" {
            self.show_nodes(&e);
        }
        if busy && pace == Pace::Still { Pace::Slow } else { pace }
    }

    fn show_nodes(&mut self, e: &EqState) {
        let active = self.drag.map(|d| d.band).or(self.hover).or((self.editing || self.keyed).then_some(self.selected));
        // Bands of an imported curve can sit close together: show only labels that have room.
        let mut room = [false; 10];
        let mut placed = [0f32; 10];
        let mut count = 0;
        let try_place = |i: usize, room: &mut [bool; 10], placed: &mut [f32; 10], count: &mut usize| {
            if i >= e.bands.len() {
                return;
            }
            let x = stage::x_of(e.bands[i].freq);
            if (0..*count).all(|j| (placed[j] - x).abs() > 38.) {
                placed[*count] = x;
                *count += 1;
                room[i] = true;
            }
        };
        if let Some(i) = active {
            try_place(i, &mut room, &mut placed, &mut count);
        }
        for i in 0..e.bands.len() {
            if active != Some(i) {
                try_place(i, &mut room, &mut placed, &mut count);
            }
        }
        put(
            &self.lists.nodes,
            e.bands.iter().enumerate().map(|(i, b)| {
                let (x, y) = self.scene.node(i);
                Node {
                    x,
                    y: y.clamp(140., 500.),
                    gain: if !room[i] { SharedString::default() } else if b.kind.has_gain() { signed(b.gain).into() } else { b.kind.label().into() },
                    freq: if room[i] { hertz(b.freq).into() } else { SharedString::default() },
                    on: b.on,
                    active: active == Some(i),
                }
            }),
        );
    }

    fn headset_here(&self) -> bool {
        let audio = self.name.is_none() && !self.ui().get_audio_headset().is_empty();
        self.status.online || audio || self.name.is_some() && self.desk.headset == Some(true)
    }

    /// A headset that is off leaves its place to the default output and that one's equalizer.
    fn take_turns(&mut self) {
        let here = self.headset_here();
        if !here && self.name.is_some() && self.key != NO_HEADSET {
            self.away = Some(std::mem::replace(&mut self.key, NO_HEADSET.into()));
            // The speakers keep their own curve and profile.
            self.s.profile = self.device().profile;
        } else if here && let Some(key) = self.away.take() {
            self.key = key;
            self.s.profile = self.device().profile;
            self.keep_profile(false);
            self.send();
        } else {
            return;
        }
        self.apo_due.get_or_insert(Instant::now());
    }

    /// Show everything, unchanged values cost nothing. Used for changes that can touch any page.
    fn sync(&mut self) {
        self.refresh(true);
    }

    /// The quick refresh for a slider or a dragged point: the live parts move at once, while the
    /// profiles, soundboard and tools rows are rebuilt only while a sheet shows them. A drag never
    /// opens a sheet, so this keeps dragging smooth without ever showing stale pages.
    fn sync_fast(&mut self) {
        self.refresh(self.ui().get_sheet() != "");
    }

    /// Show the current state everywhere. Unchanged values cost nothing.
    fn refresh(&mut self, pages: bool) {
        #[cfg(debug_assertions)]
        let _span = frames::span("sync");
        if self.ui.window().is_visible() {
            self.set_timer(FRAME);
        }
        self.take_turns();
        self.remember_view();
        let (e, d, light, l) = (self.eq(), self.device(), self.light(), &self.lists);
        let ui = self.ui();

        ui.set_connected(self.name.is_some());
        ui.set_online(self.status.online);
        ui.set_headset(self.name.as_deref().unwrap_or("No headset").into());
        let battery = self.status.battery.map(|b| format!("{b}%"));
        let state = match (&self.name, self.status.online) {
            (None, _) => String::new(),
            (_, false) => "off".into(),
            _ if self.status.charging => battery.as_ref().map_or("charging".into(), |b| format!("{b}, charging")),
            _ => battery.clone().unwrap_or_default(),
        };
        ui.set_short_battery(state.as_str().into());
        ui.set_battery(battery.unwrap_or_else(|| "–".into()).into());
        let unknown = self.caps == Caps::default();
        ui.set_battery_note(
            match (self.status.charging, self.status.battery, self.caps.battery, unknown) {
                (true, ..) => "battery, charging now",
                (_, Some(_), ..) => "battery left",
                (_, None, true, _) => "The headset has not reported its battery yet.",
                (.., true) => "This model has no controls here yet. The system-wide equalizer and the voice changer work with it.",
                _ => "Connected.",
            }
            .into(),
        );
        ui.set_has_battery(self.caps.battery);
        ui.set_has_light(self.caps.light);
        ui.set_has_eq(self.own_eq());
        ui.set_has_auto_off(self.caps.auto_off);
        ui.set_has_sidetone(self.caps.sidetone != Sidetone::None);
        ui.set_sidetone_levels(self.caps.sidetone == Sidetone::Levels);
        let sidetone = d.sidetone.or(self.current.sidetone);
        ui.set_sidetone(sidetone.unwrap_or(0) as f32);
        ui.set_sidetone_known(sidetone.is_some());
        let off = d.auto_off.or(self.current.auto_off);
        put(&l.auto_off, AUTO_OFF.map(|(n, m)| choice(n, off == Some(m))));
        if !self.caps.light && ui.get_page() == "light" {
            ui.set_page("eq".into());
        }

        ui.set_eq_on(e.on);
        ui.set_in_headset(e.output == Output::Headset);
        put(&l.presets, self.preset_row(&e.preset).into_iter().map(|p| choice(p.preset.as_str(), p.preset == e.preset)));
        ui.set_preset(e.preset.as_str().into());
        ui.set_own_preset(self.s.presets.iter().any(|p| p.name == e.preset));
        let on = |f: &Found| match &d.matched {
            Some(m) if e.preset == MATCHED => m.source == f.entry.title(),
            _ => self.finder.taken.as_ref().is_some_and(|(path, name)| *path == f.entry.path && *name == e.preset),
        };
        let own = !self.finder.searching();
        put(
            &l.found,
            self.finder.shown().iter().enumerate().map(|(i, f)| FoundEq {
                name: f.entry.name.as_str().into(),
                about: match () {
                    _ if self.finder.clicked.as_ref() == Some(&f.entry.path) => "Loading…".into(),
                    _ if own && i == 0 && self.finder.own.len() > 1 => format!("Recommended, measured {}", f.entry.source()),
                    _ => format!("Measured {}", f.entry.source()),
                }
                .into(),
                line: f.line.as_str().into(),
                on: on(f),
            }),
        );
        ui.set_found_note(self.found_note().into());
        ui.set_found_count(self.finder.own.len() as i32);
        ui.set_matched_source(d.matched.as_ref().map(|m| m.source.as_str()).unwrap_or_default().into());
        ui.set_auto_preamp(e.auto_preamp);
        ui.set_own_curves(!self.s.same_curve);
        ui.set_many_curves(!self.own_eq());
        ui.set_preamp(eq::preamp(&e));
        ui.set_band_editing(self.editing);
        let b = e.bands[self.selected];
        put(
            &l.kinds,
            BandKind::ALL.map(|k| choice(k.label(), b.on && k == b.kind)).into_iter().chain([choice("Off", !b.on)]),
        );
        ui.set_band_freq(b.freq.to_string().into());
        ui.set_band_q(b.q);
        ui.set_noise(self.noise.is_some());
        let listening = self.listening();
        let into_cable = listening.is_some_and(Device::is_cable);
        let error = self.apo_error.as_ref().filter(|_| e.output == Output::System);
        let separate = self.separate_output();
        ui.set_system_note(
            match error {
                _ if into_cable => "Windows plays into the virtual cable, so you may hear nothing.".into(),
                Some(ApoError::NoDevice) if let Some(d) = listening => {
                    format!("The equalizer is not switched on for {} yet.", d.label())
                }
                None if let Some(d) = separate => {
                    format!("{} has its own settings, so it does not use this equalizer.", d.label())
                }
                e => e.map(ToString::to_string).unwrap_or_default(),
            }
            .into(),
        );
        ui.set_system_action(
            match error {
                _ if into_cable => "Choose output",
                Some(ApoError::NotInstalled) => "Set it up",
                Some(ApoError::NoDevice) => "Switch it on",
                Some(ApoError::Denied) => "Allow",
                Some(ApoError::Other(_)) => "Try again",
                None if separate.is_some() => "Use this equalizer",
                None => "",
            }
            .into(),
        );

        // Until it is known, nothing is offered.
        let there = self.installed.unwrap_or(ALL_THERE);
        ui.set_has_apo(there.equalizer);
        ui.set_want_apo(self.wants_apo());
        ui.set_want_voice(self.wants_voice());
        ui.set_setup_failed(self.setup_failed);
        ui.set_equalizer_here(there.equalizer && listening.is_some_and(|d| d.equalizer));
        ui.set_into_cable(into_cable);
        let speaking = self.windows.as_ref().and_then(Sound::speaking);
        ui.set_from_cable(speaking.is_some_and(Device::is_cable));
        ui.set_mic_name(self.microphone().map(Device::label).unwrap_or_default().into());
        ui.set_voice_here(there.equalizer && there.voice && self.microphone().is_some_and(|d| d.equalizer));
        ui.set_output_name(listening.map_or("Sound devices".into(), |d| if into_cable { "Virtual cable".into() } else { d.label() }).into());
        ui.set_output_kind(listening.map_or("speakers", |d| icon(d.kind)).into());
        let none = Sound::default();
        let w = self.windows.as_ref().unwrap_or(&none);
        let off = self.asleep();
        put(&l.sound_outputs, devices(&w.outputs, false, &off).into_iter().map(|d| card(d, &w.output, "Equalizer on")));
        put(&l.sound_inputs, devices(&w.inputs, true, &off).into_iter().map(|d| card(d, &w.input, if there.voice { "Voice changer ready" } else { "" })));
        ui.set_setup_busy(self.setup_busy);
        ui.set_setup_note(self.setup_note.as_str().into());

        let v = &self.s.voice;
        let own = v.custom.as_ref();
        let presets = VoicePreset::ALL.iter().map(|p| choice(p.label(), *p == v.preset && own.is_none()));
        put(&l.voices, presets.chain(self.s.voices.iter().map(|c| choice(c.name.as_str(), own.is_some_and(|o| o.name == c.name)))));
        ui.set_voice_running(self.voice_on);
        ui.set_voice_note(self.voice_note().into());
        ui.set_voice_action(self.voice_action().into());
        ui.set_pitch(v.pitch as f32);
        ui.set_voice_level(v.level as f32);
        ui.set_monitor(v.monitor);
        ui.set_denoise(v.denoise);
        ui.set_voice_autostart(v.autostart);

        put(&l.effects, EFFECTS.map(|(n, f)| choice(n, f == light.effect)));
        let [r, g, b] = light.color;
        ui.set_light_color(slint::Color::from_rgb_u8(r, g, b));
        ui.set_brightness(light.brightness as f32);
        ui.set_has_speed(matches!(light.effect, Effect::Breathing | Effect::Cycle));
        ui.set_speed(speed_of(light.period_ms));

        if pages {
            self.sync_setups();
        }
        let l = &self.s.locks;
        ui.set_locks(ModelRc::from([l.eq, l.light, l.sidetone, l.voice].as_slice()));

        ui.set_autostart(self.s.prefs.start_with_windows);
        ui.set_tray_style(self.s.prefs.battery_style.min(2).into());
        self.show_battery_colors();
        ui.set_show_headset(self.s.prefs.headset_icon);
        ui.set_show_mouse(self.s.prefs.mouse_icon);
        ui.set_show_keyboard(self.s.prefs.keyboard_icon);
        ui.set_follow_windows(self.s.prefs.daylight_auto);
        ui.set_reduce_motion(self.s.prefs.reduce_motion);
        ui.set_always_on_top(self.s.prefs.always_on_top);
        Theme::get(&self.ui).set_still(self.s.prefs.reduce_motion);
        let theme = Theme::get(&self.ui);
        theme.set_palette(i32::from(self.s.prefs.palette).min(theme.get_names().row_count() as i32 - 1));
        theme.set_daylight(self.daylight());
        self.show_accent();
        crate::Hub::get(&self.ui).set_hide_screens(self.s.prefs.hide_screens);

        self.sync_desk();
        if pages {
            self.sync_board();
            self.sync_tools();
        }
        let sony = crate::Inzone::get(&self.ui);
        let headset = match &self.name {
            _ if sony.get_online() && (!self.status.online || self.ui.get_selected_id() == sony.get_id()) =>
                format!("INZONE H9 II · {}%{}", sony.get_battery(), if sony.get_charging() { " · Charging" } else { "" }),
            Some(n) if state.is_empty() => n.clone(),
            Some(n) => format!("{n}: {state}"),
            None => "No headset connected".into(),
        };
        let used = self.setup();
        let profiles = self.setups().into_iter().map(|n| (n.clone(), used.as_ref() == Some(&n))).collect();
        let off = self.asleep();
        if let Some(t) = &mut self.tray {
            let list = |all: &[Device], input: bool, used: &Option<String>| {
                let row = |d: &Device| (d.id.clone(), d.label(), used.as_ref() == Some(&d.id));
                devices(all, input, &off).into_iter().map(row).collect()
            };
            let w = self.windows.as_ref().unwrap_or(&none);
            let (outputs, inputs) = (list(&w.outputs, false, &w.output), list(&w.inputs, true, &w.input));

            t.update(tray::State { eq_on: e.on, profiles, autopilot: self.s.desk.autopilot, outputs, inputs, headset });
        }
        self.refresh_batteries();
    }

    /// The colours of the battery icons, and what they look like.
    fn show_battery_colors(&self) {
        let (ui, p) = (self.ui(), &self.s.prefs);
        let colors: Vec<slint::Color> = (0..3).map(|k| {
            let [r, g, b] = tray::battery::color(&p.battery_colors, false, k, 100);
            slint::Color::from_rgb_u8(r, g, b)
        }).collect();
        if ui.get_samples().row_count() == 9 && ui.get_battery_by_charge() == p.battery_by_charge && ui.get_battery_colors().iter().eq(colors.iter().copied()) {
            return;
        }
        let samples: Vec<slint::Image> = (0..9u8).map(|i| {
            let level = [84, 52, 28][i as usize % 3];
            let pixels = tray::battery::pixels(i / 3, i % 3, level, tray::battery::color(&p.battery_colors, p.battery_by_charge, i % 3, level));
            slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pixels, 32, 32))
        }).collect();
        ui.set_samples(ModelRc::from(samples.as_slice()));
        ui.set_battery_colors(ModelRc::from(colors.as_slice()));
        ui.set_battery_by_charge(p.battery_by_charge);
    }

    /// Wire up every control once.
    fn connect(&mut self) {
        self.connect_hub();
        self.connect_inzone();
        self.connect_gear();
        input::connect(&self.ui);
        self.desk.lights = Some(self.connect_extras());
        self.desk.rig = Some(self.connect_rig());
        self.connect_desk();
        self.connect_power();
        self.connect_board();
        self.connect_tools();
        self.connect_hands();
        self.connect_wheel();
        self.connect_studio();
        self.connect_care();
        let l = &self.lists;
        let ui = self.ui();
        ui.set_version(env!("CARGO_PKG_VERSION").into());

        ui.set_nodes(ModelRc::from(l.nodes.clone()));
        ui.set_presets(ModelRc::from(l.presets.clone()));
        ui.set_band_kinds(ModelRc::from(l.kinds.clone()));
        ui.set_voices(ModelRc::from(l.voices.clone()));
        ui.set_found(ModelRc::from(l.found.clone()));
        ui.set_effects(ModelRc::from(l.effects.clone()));
        ui.set_auto_off(ModelRc::from(l.auto_off.clone()));
        ui.set_sound_outputs(ModelRc::from(l.sound_outputs.clone()));
        ui.set_sound_inputs(ModelRc::from(l.sound_inputs.clone()));

        // Later, not at once: hiding the window inside its own close event is not allowed to
        // touch the state that shows it.
        self.ui.window().on_close_requested(|| {
            post(State::close_requested);
            slint::CloseRequestResponse::KeepWindowShown
        });

        /// `on!(event(arguments) => |state| action)`
        macro_rules! on {
            ($name:ident($($arg:ident),*) => |$s:ident| $body:expr) => {
                ui.$name(move |$($arg),*| {
                    with(|$s| { $body; });
                });
            };
        }
        on!(on_close_message() => |s| { s.message_until = None; s.ui().set_message("".into()) });
        let panel = Endpoint::get(&self.ui);
        panel.on_volume(|v| { with(|s| s.change_volume(Some(v), None)); });
        crate::MicTest::get(&self.ui).on_run(|id| { with(|s| s.test_microphone(&id)); });
        panel.on_calibrate(|action| { with(|s| s.calibration(action.as_str())); });
        panel.on_mute(|v| { with(|s| s.change_volume(None, Some(v))); });
        panel.on_make_default(|| { with(|s| {
            if let Some(d) = s.selected_audio() { s.use_device(d.id.clone()); }
        }); });
        panel.on_edit(|field, v| { with(|s| s.edit_endpoint(field.as_str(), v)); });
        panel.on_presets(|| { with(|s| s.ui().set_sheet("endpoint-presets".into())); });
        panel.on_voices(|| { with(|s| s.ui().set_sheet("endpoint-voices".into())); });
        panel.on_band(|i,db| { with(|s| {
            if engine::demo() || !s.ui.get_speaker_eq() || !(0..10).contains(&i) { return; }
            let Some(d) = s.selected_audio() else { return };
            if d.kind == Kind::Microphone || d.id != Endpoint::get(&s.ui).get_id().as_str() {return;}
            let id = d.id.clone();
            let Some(mut fx) = s.s.endpoint_fx.get(&id).cloned().filter(|f| !f.shared && !f.bypass) else {return};
            let base = openperipherals::endpoint_fx::speaker_eq(&fx);
            let i = i as usize;
            let gain = (db - eq::response(&base,FREQS[i])).round().clamp(-12.,12.) as i8;
            if fx.speaker_trim[i] != gain {
                fx.speaker_trim[i] = gain;
                s.store_effects(id, fx);
            }
        }); });
        panel.on_transfer(|action| { with(|s| s.transfer_effects(action.as_str())); });
        panel.on_setup(|| { with(|s| s.ui().set_sheet("endpoint-setup".into())); });
        panel.on_enable_effects(|| { with(|s| {
            let Some(d) = s.selected_audio().cloned() else { return };
            if s.ui().get_sheet() != "endpoint-setup" || d.id != Endpoint::get(&s.ui).get_id().as_str() { return; }
            s.install(if d.kind == Kind::Microphone {
                Wanted { on: None, voice: Some(d), raw: s.s.board.raw }
            } else {
                Wanted { on: Some(d), ..Wanted::default() }
            });
        }); });

        on!(on_set_sidetone(v) => |s| s.edit(|d| d.sidetone = Some(v.round() as u8)));
        on!(on_set_auto_off(i) => |s| s.edit(|d| d.auto_off = Some(AUTO_OFF[i as usize].1)));

        on!(on_set_eq_on(v) => |s| s.edit_eq(|e| e.on = v));
        on!(on_set_in_headset(v) => |s| s.edit_eq(|e| e.output = if v { Output::Headset } else { Output::System }));
        on!(on_choose_preset(i) => |s| s.choose_preset(i as usize));
        on!(on_save_preset(name) => |s| s.save_preset(&name));
        on!(on_delete_preset() => |s| s.delete_preset());
        on!(on_set_own_curves(v) => |s| s.share_curve(!v));
        on!(on_set_auto_preamp(v) => |s| s.edit_eq(|e| { e.preamp = eq::preamp(e); e.auto_preamp = v; }));
        on!(on_set_preamp(v) => |s| s.edit_eq(|e| { e.preamp = v; e.auto_preamp = false; }));
        on!(on_set_band_editing(v) => |s| { s.editing = v; s.sync() });
        on!(on_set_band_kind(i) => |s| {
            let b = s.selected;
            s.edit_band(b, |b| match BandKind::ALL.get(i as usize) {
                Some(&k) => (b.kind, b.on) = (k, true),
                None => b.on = !b.on,
            })
        });
        on!(on_set_band_freq(t) => |s| match t.trim().parse::<f32>() {
            Ok(f) if f.is_finite() => { let b = s.selected; s.edit_band(b, |b| b.freq = f) }
            _ => s.say("Type a frequency between 20 and 20000."),
        });
        on!(on_set_band_q(v) => |s| { let b = s.selected; s.edit_band(b, |b| b.q = v) });
        on!(on_import_eq() => |_s| State::pick("Import equalizer", None, ("Equalizer text", "txt"), State::import_eq));
        on!(on_export_eq() => |s| {
            let e = s.eq();
            let text = apo::export(&e);
            State::pick("Export equalizer", Some(e.preset), ("Equalizer text", "txt"), |s, p| s.written(p, text))
        });
        on!(on_toggle_noise() => |s| s.toggle_noise());
        on!(on_open_found() => |s| s.open_found());
        on!(on_search_found(t) => |s| s.search(t.to_string()));
        on!(on_choose_found(i) => |s| s.choose_found(i as usize));
        on!(on_system_fix() => |s| if s.listening().is_some_and(Device::is_cable) {
            s.ui().set_sheet("sound".into())
        } else {
            s.system_fix()
        });
        on!(on_use_output(i) => |s| {
            let w = s.windows.as_ref();
            let id = w.and_then(|w| devices(&w.outputs, false, &s.asleep()).get(i as usize).map(|d| d.id.clone()));
            if let Some(id) = id { s.use_device(id) }
        });
        on!(on_use_input(i) => |s| {
            let w = s.windows.as_ref();
            let id = w.and_then(|w| devices(&w.inputs, true, &s.asleep()).get(i as usize).map(|d| d.id.clone()));
            if let Some(id) = id { s.use_device(id) }
        });
        on!(on_eq_hover(x, y) => |s| {
            let hover = (x >= 0.).then(|| s.nearest(x, y));
            if hover != s.hover {
                s.hover = hover;
                s.show_nodes(&s.eq());
            }
        });
        on!(on_eq_press(x, y) => |s| s.press(x, y));
        on!(on_eq_drag(x, y) => |s| s.pull(x, y));
        on!(on_eq_release() => |s| s.drag = None);
        on!(on_eq_scroll(v) => |s| if s.editing && let Some(i) = s.hover {
            s.selected = i;
            s.edit_band(i, |b| b.q = (b.q * if v > 0. { 1.12 } else { 1. / 1.12 } * 100.).round() / 100.)
        });
        on!(on_eq_reset() => |s| { let i = s.selected; s.drag = None; s.edit_band(i, |b| b.gain = 0.) });
        on!(on_eq_step(side, gain) => |s| s.step_band(side, gain));

        on!(on_open_setup() => |s| s.open_setup(0));
        on!(on_set_want_apo(v) => |s| { s.want_apo = Some(v); s.sync() });
        on!(on_set_want_voice(v) => |s| { s.want_voice = Some(v); s.sync() });
        on!(on_run_setup() => |s| s.finish_setup());
        on!(on_choose_device() => |s| s.run_setup(setup::choose_device));
        on!(on_open_link(page) => |_s| win::open(page.as_str()));

        on!(on_choose_voice(i) => |s| s.choose_voice(i as usize));
        on!(on_toggle_voice() => |s| s.set_voice(!s.voice_on));
        on!(on_fix_voice() => |s| s.fix_voice());
        on!(on_set_pitch(v) => |s| s.edit_voice(|p| p.pitch = v.round() as i8));
        on!(on_set_voice_level(v) => |s| s.edit_voice(|p| p.level = v.round() as u8));
        on!(on_set_monitor(v) => |s| s.edit_voice(|p| p.monitor = v));
        on!(on_set_denoise(v) => |s| s.edit_voice(|p| p.denoise = v));
        on!(on_set_voice_autostart(v) => |s| s.edit_voice(|p| p.autostart = v));

        on!(on_choose_effect(i) => |s| s.edit_light(|l| l.effect = EFFECTS[i as usize].1));
        on!(on_set_light_color(c) => |s| s.edit_light(|l| {
            l.color = [c.red(), c.green(), c.blue()];
            if matches!(l.effect, Effect::Off | Effect::Cycle) { l.effect = Effect::Solid; }
        }));
        on!(on_set_brightness(v) => |s| s.edit_light(|l| l.brightness = v.round() as u8));
        on!(on_set_speed(v) => |s| s.edit_light(|l| l.period_ms = period_of(v)));

        self.connect_setups();
        on!(on_import_profile() => |_s| State::pick("Import profile", None, ("Perimate profile", "json"), State::import_profile));
        on!(on_export_profile() => |s| {
            match s.s.profile.as_ref().and_then(|n| s.s.profiles.iter().find(|p| p.name == *n)) {
                Some(p) => {
                    let text = serde_json::to_string_pretty(p).unwrap_or_default();
                    State::pick("Export profile", Some(p.name.clone()), ("Perimate profile", "json"), |s, p| s.written(p, text))
                }
                None => s.say("Choose a profile first."),
            }
        });

        ui.set_languages(ModelRc::from(LANGUAGES.map(|l| SharedString::from(l.1)).as_slice()));
        on!(on_choose_language(i) => |s| {
            let Some(l) = LANGUAGES.get(i.max(0) as usize) else { return };
            s.s.prefs.language = l.0.into();
            s.speak();
            s.dirty();
        });
        self.speak();
        on!(on_copy_profile() => |s| {
            let code = s.s.profile.as_ref().and_then(|n| s.s.profiles.iter().find(|p| p.name == *n)).map(openperipherals::desk::profile_code);
            s.say(match code {
                Some(c) if win::copy_text(&c) => "Profile copied as a code. Paste it to a friend.",
                Some(_) => "Windows did not let the code be copied. Try again.",
                None => "Choose a profile first.",
            })
        });
        on!(on_paste_profile() => |s| match win::pasted_text().as_deref().and_then(openperipherals::desk::from_profile_code) {
            Some(p) => s.add_profile(p),
            None => s.say("There is no profile code in the clipboard. It starts with OPP1."),
        });
        on!(on_bring() => |s| match openperipherals::bring::hub() {
            Some(p) => s.bring(p),
            None => State::pick("Settings or macros of another app", None, ("Settings and macros", "*"), State::bring),
        });
        on!(on_lock(i) => |s| {
            let l = &mut s.s.locks;
            if let Some(b) = [&mut l.eq, &mut l.light, &mut l.sidetone, &mut l.voice].into_iter().nth(i.max(0) as usize) {
                *b = !*b;
            }
            s.dirty();
            s.sync();
        });

        on!(on_appearance(i, light) => |s| {
            let p = &mut s.s.prefs;
            p.palette = i.clamp(0, Theme::get(&s.ui).get_names().row_count() as i32 - 1) as u8;
            // Dark, light, or as Windows.
            p.daylight_auto = light == 2;
            if light < 2 { p.daylight = light == 1; }
            if light == 2 { s.light_apps = win::light_apps(); }
            s.dirty();
            s.sync();
            s.tint();
        });
        on!(on_set_accent(c) => |s| {
            s.s.prefs.accent = Some([c.red(), c.green(), c.blue()]);
            s.dirty();
            s.show_accent();
        });
        on!(on_no_accent() => |s| {
            s.s.prefs.accent = None;
            s.dirty();
            s.show_accent();
        });
        on!(on_battery_color(kind, c) => |s| {
            let p = &mut s.s.prefs;
            p.battery_by_charge = false;
            if let Some(own) = p.battery_colors.get_mut(kind.max(0) as usize) {
                *own = Some([c.red(), c.green(), c.blue()]);
            }
            s.dirty();
            s.sync();
            s.refresh_batteries();
        });
        on!(on_battery_option(i) => |s| {
            let prefs=&mut s.s.prefs;
            match i {
                0..=2 => prefs.battery_style=i as u8,
                3 => prefs.headset_icon=!prefs.headset_icon,
                4 => prefs.mouse_icon=!prefs.mouse_icon,
                5 => prefs.keyboard_icon=!prefs.keyboard_icon,
                6 => prefs.battery_by_charge=!prefs.battery_by_charge,
                7 => { prefs.battery_by_charge=false; prefs.battery_colors=[None;3]; }
                _=>return,
            }
            s.dirty();
            s.sync();
        });
        on!(on_set_autostart(v) => |s| {
            match win::set_autostart(v) {
                Ok(()) => { s.s.prefs.start_with_windows = v; s.dirty(); }
                Err(e) => s.say(format!("Start with Windows could not be changed: {e}")),
            }
            s.sync()
        });
        on!(on_set_reduce_motion(v) => |s| { s.s.prefs.reduce_motion = v; s.dirty(); s.sync() });
        on!(on_set_always_on_top(v) => |s| { s.s.prefs.always_on_top = v; s.dirty(); s.keep_on_top(); s.sync() });
        on!(on_open_folder() => |s| win::open(s.store.dir()));
        on!(on_quit() => |s| s.quit());
    }
}

/// A name Windows accepts for a file.
fn file_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let n = n.trim_matches(['.', ' ']);
    if n.is_empty() { "Perimate".into() } else { n.into() }
}

/// Changes nothing about the sound.
fn flat(e: &EqState) -> bool {
    !e.on || e.bands.iter().all(|b| b.gain == 0. && b.kind.has_gain())
}

fn icon(k: Kind) -> &'static str {
    match k {
        Kind::Headset => "headset",
        Kind::Headphones => "headphones",
        Kind::Speakers => "speakers",
        Kind::Screen => "screen",
        Kind::Microphone => "microphone",
        Kind::Virtual => "virtual",
    }
}

/// Those to choose from: real ones first. Nothing can be heard from a cable.
/// As in `build.rs`. The first is the one everything is written in.
const LANGUAGES: [(&str, &str); 6] = [("", "English"), ("de", "Deutsch"), ("es", "Español"), ("fr", "Français"), ("pt", "Português"), ("ro", "Română")];

const ALL_THERE: Installed = Installed { equalizer: true, voice: true, current: true, newest: true, library: Some(apo::ADDON) };

/// `off`: what belongs to a headset that is switched off, which Windows lists all the same.
fn devices<'a>(list: &'a [Device], input: bool, off: &std::collections::BTreeSet<String>) -> Vec<&'a Device> {
    let mut d: Vec<&Device> = list.iter().filter(|d| (input || !d.is_cable()) && !off.contains(&d.id)).collect();
    d.sort_by_key(|d| d.kind == Kind::Virtual);
    d
}

/// `ready` is said of a device Equalizer APO is switched on for.
fn card(d: &Device, used: &Option<String>, ready: &str) -> SoundDevice {
    SoundDevice {
        kind: icon(d.kind).into(),
        name: d.name.as_str().into(),
        maker: d.maker.as_str().into(),
        on: used.as_ref() == Some(&d.id),
        tag: if d.equalizer { ready } else { "" }.into(),
    }
}

/// The curve as a drawing 100 wide and 36 high, 20 Hz to 20 kHz.
fn small_curve(e: &EqState) -> String {
    let point = |i: i32| {
        let db = eq::response(e, 20. * 1000f32.powf(i as f32 / 40.));
        format!("{} {:.1} {:.1} ", if i == 0 { 'M' } else { 'L' }, i as f32 * 2.5, (18. - db * 1.8).clamp(2., 34.))
    };
    (0..=40).map(point).collect()
}

fn signed(v: f32) -> String {
    let v = (v * 10.).round() / 10. + 0.;
    if v > 0. { format!("+{v}") } else { format!("{v}") }
}

fn hertz(f: f32) -> String {
    if f >= 1000. { format!("{}k", (f / 100.).round() / 10.) } else { format!("{}", f.round()) }
}

/// 1 (slowest, 10 s) to 100 (fastest, half a second).
fn period_of(speed: f32) -> u16 {
    (10000. - (speed.clamp(1., 100.) - 1.) * 95.96) as u16
}

fn speed_of(period: u16) -> f32 {
    ((10000. - period as f32) / 95.96 + 1.).round().clamp(1., 100.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_survives_the_round_trip() {
        for s in [1., 50., 100.] {
            assert_eq!(speed_of(period_of(s)), s);
        }
    }

    #[test]
    fn small_curves_stay_in_their_picture() {
        let up = small_curve(&EqState::from_gains("x", &[12.; 10]));
        assert!(up.starts_with("M 0.0 2.0 L 2.5 "), "{up}");
        assert_eq!(up.matches('L').count(), 40);
        assert!(small_curve(&EqState::default()).contains("L 100.0 18.0"));
    }

    #[test]
    fn labels() {
        assert_eq!([signed(0.), signed(-0.0), signed(3.5), signed(-12.)], ["0", "0", "+3.5", "-12"]);
        assert_eq!([hertz(32.), hertz(1000.), hertz(3400.), hertz(16000.)], ["32", "1k", "3.4k", "16k"]);
        assert_eq!(file_name("a/b: c?."), "a_b_ c_");
    }
}
