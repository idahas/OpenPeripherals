//! What the app can be told to do. Shortcuts, the quick panel, the phone and scripts all use these
//! short texts, such as `mute`, `volume +5` or `scene Music`.

/// One thing to choose from a list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub title: String,
    pub about: String,
    pub command: String,
    /// It can be turned up and down: the command then takes a number at its end.
    pub level: Option<i32>,
    /// More words it is found by.
    pub words: &'static str,
}

/// Title, what it is, command, more words.
pub const FIXED: [(&str, &str, &str, &str); 55] = [
    ("Mute my microphone", "Microphone", "mute", "mic unmute"),
    ("Push to talk", "Microphone · for hold: on only while you hold the button", "talk", "ptt mic"),
    ("Play / pause", "Media", "play", "music stop"),
    ("Next track", "Media", "next", "music skip"),
    ("Previous track", "Media", "previous", "music back"),
    ("Stop the music", "Media", "stop-music", "pause silence"),
    ("Volume up", "Volume", "volume +5", "louder"),
    ("Volume down", "Volume", "volume -5", "quieter"),
    ("Mute speakers", "Volume", "speakers", "sound output silence"),
    ("App in front louder", "Volume", "front +10", "game volume up"),
    ("App in front quieter", "Volume", "front -10", "game volume down"),
    ("Mute app in front", "Volume", "front-mute", "game silence"),
    ("Games louder", "Volume", "game +10", "group"),
    ("Games quieter", "Volume", "game -10", "group"),
    ("Chat louder", "Volume", "chat +10", "group discord voice"),
    ("Chat quieter", "Volume", "chat -10", "group discord voice"),
    ("Music louder", "Volume", "music +10", "group spotify"),
    ("Music quieter", "Volume", "music -10", "group spotify"),
    ("Next output", "Sound devices", "next-output", "speakers headphones switch device cycle"),
    ("Next microphone", "Sound devices", "next-input", "mic switch device cycle"),
    ("Equalizer on or off", "Equalizer", "equalizer", "eq bypass"),
    ("More bass", "Equalizer", "bass +1", "eq low"),
    ("Less bass", "Equalizer", "bass -1", "eq low"),
    ("More treble", "Equalizer", "treble +1", "eq high bright"),
    ("Less treble", "Equalizer", "treble -1", "eq high bright"),
    ("Voice changer on or off", "Voice", "voice", "effect"),
    ("Stop all sounds", "Soundboard", "stop-sounds", "silence clips"),
    ("Next scene", "Scenes", "next-scene", "switch"),
    ("Autopilot on or off", "Scenes", "autopilot", "rules automatic"),
    ("Desk on or off", "Scenes", "desk", "lights"),
    ("Lights follow the music", "Lights", "music-lights", "rgb beat"),
    ("Mouse DPI up", "Mouse", "dpi +1", "sensitivity faster"),
    ("Mouse DPI down", "Mouse", "dpi -1", "sensitivity slower"),
    ("Fix my sound", "Finds out why you hear nothing or nobody hears you", "show fix", "repair problem broken help no audio"),
    ("Put the PC to sleep", "PC", "sleep", "standby suspend"),
    ("Record the game or app", "PC · Xbox Game Bar", "record", "video capture clip"),
    ("Show the desktop", "PC", "desktop", "minimize windows"),
    ("Clipboard history", "PC", "clipboard", "paste copy"),
    ("Keep the window in front on top", "PC", "pin", "always above"),
    ("Screens brighter", "Screens", "brightness +10", "monitor"),
    ("Screens darker", "Screens", "brightness -10", "monitor dim"),
    ("Stop the music in 30 minutes", "Timer", "timer 30 stop-music", "sleep"),
    ("PC to sleep in 60 minutes", "Timer", "timer 60 sleep", "standby"),
    ("Cancel the timer", "Timer", "timer off", "stop"),
    ("Shortcuts on or off", "OpenPeripherals", "pause-shortcuts", "disable hotkeys"),
    ("Quick panel", "OpenPeripherals", "panel", "search"),
    ("Open OpenPeripherals", "OpenPeripherals", "window", "main show"),
    ("Everyday buttons and timer", "Open", "show quick", "control tiles"),
    ("Shortcuts", "Open", "show shortcuts", "keys hotkeys macros buttons"),
    ("Sound devices and their order", "Open", "show devices", "ranking priority"),
    ("Games", "Open", "show games", "setup profile"),
    ("Phone remote", "Open", "show phone", "mobile stream deck qr"),
    ("App volumes", "Open", "show mixer", "mixer"),
    ("Soundboard", "Open", "show board", "clips"),
    ("Scenes and lights", "Open", "show desk", "colour color"),
];

pub fn fixed() -> impl Iterator<Item = Item> {
    FIXED.iter().map(|(title, about, command, words)| Item {
        title: (*title).into(),
        about: (*about).into(),
        command: (*command).into(),
        level: None,
        words,
    })
}

