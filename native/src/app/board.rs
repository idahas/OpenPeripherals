//! The soundboard, voices of one's own, and light that follows the sound.
use super::{Gap, State, choice, engine, extras, file_name, post, put, with};
use crate::{Board as Panel, Choice, MixerRow};
use openperipherals::{
    apo_device::{self, Place},
    board::{self, Player, Sound},
    game_state,
    model::*,
    pulse::{self, Pulse},
    ring,
    screen::Eye,
    setup::Wanted,
    sound::Kind,
    spectrum::Spectrum,
};
use slint::{Global, ModelRc, VecModel};
use std::{
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MOST: usize = 24;
/// A headset gets its colour by radio, so less often than the others.
const HEADSET_EVERY: Duration = Duration::from_millis(160);

#[derive(Default)]
pub(super) struct Runtime {
    player: Option<Player>,
    /// By file name.
    sounds: HashMap<String, Sound>,
    clips: Rc<VecModel<Choice>>,
    parts: Rc<VecModel<MixerRow>>,
    music: Option<Music>,
    music_retry: Option<Instant>,
    /// What the headset shows in this moment.
    pub(super) beat: Option<[u8; 3]>,
}

/// The chosen colour, and whether something more important shows now.
#[derive(Clone, Default)]
struct Wish {
    colour: Option<[u8; 3]>,
    /// The muted microphone comes first.
    wait: bool,
    /// Lights that keep their own colour.
    own: [bool; 2],
    rgb: Vec<String>,
    /// How bright the mouse and the microphone are, in percent.
    levels: [u8; 2],
}

/// Runs until dropped.
struct Music {
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    wish: Arc<Mutex<Wish>>,
    output: Option<String>,
    source: Source,
}

/// What the lights follow. The first that is wanted and has something to say wins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Source {
    Game,
    Screen,
    Sound,
}

impl Source {
    pub(super) fn name(self) -> &'static str {
        match self {
            Source::Game => "your game",
            Source::Screen => "the screen",
            Source::Sound => "the music",
        }
    }
}

enum Feed {
    Game(Instant),
    Screen(Eye),
    Sound(Spectrum, Pulse),
}

