//! The volume of each program as the user left it, and three groups that turn several at once.
use crate::{mixer::App, model::Control};
use std::collections::BTreeMap;

pub const GROUPS: [&str; 4] = ["Game", "Chat", "Music", "Other"];
const CHAT: [&str; 14] = [
    "discord.exe", "discordptb.exe", "discordcanary.exe", "ts3client_win64.exe", "teamspeak.exe", "ms-teams.exe", "teams.exe", "zoom.exe",
    "slack.exe", "skype.exe", "whatsapp.exe", "telegram.exe", "signal.exe", "mumble.exe",
];
const MUSIC: [&str; 14] = [
    "spotify.exe", "chrome.exe", "firefox.exe", "msedge.exe", "opera.exe", "brave.exe", "vivaldi.exe", "vlc.exe", "itunes.exe",
    "applemusic.exe", "tidal.exe", "foobar2000.exe", "deezer.exe", "wmplayer.exe",
];

pub fn group(c: &Control, exe: &str) -> usize {
    if let Some(g) = c.levels.get(exe).and_then(|l| l.group) {
        return (g as usize).min(3);
    }
    if c.known_games.iter().any(|g| g == exe) || crate::games::known(exe).is_some() {
        0
    } else if CHAT.contains(&exe) {
        1
    } else if MUSIC.contains(&exe) {
        2
    } else {
        3
    }
}

/// Between games and chat in one number: below zero more game, above more chat.
pub fn balance(c: &Control) -> i32 {
    let (game, chat) = (i32::from(c.groups[0]), i32::from(c.groups[1]));
    match game.max(chat) {
        0 => 0,
        top => ((chat - game) as f32 * 100. / top as f32).round() as i32,
    }
}

/// The louder side stays as loud as it is, the other goes down. So nothing gets suddenly loud.
pub fn lean(c: &mut Control, to: i32) {
    let to = to.clamp(-100, 100);
    let top = match c.groups[0].max(c.groups[1]) {
        0 => 100,
        top => i32::from(top),
    };
    c.groups[0] = ((top * (100 - to.max(0)) + 50) / 100) as u8;
    c.groups[1] = ((top * (100 + to.min(0)) + 50) / 100) as u8;
}

fn part(c: &Control, exe: &str) -> i32 {
    c.groups.get(group(c, exe)).map_or(100, |g| *g as i32)
}

/// What Windows should show for a program.
fn wanted(c: &Control, exe: &str) -> Option<(i32, bool)> {
    c.levels.get(exe).and_then(|l| Some(((l.level? as i32 * part(c, exe) + 50) / 100, l.muted)))
}

pub type Change = (String, i32, bool);

#[derive(Default)]
pub struct Levels {
    /// What Windows showed last, for the programs that have sound now.
    seen: BTreeMap<String, (i32, bool)>,
    output: Option<String>,
}

impl Levels {
    fn keep(c: &mut Control, exe: &str, level: i32, muted: bool) -> bool {
        let part = part(c, exe);
        let l = c.levels.entry(exe.into()).or_default();
        let before = l.clone();
        // At nothing the program's own level cannot be told.
        if part > 0 {
            l.level = Some((level * 100 / part).clamp(0, 100) as u8);
        }
        l.muted = muted;
        *l != before
    }

    /// Compare with what is there now. Returns what to change in Windows, and whether there is
    /// something new to save.
    pub fn look(&mut self, c: &mut Control, output: &str, now: &[App]) -> (Vec<Change>, bool) {
        // The first look only learns: the user may have changed something while the app was closed.
        let first = self.output.is_none();
        if self.output.as_deref() != Some(output) {
            self.output = Some(output.into());
            self.seen.clear();
        }
        let (mut change, mut save) = (vec![], false);
        let mut seen = BTreeMap::new();
        for a in now {
            let is = (a.level, a.muted);
            let next = match (self.seen.get(&a.exe), wanted(c, &a.exe)) {
                // Came just now, and is known.
                (None, Some(want)) if !first && (c.remember || part(c, &a.exe) != 100) => {
                    if want != is {
                        change.push((a.exe.clone(), want.0, want.1));
                    }
                    want
                }
                (None, None) if !first => {
                    // New: its level counts as its own, also in a group that is turned down.
                    c.levels.entry(a.exe.clone()).or_default().level = Some(a.level.clamp(0, 100) as u8);
                    save = true;
                    let want = wanted(c, &a.exe).unwrap_or(is);
                    if want.0 != is.0 {
                        change.push((a.exe.clone(), want.0, is.1));
                    }
                    (want.0, is.1)
                }
                (Some(before), _) if *before == is => is,
                // Changed in Windows or by the program itself.
                _ => {
                    save |= Levels::keep(c, &a.exe, is.0, is.1);
                    is
                }
            };
            seen.insert(a.exe.clone(), next);
        }
        self.seen = seen;
        (change, save)
    }