/// Which items fit the words, the best first. Without words all of them, as they are.
pub fn search(items: &[Item], text: &str) -> Vec<usize> {
    let words: Vec<String> = text.to_lowercase().split_whitespace().map(Into::into).collect();
    let mut found: Vec<(u32, usize)> = vec![];
    for (i, item) in items.iter().enumerate() {
        let title = item.title.to_lowercase();
        let rest = format!("{} {}", item.about.to_lowercase(), item.words);
        let score = |w: &String| {
            let starts = |t: &str| t.split(|c: char| !c.is_alphanumeric()).any(|p| p.starts_with(w.as_str()));
            if title.starts_with(w.as_str()) {
                Some(0)
            } else if starts(&title) {
                Some(1)
            } else if starts(&rest) {
                Some(3)
            } else {
                // In the middle of a word only for more than a letter or two.
                (w.len() > 2 && (title.contains(w.as_str()) || rest.contains(w.as_str()))).then_some(5)
            }
        };
        if let Some(sum) = words.iter().map(score).sum::<Option<u32>>() {
            found.push((sum, i));
        }
    }
    found.sort();
    found.into_iter().map(|f| f.1).collect()
}

/// "+5", "-5" or "40", from where it is now.
pub fn turned(text: &str, now: i32) -> Option<i32> {
    let n: i32 = text.trim().parse().ok()?;
    let to = if text.trim().starts_with(['+', '-']) { now.saturating_add(n) } else { n };
    Some(to.clamp(0, 100))
}

/// "30 sleep": minutes, and what to do then. Only what is harmless when nobody is there.
pub fn timer(text: &str) -> Option<(u64, &str)> {
    let (minutes, what) = text.trim().split_once(' ')?;
    let minutes = minutes.parse().ok().filter(|m| (1..=720).contains(m))?;
    ["stop-music", "sleep"].contains(&what.trim()).then_some((minutes, what.trim()))
}

/// Shortcuts to start from: name, what a tap, a double tap and a hold do.
pub const IDEAS: [(&str, &[&str], &[&str], &[&str]); 6] = [
    ("Tap mutes, hold talks", &["mute"], &[], &["talk"]),
    ("One key for music", &["play"], &["next"], &["previous"]),
    ("Next output, hold mutes", &["next-output"], &["equalizer"], &["speakers"]),
    ("Game quieter or louder", &["front -10"], &["front +10"], &["front-mute"]),
    ("Next scene, hold for lights", &["next-scene"], &[], &["music-lights"]),
    ("Mouse slower or faster", &["dpi -1"], &["dpi +1"], &[]),
];

/// Sends keys or text. Several of these in a row are what some games forbid.
pub fn types(step: &str) -> bool {
    step.starts_with("keys ") || step.starts_with("type ")
}

/// Whether the phone may ask for it. Nothing that types, opens or installs.
pub fn for_phone(command: &str) -> bool {
    let what = command.split(' ').next().unwrap_or_default();
    [
        "mute", "play", "next", "previous", "volume", "speakers", "front", "front-mute", "game", "chat", "music", "app", "app-mute",
        "next-output", "next-input", "output", "equalizer", "voice", "sound", "stop-sounds", "scene", "next-scene",
    ]
    .contains(&what)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_obvious_thing_comes_first() {
        let mut items: Vec<Item> = fixed().collect();
        items.push(Item { title: "Discord volume".into(), about: "App".into(), command: "app discord.exe".into(), level: Some(60), words: "" });
        let first = |t: &str| search(&items, t).first().map(|i| items[*i].command.clone()).unwrap_or_default();
        assert_eq!(first("mute"), "mute");
        assert_eq!(first("discord vol"), "app discord.exe");
        assert_eq!(first("bass"), "bass +1");
        assert_eq!(first("no audio"), "show fix");
        assert_eq!(first("PTT"), "talk");
        assert_eq!(first("zzz"), "");
        assert_eq!(search(&items, " ").len(), items.len());
    }

    #[test]
    fn a_timer_does_only_harmless_things() {
        assert_eq!(timer("30 sleep"), Some((30, "sleep")));
        for t in ["", "30", "0 sleep", "-5 sleep", "9999 sleep", "30 open calc.exe", "30 type hello", "30 lock", "x sleep"] {
            assert_eq!(timer(t), None, "{t}");
        }
    }

    #[test]
    fn everything_offered_is_a_known_command() {
        let known: Vec<&str> = FIXED.iter().map(|f| f.2).collect();
        for step in IDEAS.iter().flat_map(|i| i.1.iter().chain(i.2).chain(i.3)).chain(&crate::model::TILES) {
            assert!(known.contains(step), "{step}");
        }
        let mut once = known.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), known.len());
    }

    #[test]
    fn numbers_are_steps_or_places() {
        assert_eq!([turned("+5", 98), turned("-10", 4), turned("40", 4), turned("x", 4)], [Some(100), Some(0), Some(40), None]);
    }

    #[test]
    fn a_phone_cannot_type_or_open() {
        assert!(for_phone("scene Music") && for_phone("volume +5"));
        for c in ["lock", "sleep", "timer 5 sleep", "type hello", "keys Ctrl+A", "open calc.exe", "show fix", "restart-sound", "setup-game x.exe", ""] {
            assert!(!for_phone(c), "{c}");
        }
    }
}
