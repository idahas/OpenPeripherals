//! The volume of each program, as in Windows' own volume mixer.
use crate::{sound, win};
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

/// Every program with sound on this output. One with several streams is listed once.
pub fn read(output: &str) -> Result<Vec<App>> {
    let _com = sound::Com::new();
    let mut apps: Vec<App> = vec![];
    for (exe, playing, v) in sessions(output)? {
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

pub fn set(output: &str, exe: &str, level: Option<i32>, muted: Option<bool>) -> Result<()> {
    let _com = sound::Com::new();
    for (_, _, v) in sessions(output)?.into_iter().filter(|(e, _, _)| e == exe) {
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
pub fn set_all(output: &str, all: &[(String, i32, bool)]) -> Result<()> {
    if all.is_empty() {
        return Ok(());
    }
    let _com = sound::Com::new();
    for (exe, _, v) in sessions(output)? {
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
    #[test]
    fn programs_get_readable_names() {
        assert_eq!(["discord.exe", "", "x"].map(super::name), ["Discord", "System sounds", "X"]);
    }
}
