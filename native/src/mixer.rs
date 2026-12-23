//! The volume of each program, as in Windows' own volume mixer.
use crate::{sound, win};
use std::collections::BTreeMap;
use windows::{
    Win32::Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, ISimpleAudioVolume,
    },
    core::{Interface, Result},
};

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// File name of the program. Empty for Windows' own sounds.
    pub exe: String,
    pub level: i32,
    pub muted: bool,
    /// Plays something right now.
    pub playing: bool,
}

impl App {
    pub fn name(&self) -> String {
        name(&self.exe)
    }
}

/// "discord.exe" as "Discord".
pub fn name(exe: &str) -> String {
    if exe.is_empty() {
        return "System sounds".into();
    }
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    let mut c = stem.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn sessions(output: &str) -> Result<Vec<(String, bool, ISimpleAudioVolume)>> {
    let mut found = vec![];
    let names = win::programs();
    unsafe {
        let manager: IAudioSessionManager2 = sound::activate(output)?;
        let list = manager.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let Ok(s) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
            let state = s.GetState()?;
            let own = s.GetProcessId().is_ok_and(|id| id == std::process::id());
            if state == AudioSessionStateExpired || own {
                continue;
            }
            let system = s.IsSystemSoundsSession().0 == 0;
            let exe = if system { String::new() } else { names.get(&s.GetProcessId().unwrap_or(0)).cloned().unwrap_or_default() };
            if !system && exe.is_empty() {
                continue;
            }
            found.push((exe, state == AudioSessionStateActive, s.cast()?));
        }
    }
    Ok(found)
}

/// Programs that play somewhere else than the others: file name and output.
pub type Routes = BTreeMap<String, String>;

/// The sound of this output, and that of the programs with an output of their own.
fn everywhere(output: &str, routes: &Routes) -> Result<Vec<(String, bool, ISimpleAudioVolume)>> {
    let mut all = sessions(output)?;
    let mut places: Vec<&String> = routes.values().filter(|o| !o.eq_ignore_ascii_case(output)).collect();
    places.sort();
    places.dedup();
    for place in places {
        // One that is not connected has nothing to say.
        let there: Vec<_> = sessions(place).unwrap_or_default().into_iter().filter(|(exe, ..)| routes.get(exe) == Some(place)).collect();
        // What it left behind on the usual output is silent.
        all.retain(|(exe, playing, _)| *playing || !there.iter().any(|t| t.0 == *exe));
        all.extend(there);
    }
    Ok(all)
}

/// Every program with sound on this output, and those sent elsewhere. One with several streams is
/// listed once.
pub fn read(output: &str, routes: &Routes) -> Result<Vec<App>> {
    let _com = sound::Com::new();
    let mut apps: Vec<App> = vec![];
    for (exe, playing, v) in everywhere(output, routes)? {
        let (level, muted) = unsafe { ((v.GetMasterVolume()? * 100.).round() as i32, v.GetMute()?.as_bool()) };
        match apps.iter_mut().find(|a| a.exe == exe) {
            Some(a) => {
                a.playing |= playing;
                a.muted &= muted;
                a.level = a.level.max(level);
            }
            None => apps.push(App { exe, level, muted, playing }),
        }
    }
    apps.sort_by_key(|a| (a.exe.is_empty(), a.exe.clone()));
    Ok(apps)
}

pub fn set(output: &str, routes: &Routes, exe: &str, level: Option<i32>, muted: Option<bool>) -> Result<()> {
    let _com = sound::Com::new();
    for (_, _, v) in everywhere(output, routes)?.into_iter().filter(|(e, _, _)| e == exe) {
        unsafe {
            if let Some(l) = level {
                v.SetMasterVolume(l.clamp(0, 100) as f32 / 100., std::ptr::null())?;
            }
            if let Some(m) = muted {
                v.SetMute(m, std::ptr::null())?;
            }
        }
    }
    Ok(())
}

/// Several programs at once: file name, level and whether it is muted.
pub fn set_all(output: &str, routes: &Routes, all: &[(String, i32, bool)]) -> Result<()> {
    if all.is_empty() {
        return Ok(());
    }
    let _com = sound::Com::new();
    for (exe, _, v) in everywhere(output, routes)? {
        if let Some((_, level, muted)) = all.iter().find(|a| a.0 == exe) {
            unsafe {
                v.SetMasterVolume((*level).clamp(0, 100) as f32 / 100., std::ptr::null())?;
                v.SetMute(*muted, std::ptr::null())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Reads only. What plays now also plays when nothing is sent elsewhere.
    #[test]
    fn an_output_that_is_gone_does_no_harm() {
        let Some(output) = crate::sound::read().and_then(|s| s.output) else { return };
        let gone = super::Routes::from([("x.exe".to_string(), "{0.0.0.00000000}.{b1234567-0000-0000-0000-000000000002}".to_string())]);
        assert!(super::read(&output, &gone).is_ok());
    }

    #[test]
    fn programs_get_readable_names() {
        assert_eq!(["discord.exe", "", "x"].map(super::name), ["Discord", "System sounds", "X"]);
    }
}
