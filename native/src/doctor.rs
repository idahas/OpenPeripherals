//! Finds out why there is no sound, or why nobody hears the user.
use crate::{mixer, sound::{self, Volume}, win};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub level: i32,
    pub muted: bool,
}

/// What was looked at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub service: bool,
    pub output: Option<Part>,
    /// Windows plays into a virtual cable.
    pub cable: bool,
    pub input: Option<Part>,
    /// Calls use another microphone.
    pub calls: Option<(String, String)>,
    /// Programs that are muted or nearly silent: file name, level, muted.
    pub quiet: Vec<(String, i32, bool)>,
    /// What the app itself knows of the equalizer.
    pub equalizer: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Finding {
    pub text: String,
    pub good: bool,
    /// What the button says, and what it does.
    pub fix: Option<(&'static str, String)>,
}

/// Takes a moment; not for the window's thread.
pub fn look(equalizer: Option<String>, routes: &mixer::Routes) -> Facts {
    let mut f = Facts { service: win::audio_runs(), equalizer, ..Facts::default() };
    let Some(s) = sound::read() else { return f };
    let part = |d: &sound::Device| {
        let (level, muted) = Volume::open(&d.id).and_then(|v| v.read()).ok()?;
        Some(Part { name: d.label(), level, muted })
    };
    f.output = s.listening().and_then(part);
    f.cable = s.listening().is_some_and(|d| d.is_cable());
    f.input = s.speaking().and_then(part);
    f.calls = s.calling().zip(s.speaking()).map(|(c, i)| (c.label(), i.id.clone()));
    let apps = s.output.as_deref().and_then(|o| mixer::read(o, routes).ok()).unwrap_or_default();
    f.quiet = apps.into_iter().filter(|a| a.muted || a.level < 5).map(|a| (a.exe, a.level, a.muted)).collect();
    f
}

pub fn judge(f: &Facts) -> Vec<Finding> {
    let good = |text: String| Finding { text, good: true, fix: None };
    let bad = |text: String, fix: &'static str, command: &str| Finding { text, good: false, fix: Some((fix, command.into())) };
    if !f.service {
        return vec![bad("Windows' sound service is not running.".into(), "Restart it", "restart-sound")];
    }
    let mut all = vec![];
    match &f.output {
        None => all.push(bad("Windows has nothing to play sound with. Plug in or switch on your headphones or speakers.".into(), "Sound devices", "show sound")),
        Some(_) if f.cable => all.push(bad("Windows plays into a virtual cable, so you hear nothing.".into(), "Choose output", "show sound")),
        Some(o) => {
            let before = all.len();
            if o.muted {
                all.push(bad(format!("{} is muted.", o.name), "Unmute", "speakers off"));
            }
            if o.level < 5 {
                all.push(bad(format!("{} is at {}%.", o.name, o.level), "Set to 30%", "volume 30"));
            }
            if all.len() == before {
                all.push(good(format!("You hear sound through {} at {}%.", o.name, o.level)));
            }
        }
    }
    for (exe, level, muted) in &f.quiet {
        let name = mixer::name(exe);
        if *muted {
            all.push(bad(format!("{name} is muted."), "Unmute", &format!("app-mute {exe} off")));
        }
        if *level < 5 {
            all.push(bad(format!("{name} is at {level}%."), "Set to 60%", &format!("app {exe} 60")));
        }
    }
    match &f.input {
        None => all.push(bad("Windows has no microphone. Plug one in.".into(), "Sound devices", "show sound")),
        Some(i) => {
            let before = all.len();
            if i.muted {
                all.push(bad(format!("Your microphone {} is muted.", i.name), "Unmute", "mute off"));
            }
            if i.level < 20 {
                all.push(bad(format!("Your microphone {} is at {}%.", i.name, i.level), "Set to 80%", "mic 80"));
            }
            if all.len() == before {
                all.push(good(format!("Others hear you through {} at {}%.", i.name, i.level)));
            }
        }
    }
    if let Some((name, id)) = &f.calls {
        all.push(bad(format!("Calls use another microphone: {name}."), "Use the same", &format!("input {id}")));
    }
    if let Some(e) = &f.equalizer {
        all.push(bad(e.clone(), "Fix it", "fix-equalizer"));
    }
    all
}

/// Can be done without asking: nothing that opens a window or asks Windows for permission.
pub fn simple(command: &str) -> bool {
    !["show", "restart-sound", "fix-equalizer"].contains(&command.split(' ').next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fine() -> Facts {
        let part = |name: &str| Some(Part { name: name.into(), level: 60, muted: false });
        Facts { service: true, output: part("Headset"), input: part("Mic"), ..Facts::default() }
    }

    #[test]
    fn a_healthy_computer_has_nothing_to_fix() {
        assert!(judge(&fine()).iter().all(|f| f.good && f.fix.is_none()));
    }

    #[test]
    fn everything_wrong_is_named_and_can_be_fixed() {
        let mut f = fine();
        f.output = Some(Part { name: "Headset".into(), level: 0, muted: true });
        f.input = Some(Part { name: "Mic".into(), level: 10, muted: true });
        f.quiet = vec![("discord.exe".into(), 2, true)];
        f.calls = Some(("Webcam".into(), "{id}".into()));
        let fixes: Vec<String> = judge(&f).into_iter().filter_map(|x| Some(x.fix?.1)).collect();
        assert_eq!(
            fixes,
            ["speakers off", "volume 30", "app-mute discord.exe off", "app discord.exe 60", "mute off", "mic 80", "input {id}"]
        );
        assert!(fixes.iter().all(|c| simple(c)));
        assert!(!simple("restart-sound") && !simple("show sound"));
    }

    #[test]
    fn a_stopped_service_comes_before_all_else() {
        let all = judge(&Facts::default());
        assert_eq!((all.len(), all[0].fix.as_ref().unwrap().1.as_str()), (1, "restart-sound"));
    }

    #[test]
    fn looking_works() {
        let f = look(None, &Default::default());
        assert!(f.service);
        assert!(!judge(&f).is_empty());
    }
}
