use openperipherals::model::Chord;
use std::collections::BTreeMap;
use windows_sys::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

pub const KEYBOARD: &str = "windows-hotkeys";
pub const CUSTOM: u8 = 10;
const BASE: i32 = 0x5400;

pub fn choices() -> Vec<(u16, String)> {
    (VK_A..=VK_Z)
        .chain(VK_0..=VK_9)
        .map(|k| (k, (k as u8 as char).to_string()))
        .chain((VK_F1..=VK_F24).map(|k| (k, format!("F{}", k - VK_F1 + 1))))
        .chain(
            [
                (VK_TAB, "Tab"),
                (VK_RETURN, "Enter"),
                (VK_SPACE, "Space"),
                (VK_ESCAPE, "Esc"),
                (VK_BACK, "Back"),
                (VK_DELETE, "Del"),
                (VK_HOME, "Home"),
                (VK_END, "End"),
                (VK_LEFT, "←"),
                (VK_UP, "↑"),
                (VK_DOWN, "↓"),
                (VK_RIGHT, "→"),
                (VK_OEM_MINUS, "-"),
                (VK_OEM_PLUS, "="),
                (VK_OEM_4, "["),
                (VK_OEM_6, "]"),
                (VK_OEM_5, "\\"),
                (VK_OEM_1, ";"),
                (VK_OEM_7, "'"),
                (VK_OEM_COMMA, ","),
                (VK_OEM_PERIOD, "."),
                (VK_OEM_2, "/"),
                (VK_CAPITAL, "Caps"),
                (VK_INSERT, "Ins"),
            ]
            .map(|(k, n)| (k, n.into())),
        )
        .collect()
}

const MODS: [(u32, u16, &str); 4] = [
    (MOD_CONTROL, VK_CONTROL, "Ctrl"),
    (MOD_ALT, VK_MENU, "Alt"),
    (MOD_SHIFT, VK_SHIFT, "Shift"),
    (MOD_WIN, VK_LWIN, "Win"),
];

pub fn label(c: Chord) -> Option<String> {
    if c.modifiers & !15 != 0 {
        return None;
    }
    let (_, name) = choices().into_iter().find(|(k, _)| *k == c.key)?;
    let mut parts: Vec<_> = MODS
        .iter()
        .filter(|(m, _, _)| c.modifiers & m != 0)
        .map(|(_, _, s)| *s)
        .collect();
    parts.push(&name);
    Some(parts.join(" + "))
}

pub fn valid_trigger(c: Chord) -> bool {
    label(c).is_some()
        && c.key != VK_F12
        && c.modifiers & MOD_WIN == 0
        && (c.modifiers & (MOD_ALT | MOD_CONTROL) != 0 || (VK_F1..=VK_F24).contains(&c.key))
        && !(c.key == VK_F13 && c.modifiers == 0)
}

/// "Ctrl + Shift + K", as `label` writes it.
pub fn parse(text: &str) -> Option<Chord> {
    let mut parts: Vec<&str> = text.split(" + ").map(str::trim).collect();
    let name = parts.pop()?;
    let key = choices().into_iter().find(|(_, n)| n.eq_ignore_ascii_case(name))?.0;
    let mut modifiers = 0;
    for p in parts {
        modifiers |= MODS.iter().find(|m| m.2.eq_ignore_ascii_case(p))?.0;
    }
    Some(Chord { key, modifiers })
}

pub fn down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}

/// What is held down right now, once it is more than Ctrl and the like.
pub fn now() -> Option<Chord> {
    let key = choices().into_iter().map(|c| c.0).find(|k| down(*k))?;
    let modifiers = MODS.iter().filter(|m| down(m.1) || (m.1 == VK_LWIN && down(VK_RWIN))).map(|m| m.0).sum();
    Some(Chord { key, modifiers })
}

#[derive(Default)]
pub struct Hotkeys {
    pub window: HWND,
    active: BTreeMap<u8, Chord>,
}

