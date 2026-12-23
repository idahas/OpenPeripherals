//! One button that does something different for a tap, a double tap and a hold.
use std::time::{Duration, Instant};

const HOLD: Duration = Duration::from_millis(350);
const AGAIN: Duration = Duration::from_millis(280);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    Tap,
    Double,
    Hold,
    /// The held button was let go.
    Let,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Rest,
    Down(Instant),
    /// Tapped once; a second tap may follow.
    Up(Instant),
    Held,
    /// Done, but the button is still down.
    Over,
}

#[derive(Debug)]
pub struct Gesture {
    double: bool,
    hold: bool,
    at: At,
}

impl Gesture {
    /// What the button can do besides a tap. With neither, a tap is known at once.
    pub fn new(double: bool, hold: bool) -> Self {
        Gesture { double, hold, at: At::Rest }
    }

    pub fn press(&mut self, now: Instant) -> Option<Made> {
        match self.at {
            At::Up(_) => {
                self.at = At::Over;
                Some(Made::Double)
            }
            At::Rest if !self.double && !self.hold => {
                self.at = At::Held;
                Some(Made::Tap)
            }
            At::Rest => {
                self.at = At::Down(now);
                None
            }
            _ => None,
        }
    }

    pub fn release(&mut self, now: Instant) -> Option<Made> {
        let (at, made) = match self.at {
            At::Down(_) if self.double => (At::Up(now), None),
            At::Down(_) => (At::Rest, Some(Made::Tap)),
            At::Held => (At::Rest, Some(Made::Let)),
            At::Over => (At::Rest, None),
            other => (other, None),
        };
        self.at = at;
        made
    }

    pub fn tick(&mut self, now: Instant) -> Option<Made> {
        match self.at {
            At::Down(since) if self.hold && now - since >= HOLD => {
                self.at = At::Held;
                Some(Made::Hold)
            }
            At::Up(since) if now - since >= AGAIN => {
                self.at = At::Rest;
                Some(Made::Tap)
            }
            _ => None,
        }
    }

    pub fn down(&self) -> bool {
        matches!(self.at, At::Down(_) | At::Held | At::Over)
    }

    pub fn finished(&self) -> bool {
        self.at == At::Rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses and releases at these milliseconds, looked at every 10.
    fn play(double: bool, hold: bool, moves: &[(u64, bool)]) -> Vec<(u64, Made)> {
        let (start, mut g, mut made) = (Instant::now(), Gesture::new(double, hold), vec![]);
        for ms in (0..1500).step_by(10) {
            let now = start + Duration::from_millis(ms);
            for (_, down) in moves.iter().filter(|m| m.0 == ms) {
                made.extend((if *down { g.press(now) } else { g.release(now) }).map(|m| (ms, m)));
            }
            made.extend(g.tick(now).map(|m| (ms, m)));
        }
        assert!(g.finished());
        made
    }

    #[test]
    fn a_plain_button_acts_at_once() {
        assert_eq!(play(false, false, &[(0, true), (900, false)]), [(0, Made::Tap), (900, Made::Let)]);
    }

    #[test]
    fn tap_double_and_hold_are_told_apart() {
        assert_eq!(play(true, true, &[(0, true), (100, false)]), [(380, Made::Tap)]);
        assert_eq!(play(true, true, &[(0, true), (100, false), (200, true), (260, false)]), [(200, Made::Double)]);
        assert_eq!(play(true, true, &[(0, true), (800, false)]), [(350, Made::Hold), (800, Made::Let)]);
        assert_eq!(play(false, true, &[(0, true), (100, false)]), [(100, Made::Tap)], "no waiting without a double tap");
        assert_eq!(play(true, false, &[(0, true), (800, false)]), [(1080, Made::Tap)]);
        let twice = [(0, true), (50, false), (500, true), (550, false)];
        assert_eq!(play(true, false, &twice), [(330, Made::Tap), (830, Made::Tap)]);
    }
}
