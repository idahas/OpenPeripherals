//! When the lights rest: nobody is there, the PC is locked, or it is that time of the day.
use crate::model::LightRest;
use std::time::Duration;

/// The keyboard writes each change into its memory, so it does not follow every short break.
pub const KEYBOARD: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Locked,
    Away,
    Night,
    /// Someone wants to see how it looks.
    Trial,
}

pub fn night(r: &LightRest, minute: u16) -> bool {
    r.night && if r.from <= r.to { (r.from..r.to).contains(&minute) } else { minute >= r.from || minute < r.to }
}

/// `idle`: since the last touch of anything. `minute` of the day.
pub fn why(r: &LightRest, idle: Duration, locked: bool, minute: u16) -> Option<Why> {
    match () {
        _ if r.locked && locked => Some(Why::Locked),
        _ if r.away > 0 && idle >= Duration::from_secs(60 * u64::from(r.away)) => Some(Why::Away),
        _ if night(r, minute) => Some(Why::Night),
        _ => None,
    }
}

/// Whether the keyboard rests as well.
pub fn keyboard(r: &LightRest, why: Option<Why>, idle: Duration) -> bool {
    r.keyboard && match why {
        None => false,
        Some(Why::Away) => idle >= KEYBOARD,
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_counts_only_when_chosen() {
        let (long, noon) = (Duration::from_secs(100_000), 720);
        assert_eq!(why(&LightRest::default(), long, true, 0), None);
        let r = LightRest { away: 5, ..LightRest::default() };
        assert_eq!(why(&r, Duration::from_secs(299), true, 0), None);
        assert_eq!(why(&r, Duration::from_secs(300), false, noon), Some(Why::Away));
        let r = LightRest { locked: true, ..LightRest::default() };
        assert_eq!((why(&r, long, true, 0), why(&r, long, false, 0)), (Some(Why::Locked), None));
        let r = LightRest { night: true, from: 1380, to: 420, ..LightRest::default() };
        let at = |m| why(&r, Duration::ZERO, false, m).is_some();
        assert_eq!([1379, 1380, 0, 419, 420].map(at), [false, true, true, true, false]);
        let r = LightRest { from: 60, to: 120, ..r };
        let at = |m| why(&r, Duration::ZERO, false, m).is_some();
        assert_eq!([59, 60, 119, 120].map(at), [false, true, true, false]);
        // From and to are the same: never.
        assert_eq!(why(&LightRest { to: 60, ..r }, long, true, 60), None);
    }

    #[test]
    fn the_keyboard_waits_longer() {
        let r = LightRest { away: 2, ..LightRest::default() };
        assert!(!keyboard(&r, Some(Why::Away), Duration::from_secs(120)));
        assert!(keyboard(&r, Some(Why::Away), KEYBOARD) && keyboard(&r, Some(Why::Locked), Duration::ZERO));
        assert!(!keyboard(&r, None, KEYBOARD) && !keyboard(&LightRest { keyboard: false, ..r }, Some(Why::Night), KEYBOARD));
    }
}