impl Hotkeys {
    pub fn active(&self, slot: u8) -> bool {
        self.active.contains_key(&slot)
    }

    pub fn pressed(&self, id: i32, data: u32) -> Option<u8> {
        let slot = u8::try_from(id.checked_sub(BASE)?).ok()?;
        let chord = self.active.get(&slot)?;
        (chord.key == (data >> 16) as u16 && chord.modifiers == (data & 15)).then_some(slot)
    }

    pub fn replace(&mut self, slot: u8, next: Option<Chord>) -> Result<(), &'static str> {
        if !(1..=250).contains(&slot) {
            return Err("Invalid shortcut slot.");
        }
        if next.is_some_and(|c| !valid_trigger(c)) {
            return Err("Use Ctrl or Alt, or a function key. F12 and plain F13 are reserved.");
        }
        let old = self.active.get(&slot).copied();
        if old == next {
            return Ok(());
        }
        if self.window.is_null() {
            return Err("Windows shortcuts are unavailable.");
        }
        let id = BASE + slot as i32;
        // Only register explicitly selected combinations on our UI thread's hidden window.
        let register = |c: Chord| unsafe {
            RegisterHotKey(self.window, id, MOD_NOREPEAT | c.modifiers, c.key.into()) != 0
        };
        if old.is_some() && unsafe { UnregisterHotKey(self.window, id) } == 0 {
            return Err("Windows could not release this shortcut.");
        }
        self.active.remove(&slot);
        if let Some(c) = next {
            if !register(c) {
                if let Some(prev) = old.filter(|p| register(*p)) {
                    self.active.insert(slot, prev);
                }
                return Err("Shortcut already in use or reserved by Windows. Choose another.");
            }
            self.active.insert(slot, c);
        }
        Ok(())
    }

    pub fn conflicts(&self, c: Chord) -> bool {
        self.active.values().any(|v| *v == c)
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        for slot in self.active.keys() {
            unsafe {
                UnregisterHotKey(self.window, BASE + *slot as i32);
            }
        }
    }
}

pub fn held(c: Chord) -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, c.key]
        .iter()
        .any(|k| unsafe { GetAsyncKeyState(*k as i32) } < 0)
}

fn sequence(c: Chord) -> Vec<(u16, bool)> {
    let keys: Vec<_> = MODS
        .iter()
        .filter(|(m, _, _)| c.modifiers & m != 0)
        .map(|(_, k, _)| *k)
        .chain([c.key])
        .collect();
    keys.iter()
        .map(|k| (*k, false))
        .chain(keys.iter().rev().map(|k| (*k, true)))
        .collect()
}

/// Keys Windows expects the extended flag for. The punctuation keys come after the media keys and
/// are ordinary ones.
fn extended(key: u16) -> bool {
    matches!(
        key,
        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_DELETE | VK_HOME | VK_END | VK_LWIN | VK_INSERT
            | VK_VOLUME_MUTE..=VK_LAUNCH_APP2
    )
}

/// Type a text, in whatever language the keyboard is.
pub fn text(t: &str) -> Result<(), String> {
    for unit in t.encode_utf16() {
        let events = [0, KEYEVENTF_KEYUP].map(|up| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: unit, dwFlags: KEYEVENTF_UNICODE | up, ..Default::default() } },
        });
        if unsafe { SendInput(2, events.as_ptr(), size_of::<INPUT>() as i32) } != 2 {
            return Err("Windows blocked this shortcut.".into());
        }
    }
    Ok(())
}