impl Feed {
    fn open(s: Source) -> Option<Feed> {
        Some(match s {
            Source::Game => Feed::Game(Instant::now()),
            Source::Screen => Feed::Screen(Eye::open()?),
            Source::Sound => Feed::Sound(Spectrum::start()?, Pulse::default()),
        })
    }
    fn look(&mut self, colour: Option<[u8; 3]>) -> Option<[u8; 3]> {
        match self {
            Feed::Game(since) => Some(game_state::colour(game_state::now()?, since.elapsed().as_secs_f32())),
            Feed::Screen(e) => e.look(),
            Feed::Sound(s, p) => Some(p.step(s.look()?, colour)),
        }
    }
    fn pause(&self) -> Duration {
        Duration::from_millis(if matches!(self, Feed::Screen(_)) { 100 } else { 50 })
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl State {
    // ---------- Voices of one's own ----------

    /// Whether what the user chose needs the newest add-on, which is not there yet.
    pub(super) fn needs_update(&self) -> bool {
        let there = self.installed.unwrap_or_default();
        let old = !there.current && ((self.voice_on && self.s.voice.custom.is_some()) || self.s.board.mic || self.s.voice.tools.gate > 0);
        there.voice && (old || !there.newest && self.s.voice.tools.dynamic())
    }

    /// The tools for the microphone work with and without the voice changer.
    pub(super) fn tools_in_mic(&self) -> bool {
        self.s.voice.tools != MicTools::default() && !self.leaving && matches!(self.voice_gap(), None | Some(Gap::Own))
    }

    /// The output that can sound like a room: one that is worn on the head.
    fn room_output(&self) -> Option<&openperipherals::sound::Device> {
        self.listening().filter(|d| matches!(d.kind, Kind::Headset | Kind::Headphones))
    }

    pub(super) fn room_lines(&self) -> String {
        match self.room_output().filter(|d| self.s.room > 0 && !self.leaving && !self.has_own_effects(d)) {
            Some(d) => openperipherals::endpoint_fx::only_for(&d.id, &openperipherals::apo::room(self.s.room)),
            None => String::new(),
        }
    }

    fn room_note(&self) -> &'static str {
        match self.room_output() {
            _ if self.s.room == 0 => "Stereo that seems to come from speakers in front of you. For games with surround sound, use the one from Windows.",
            Some(d) if self.has_own_effects(d) => "This output has a sound of its own, so the room is not heard. Let it follow the shared equalizer first.",
            Some(d) if !d.equalizer => "The equalizer for all of Windows is not switched on for this output yet.",
            _ => "",
        }
    }

    fn tools_note(&self) -> (&'static str, &'static str) {
        match self.voice_gap() {
            _ if self.s.voice.tools == MicTools::default() => ("They work with and without the voice changer, in every app.", ""),
            Some(Gap::NoMicrophone) => ("Connect a microphone first.", ""),
            Some(Gap::Setup) => ("Your microphone has to be set up for it once.", "Set up"),
            Some(Gap::Cable) => ("Windows listens to the virtual cable now. Choose your microphone.", "Choose"),
            _ if self.needs_update() => ("The first three need the new add-on.", "Update"),
            Some(Gap::Own) => ("This microphone has a tone of its own, so only the first three are used.", ""),
            _ => ("Everyone hears it.", ""),
        }
    }

    fn set_tool(&mut self, i: i32, v: f32) {
        let t = &mut self.s.voice.tools;
        match i {
            0 => t.compress = v.clamp(0., 100.) as u8,
            1 => t.deess = v.clamp(0., 100.) as u8,
            2..=4 => t.tone[i as usize - 2] = v.round().clamp(-12., 12.) as i8,
            5 => t.gate = v.clamp(0., 100.) as u8,
            _ => return,
        }
        t.sanitize();
        // Also once more when the last of them goes back to nothing.
        let soon = Instant::now() + Duration::from_millis(200);
        self.apo_due = Some(self.apo_due.map_or(soon, |t| t.max(soon)));
        self.dirty();
        self.sync();
    }

    pub(super) fn update_addon(&mut self) {
        let voice = self.microphone().cloned();
        if voice.is_none() {
            return self.say("Choose your microphone first.");
        }
        self.install(Wanted { on: None, voice, raw: self.s.board.raw });
    }

    pub(super) fn choose_voice(&mut self, i: usize) {
        let custom = i.checked_sub(VoicePreset::ALL.len()).and_then(|i| self.s.voices.get(i)).cloned();
        self.edit_voice(|v| {
            v.preset = VoicePreset::ALL.get(i).copied().unwrap_or_default();
            v.pitch = custom.as_ref().map_or(v.preset.pitch(), |c| c.pitch);
            v.custom = custom;
        });
    }

    /// The voice being made. It starts as a copy of nothing.
    fn edit_custom(&mut self, f: impl FnOnce(&mut CustomVoice)) {
        self.edit_voice(|v| {
            let mut c = v.custom.take().unwrap_or_else(|| CustomVoice { pitch: v.pitch, ..CustomVoice::default() });
            f(&mut c);
            v.preset = VoicePreset::Normal;
            v.pitch = c.pitch;
            v.custom = Some(c);
        });
    }

    fn save_custom(&mut self, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() || VoicePreset::ALL.iter().any(|p| p.label().eq_ignore_ascii_case(&name)) {
            return self.say("Give your voice a name of its own.");
        }
        self.edit_custom(|c| c.name = name.clone());
        let mut new = self.s.voice.custom.clone().unwrap_or_default();
        new.pitch = self.s.voice.pitch;
        match self.s.voices.iter_mut().find(|v| v.name == name) {
            Some(v) => *v = new,
            None => self.s.voices.push(new),
        }
        self.say(format!("Voice “{name}” saved"));
        self.dirty();
        self.sync();
    }

    fn delete_custom(&mut self) {
        let Some(name) = self.s.voice.custom.as_ref().map(|c| c.name.clone()) else { return };
        self.s.voices.retain(|v| v.name != name);
        self.edit_voice(|v| (v.custom, v.pitch) = (None, 0));
    }

    // ---------- Soundboard ----------

    /// The soundboard should be heard in the microphone, and can be.
    pub(super) fn board_in_mic(&self) -> bool {
        self.s.board.mic
            && !self.leaving
            && self.installed.is_some_and(|i| i.current)
            && matches!(self.voice_gap(), None | Some(Gap::Own))
    }

    fn sounds_dir(&self) -> PathBuf {
        self.store.dir().join("sounds")
    }

    fn ring_file(&self) -> PathBuf {
        // A copy with its own settings keeps to its own folder.
        if std::env::var_os("OPENPERIPHERALS_DIR").is_some() { self.store.dir().join("soundboard.bin") } else { ring::path() }
    }

    /// The add-on looks for the file only when it starts.
    pub(super) fn prepare_board(&self) {
        if let Err(e) = ring::Ring::create(&self.ring_file()) {
            eprintln!("{e}");
        }
    }

    fn add_clip(&mut self, from: PathBuf) {
        if self.s.board.clips.len() >= MOST {
            return self.say("The soundboard is full. Remove a sound first.");
        }
        let dir = self.sounds_dir();
        let name = from.file_stem().map(|n| n.to_string_lossy().chars().take(40).collect::<String>()).unwrap_or_default();
        let kind = from.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        thread::spawn(move || {
            let done = board::decode(&from).and_then(|sound| {
                let copy = || {
                    std::fs::create_dir_all(&dir)?;
                    let stem = file_name(&name);
                    let file = (1..).map(|i| if i == 1 { format!("{stem}.{kind}") } else { format!("{stem} {i}.{kind}") });
                    let file = file.into_iter().find(|f| !dir.join(f).exists()).unwrap_or_default();
                    std::fs::copy(&from, dir.join(&file))?;
                    Ok::<_, std::io::Error>(file)
                };
                Ok((copy().map_err(|e| format!("The sound could not be copied: {e}"))?, sound))
            });
            post(move |s| {
                match done {
                    Ok((file, sound)) => {
                        s.board.sounds.insert(file.clone(), sound);
                        s.s.board.clips.push(Clip { name, file });
                        s.dirty();
                        s.sync();
                    }
                    Err(e) => s.say(e),
                }
            });
        });
    }

    fn remove_clip(&mut self, i: usize) {
        if i >= self.s.board.clips.len() {
            return;
        }
        let c = self.s.board.clips.remove(i);
        self.board.sounds.remove(&c.file);
        // Only the app's own copy.
        let _ = std::fs::remove_file(self.sounds_dir().join(&c.file));
        self.dirty();
        self.sync();
    }

    pub(super) fn play_clip(&mut self, i: usize) {
        let Some(c) = self.s.board.clips.get(i).cloned() else {
            self.pop("No sound in that place", false);
            return self.say("There is no sound in that place yet.");
        };
        if let Some(sound) = self.board.sounds.get(&c.file).cloned() {
            return self.play_sound(sound);
        }
        let path = self.sounds_dir().join(&c.file);
        thread::spawn(move || {
            let sound = board::decode(&path);
            post(move |s| match sound {
                Ok(sound) => {
                    s.board.sounds.insert(c.file, sound.clone());
                    s.play_sound(sound);
                }
                Err(e) => s.say(format!("{}: {e}", c.name)),
            });
        });
    }

    fn play_sound(&mut self, sound: Sound) {
        let (file, mic) = (self.ring_file(), self.board_in_mic());
        let player = self.board.player.get_or_insert_with(|| Player::new(file, |e| post(move |s| s.say(e))));
        player.play(sound, self.s.board.volume, mic, self.s.board.ear);
    }

    pub(super) fn stop_sounds(&self) {
        if let Some(p) = &self.board.player {
            p.stop();
        }
    }

    pub(super) fn clip_named(&self, name: &str) -> Option<usize> {
        self.s.board.clips.iter().position(|c| c.name.eq_ignore_ascii_case(name))
    }

    fn board_note(&self) -> (String, &'static str) {
        if !self.s.board.mic {
            return ("Only you hear the sounds.".into(), "");
        }
        let there = self.installed.unwrap_or_default();
        match self.voice_gap() {
            _ if self.setup_busy => ("Setting up…".into(), ""),
            Some(Gap::Unknown) => ("Checking your microphone…".into(), ""),
            Some(Gap::NoMicrophone) => ("Windows shows no microphone. Plug one in.".into(), ""),
            Some(Gap::Cable) => ("Windows listens to the virtual cable, not to a microphone.".into(), ""),
            Some(Gap::Setup) => ("Your microphone needs the voice add-on first.".into(), "Set it up"),
            _ if !there.current => ("The voice add-on needs an update to carry sounds.".into(), "Update"),
            _ if !there.newest => ("An update of the voice add-on makes the sounds steadier and reaches Discord’s Studio profile too.".into(), "Update"),
            _ => match self.microphone() {
                Some(m) if apo_device::place(m.guid()).is_some_and(|p| (p == Place::Device) != self.s.board.raw) => {
                    let text = if self.s.board.raw { "Programs that take the microphone raw do not hear the sounds yet." } else { "The add-on is still in the place for raw programs." };
                    (text.into(), "Change it")
                }
                Some(m) => (format!("Everyone hears them through {}, except while it is muted.", m.label()), ""),
                None => Default::default(),
            },
        }
    }

    // ---------- Light with the sound ----------

    /// What the lights should follow now.
    pub(super) fn light_source(&self) -> Option<Source> {
        let d = &self.s.desk;
        match () {
            _ if d.off || self.leaving || self.desk.rest.is_some() => None,
            _ if d.game_light && game_state::now().is_some() => Some(Source::Game),
            _ if d.screen_light => Some(Source::Screen),
            _ if d.music_light => Some(Source::Sound),
            _ => None,
        }
    }

    pub(super) fn music_tick(&mut self) {
        if self.s.desk.game_light && !engine::demo() {
            game_state::listen();
        }
        let source = self.light_source();
        let want = source.is_some();
        let output = self.windows.as_ref().and_then(|w| w.output.clone()).filter(|_| source == Some(Source::Sound));
        let other = self.board.music.as_ref().is_some_and(|m| Some(m.source) != source);
        let over = other || self.board.music.as_ref().is_some_and(|m| m.output != output || m.ended.load(Ordering::Relaxed));
        if other {
            self.board.music_retry = None;
        }
        if self.board.music.is_some() && (!want || over) {
            self.board.music = None;
            if !want {
                self.board.beat = None;
                self.repaint();
            }
        }
        let Some(source) = source else { return };
        if self.board.music.is_some() || self.board.music_retry.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.board.music_retry = Some(Instant::now());
        let m = Music { stop: Default::default(), ended: Default::default(), wish: Default::default(), output, source };
        let (stop, ended, wish) = (m.stop.clone(), m.ended.clone(), m.wish.clone());
        let lights = self.desk.lights.clone().filter(|_| !engine::demo());
        let rig = self.desk.rig.clone();
        self.board.music = Some(m);
        self.wish_music();
        thread::spawn(move || {
            let (mut last, mut sent, mut shown) = ([[0; 3]; 2], [0; 3], [0; 3]);
            let (mut headset, mut looked) = (Instant::now(), [None::<Instant>; 2]);
            let mut feed = Feed::open(source);
            while !stop.load(Ordering::Relaxed)
                && let Some(feed) = feed.as_mut()
            {
                let Ok(want) = wish.lock().map(|w| w.clone()) else { break };
                let Some(now) = feed.look(want.colour) else { break };
                if !want.wait {
                    // Now and then also for a device that was plugged in meanwhile.
                    for (i, kind) in [extras::MOUSE, extras::ORB].into_iter().enumerate().filter(|(i, _)| !want.own[*i]) {
                        let now = now.map(|v| (v as u16 * want.levels[i] as u16 / 100) as u8);
                        let find = looked[i].is_none_or(|t| t.elapsed() > Duration::from_secs(10));
                        if let Some(t) = lights.as_ref().filter(|_| (now != last[i] || find) && !extras::PULSING[i].swap(true, Ordering::Relaxed)) {
                            last[i] = now;
                            if find {
                                looked[i] = Some(Instant::now());
                            }
                            t.send(extras::Job::Pulse(kind, find, now));
                        }
                    }
                    if let Some(t) = rig.as_ref().filter(|_| now != shown) {
                        shown = now;
                        let _ = t.send(super::rig::Job::Pulse(now, want.rgb.clone()));
                    }
                    let c = pulse::coarse(now);
                    if c != sent && headset.elapsed() >= HEADSET_EVERY {
                        (sent, headset) = (c, Instant::now());
                        let stop = stop.clone();
                        post(move |s| {
                            if !stop.load(Ordering::Relaxed) && s.light_source() == Some(source) {
                                s.board.beat = Some(c);
                                if s.caps.light && s.status.online {
                                    s.send();
                                }
                            }
                        });
                    }
                }
                thread::sleep(feed.pause());
            }
            ended.store(true, Ordering::Relaxed);
        });
    }

    /// Before the app ends: a headset would otherwise keep the colour of the last beat.
    pub(super) fn rest_lights(&mut self) {
        let music = self.board.music.take().is_some();
        self.board.beat = None;
        let dark = self.end_rest();
        if music || dark || self.muted_red() {
            if music || self.muted_red() {
                self.desk.muted = None;
                self.repaint();
            }
            // The Yeti Orb takes half a second.
            thread::sleep(Duration::from_millis(700));
        }
    }

    /// Tell the light which colour it has, and to wait while a muted microphone shows red.
    pub(super) fn wish_music(&self) {
        if let Some(m) = &self.board.music
            && let Ok(mut w) = m.wish.lock()
        {
            let d = &self.s.desk;
            *w = Wish { colour: d.color.filter(|c| *c != RAINBOW), wait: self.muted_red(), own: d.own_lights, rgb: d.own_rgb.iter().cloned().collect(),
                levels: [extras::MOUSE, extras::ORB].map(|k| d.level(extras::key(k))) };
        }
    }

    pub(super) fn music_plays(&self) -> bool {
        self.board.music.is_some()
    }

    // ---------- The window ----------

    pub(super) fn sync_board(&self) {
        let (ui, b, v) = (Panel::get(&self.ui), &self.s.board, &self.s.voice);
        put(&self.board.clips, b.clips.iter().map(|c| choice(c.name.as_str(), false)));
        let parts = v.custom.as_ref().map(|c| c.parts).unwrap_or_default();
        put(
            &self.board.parts,
            PARTS.iter().zip(parts).map(|(n, a)| MixerRow { place: 0, name: (*n).into(), level: a as f32, muted: false, playing: a > 0, group: "".into() }),
        );
        ui.set_mic(b.mic);
        ui.set_ear(b.ear);
        ui.set_raw(b.raw);
        ui.set_volume(b.volume as f32);
        let t = v.tools;
        ui.set_tools(ModelRc::from([t.compress as f32, t.deess as f32, t.tone[0] as f32, t.tone[1] as f32, t.tone[2] as f32, t.gate as f32].as_slice()));
        let (note, action) = self.tools_note();
        ui.set_tools_note(note.into());
        ui.set_tools_action(action.into());
        ui.set_room(if self.room_output().is_some() { self.s.room as f32 } else { -1. });
        ui.set_room_note(self.room_note().into());
        let (note, action) = self.board_note();
        ui.set_note(note.into());
        ui.set_action(action.into());
        ui.set_voice(v.custom.as_ref().map(|c| c.name.as_str()).unwrap_or_default().into());
        ui.set_saved(v.custom.as_ref().is_some_and(|c| self.s.voices.iter().any(|s| s.name == c.name)));
        ui.set_changed(v.custom.is_some());
    }

    pub(super) fn connect_board(&self) {
        let ui = Panel::get(&self.ui);
        ui.set_clips(ModelRc::from(self.board.clips.clone()));
        ui.set_parts(ModelRc::from(self.board.parts.clone()));
        macro_rules! on {
            ($name:ident($($arg:ident),*) => |$s:ident| $body:expr) => {
                ui.$name(move |$($arg),*| {
                    with(|$s| { $body; });
                });
            };
        }
        on!(on_play(i) => |s| s.play_clip(i as usize));
        on!(on_stop() => |s| s.stop_sounds());
        on!(on_remove(i) => |s| s.remove_clip(i as usize));
        on!(on_first(i) => |s| if (i as usize) < s.s.board.clips.len() {
            s.s.board.clips[..=i as usize].rotate_right(1);
            s.dirty();
            s.sync()
        });
        on!(on_add() => |_s| State::pick_sound());
        on!(on_set_mic(v) => |s| {
            s.s.board.mic = v;
            s.apo_due = Some(Instant::now());
            s.dirty();
            s.sync()
        });
        on!(on_set_ear(v) => |s| { s.s.board.ear = v; s.dirty(); s.sync() });
        on!(on_set_raw(v) => |s| { s.s.board.raw = v; s.dirty(); s.sync() });
        on!(on_set_volume(v) => |s| { s.s.board.volume = v.round() as u8; s.dirty(); s.sync() });
        on!(on_fix() => |s| s.update_addon());
        on!(on_set_part(i, v) => |s| s.edit_custom(|c| if let Some(p) = c.parts.get_mut(i as usize) { *p = v.round() as u8 }));
        on!(on_set_pitch(v) => |s| s.edit_custom(|c| c.pitch = v.round() as i8));
        on!(on_save_voice(name) => |s| s.save_custom(&name));
        on!(on_delete_voice() => |s| s.delete_custom());
        on!(on_set_tool(i, v) => |s| s.set_tool(i, v));
        on!(on_fix_tools() => |s| s.fix_voice());
        on!(on_set_room(v) => |s| {
            s.s.room = v.round().clamp(0., 100.) as u8;
            let soon = Instant::now() + Duration::from_millis(120);
            s.apo_due = Some(s.apo_due.map_or(soon, |t| t.max(soon)));
            s.dirty();
            s.sync();
        });
        on!(on_windows_surround() => |_s| openperipherals::win::open("ms-settings:sound-defaultoutputproperties"));
    }

    fn pick_sound() {
        let d = rfd::FileDialog::new().set_title("Add a sound").add_filter("Sounds", &board::KINDS);
        thread::spawn(move || {
            if let Some(p) = d.pick_file() {
                post(move |s| s.add_clip(p));
            }
        });
    }
}