    /// Changed in this app.
    pub fn set(&mut self, c: &mut Control, exe: &str, level: i32, muted: bool) {
        Levels::keep(c, exe, level, muted);
        self.seen.insert(exe.into(), (level, muted));
    }

    /// A group was turned, or a program moved to another one.
    pub fn regroup(&mut self, c: &mut Control, change: impl FnOnce(&mut Control)) -> Vec<Change> {
        for (exe, (level, muted)) in &self.seen {
            if wanted(c, exe).is_none() {
                Levels::keep(c, exe, *level, *muted);
            }
        }
        change(c);
        let mut out = vec![];
        for (exe, is) in &mut self.seen {
            if let Some(want) = wanted(c, exe).filter(|w| w != is) {
                *is = want;
                out.push((exe.clone(), want.0, want.1));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_and_chat_in_one_number() {
        let mut c = Control::default();
        for (to, groups) in [(0, [100, 100]), (30, [70, 100]), (-40, [100, 60]), (500, [0, 100])] {
            lean(&mut c, to);
            assert_eq!([c.groups[0], c.groups[1]], groups);
            assert_eq!(balance(&c), to.min(100));
        }
        assert_eq!(c.groups[2], 100, "music stays");
        // Both were turned down: that is as loud as it gets.
        c.groups = [40, 40, 100];
        lean(&mut c, 50);
        assert_eq!((c.groups, balance(&c)), ([20, 40, 100], 50));
        lean(&mut c, 0);
        assert_eq!(c.groups, [40, 40, 100]);
    }

    fn app(exe: &str, level: i32) -> App {
        App { exe: exe.into(), level, muted: false, playing: true }
    }

    #[test]
    fn a_program_gets_its_level_back() {
        let (mut c, mut l) = (Control::default(), Levels::default());
        assert_eq!(l.look(&mut c, "a", &[app("spotify.exe", 40)]), (vec![], true));
        assert_eq!(l.look(&mut c, "a", &[]), (vec![], false));
        assert_eq!(l.look(&mut c, "a", &[app("spotify.exe", 100)]), (vec![("spotify.exe".into(), 40, false)], false));
        // The user turns it in Windows.
        assert_eq!(l.look(&mut c, "a", &[app("spotify.exe", 70)]), (vec![], true));
        // Another output, where Windows has it at full.
        assert_eq!(l.look(&mut c, "b", &[app("spotify.exe", 100)]).0, [("spotify.exe".into(), 70, false)]);
        // After a restart of this app what Windows says counts.
        assert_eq!(Levels::default().look(&mut c, "b", &[app("spotify.exe", 20)]), (vec![], true));
    }

    #[test]
    fn groups_turn_their_programs_and_nothing_gets_lost() {
        let (mut c, mut l) = (Control::default(), Levels::default());
        let all = [app("spotify.exe", 80), app("discord.exe", 60), app("dota2.exe", 100), app("x.exe", 50)];
        l.look(&mut c, "a", &all);
        assert_eq!(l.regroup(&mut c, |c| c.groups[2] = 50), [("spotify.exe".into(), 40, false)]);
        assert_eq!(l.regroup(&mut c, |c| c.groups[2] = 0), [("spotify.exe".into(), 0, false)]);
        assert_eq!(l.regroup(&mut c, |c| c.groups[2] = 100), [("spotify.exe".into(), 80, false)]);
        assert_eq!(l.regroup(&mut c, |c| c.groups[0] = 30), [("dota2.exe".into(), 30, false)]);
        // A new game while games are turned down.
        assert_eq!(l.look(&mut c, "a", &[app("cs2.exe", 100)]).0, [("cs2.exe".into(), 30, false)]);
        assert_eq!(c.levels["cs2.exe"].level, Some(100));
    }

    #[test]
    fn muting_is_kept_too() {
        let (mut c, mut l) = (Control::default(), Levels::default());
        l.look(&mut c, "a", &[app("discord.exe", 60)]);
        l.set(&mut c, "discord.exe", 60, true);
        l.look(&mut c, "a", &[]);
        assert_eq!(l.look(&mut c, "a", &[app("discord.exe", 60)]).0, [("discord.exe".into(), 60, true)]);
    }
}