pub fn send(c: Chord) -> Result<(), String> {
    let events: Vec<_> = sequence(c)
        .into_iter()
        .map(|(key, up)| {
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: key,
                        dwFlags: (if up { KEYEVENTF_KEYUP } else { 0 })
                            | (if extended(key) { KEYEVENTF_EXTENDEDKEY } else { 0 }),
                        ..Default::default()
                    },
                },
            }
        })
        .collect();
    let inject = |items: &[INPUT]| unsafe {
        SendInput(
            items.len() as u32,
            items.as_ptr(),
            size_of::<INPUT>() as i32,
        ) as usize
    };
    let sent = inject(&events);
    if sent == events.len() {
        return Ok(());
    }
    if sent > 0 {
        // Release only keys that were pressed but not yet released.
        let outstanding = sent.min(events.len() - sent);
        inject(&events[events.len() - outstanding..]);
    }
    Err("Windows blocked this shortcut.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_registers_and_releases_hotkey() {
        let window = openperipherals::win::session_window(|| {}, |_, _| {});
        assert!(!window.is_null());
        let mut h = Hotkeys::default();
        h.window = window;
        let c = Chord {
            key: VK_F23,
            modifiers: MOD_CONTROL | MOD_SHIFT | MOD_ALT,
        };
        h.replace(1, Some(c)).unwrap();
        assert!(h.conflicts(c));
        let other = Chord { key: VK_F24, ..c };
        h.replace(2, Some(other)).unwrap();
        assert!(h.replace(2, Some(c)).is_err());
        assert!(h.conflicts(other));
        h.replace(2, None).unwrap();
        h.replace(1, None).unwrap();
        h.replace(2, Some(c)).unwrap();
        h.replace(2, None).unwrap();
        assert!(!h.conflicts(c));
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(window);
        }
    }

    #[test]
    fn names_are_read_back() {
        for (key, _) in choices() {
            for modifiers in [0, MOD_CONTROL, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_WIN] {
                let c = Chord { key, modifiers };
                assert_eq!(parse(&label(c).unwrap()), Some(c));
            }
        }
        assert_eq!((parse("Ctrl + Nothing"), parse(""), parse("Hyper + K")), (None, None, None));
    }

    #[test]
    fn typing_and_reserved_keys_are_protected() {
        let mut c = Chord {
            key: VK_A,
            modifiers: 0,
        };
        assert!(!valid_trigger(c));
        c.modifiers = MOD_SHIFT;
        assert!(!valid_trigger(c));
        c.modifiers |= MOD_CONTROL;
        assert!(valid_trigger(c));
        c.key = VK_F12;
        assert!(!valid_trigger(c));
        assert!(
            label(Chord {
                key: 0,
                modifiers: 0
            })
            .is_none()
        );
    }
    #[test]
    fn only_media_and_navigation_keys_are_extended() {
        for k in [VK_VOLUME_MUTE, VK_VOLUME_UP, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_LEFT, VK_DELETE] {
            assert!(extended(k), "{k:#x}");
        }
        for k in [
            VK_OEM_1, VK_OEM_2, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_PLUS, VK_OEM_MINUS, VK_OEM_COMMA,
            VK_OEM_PERIOD, VK_A, VK_F24,
        ] {
            assert!(!extended(k), "{k:#x}");
        }
    }
    #[test]
    fn balanced_chord() {
        let c = Chord {
            key: VK_K,
            modifiers: MOD_CONTROL | MOD_SHIFT,
        };
        assert_eq!(label(c).unwrap(), "Ctrl + Shift + K");
        assert_eq!(
            sequence(c),
            [
                (VK_CONTROL, false),
                (VK_SHIFT, false),
                (VK_K, false),
                (VK_K, true),
                (VK_SHIFT, true),
                (VK_CONTROL, true)
            ]
        );
    }
    #[test]
    fn stale_messages_do_not_fire() {
        let mut h = Hotkeys::default();
        h.active.insert(
            2,
            Chord {
                key: VK_X,
                modifiers: MOD_CONTROL,
            },
        );
        let data = (VK_X as u32) << 16 | MOD_CONTROL;
        assert_eq!(h.pressed(BASE + 2, data), Some(2));
        assert_eq!(h.pressed(BASE + 2, data + 1), None);
        h.active.clear();
        assert_eq!(h.pressed(BASE + 2, data), None);
    }
}
