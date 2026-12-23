//! Shortcuts that get in each other's way.
use crate::model::{Chord, Shortcut};

const CTRL: u32 = 2;
const ALT: u32 = 1;

/// Another one that the same key or button starts in the same place. One made for a program goes
/// before one for everywhere, so those two are fine.
pub fn twice(all: &[Shortcut], i: usize) -> Option<usize> {
    let s = all.get(i)?;
    let same = |o: &Shortcut| (s.chord.is_some() && o.chord == s.chord) || (s.button.is_some() && o.button == s.button);
    all.iter().enumerate().position(|(j, o)| j != i && o.app == s.app && o.layer == s.layer && same(o))
}

/// Keys that nearly every program needs. As a shortcut everywhere, they reach none of them.
pub fn needed(c: Chord) -> bool {
    match c.modifiers {
        CTRL => b"ACFSVXYZ".iter().any(|k| u16::from(*k) == c.key),
        // F4
        ALT => c.key == 0x73,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_key_in_the_same_place_clashes() {
        let k = |key, app: &str, layer| Shortcut { chord: Some(Chord { key, modifiers: CTRL }), app: app.into(), layer, ..Default::default() };
        let b = |b| Shortcut { button: Some(("mouse".into(), b)), ..Default::default() };
        let all = [k(65, "", false), k(65, "game.exe", false), k(65, "", true), k(66, "", false), k(65, "", false), b(4), b(5), b(4), Shortcut::default(), Shortcut::default()];
        let found: Vec<_> = (0..all.len()).map(|i| twice(&all, i)).collect();
        assert_eq!(found, [Some(4), None, None, None, Some(0), Some(7), None, Some(5), None, None]);
        assert_eq!(twice(&all, 99), None);
    }

    #[test]
    fn copy_and_paste_are_needed() {
        let c = |key: u8, modifiers| needed(Chord { key: key.into(), modifiers });
        assert!(c(b'C', CTRL) && c(b'V', CTRL) && c(0x73, ALT));
        assert!(!c(b'K', CTRL) && !c(b'C', CTRL | ALT) && !c(0x73, 0));
    }
}
