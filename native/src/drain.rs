//! How long a battery still lasts, learned from how fast it went down before.
use crate::model::DrainRate as Rate;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};


/// Longer without a word from the device means that it was off.
const GAP: Duration = Duration::from_secs(300);
/// Fewer percent say nothing yet.
const ENOUGH: u32 = 3;

struct Track {
    low: u8,
    /// Time in use since it reached `low`.
    used: Duration,
    seen: Instant,
    /// It was seen going down to `low`, so the time since then is a whole one.
    whole: bool,
}

#[derive(Default)]
pub struct Watch(BTreeMap<String, Track>);

impl Watch {
    /// Look at a device, about once a minute. True: something new was learned.
    pub fn look(&mut self, rates: &mut BTreeMap<String, Rate>, id: &str, level: u8, charging: bool, now: Instant) -> bool {
        let t = self.0.entry(id.into()).or_insert(Track { low: level, used: Duration::ZERO, seen: now, whole: false });
        let step = now - t.seen;
        t.seen = now;
        if step < GAP {
            t.used += step;
        }
        // Some batteries jump up a little by themselves.
        if charging || level > t.low.saturating_add(7) {
            *t = Track { low: level, used: Duration::ZERO, seen: now, whole: false };
            return false;
        }
        if level >= t.low {
            return false;
        }
        let (drop, minutes, whole) = (u32::from(t.low - level), t.used.as_secs_f32() / 60., t.whole);
        *t = Track { low: level, used: Duration::ZERO, seen: now, whole: true };
        // It went down while nobody looked.
        if !whole || step >= GAP || minutes < 0.5 {
            return false;
        }
        let r = rates.entry(id.into()).or_default();
        // What is new counts more once much is known, since batteries get old.
        let known = r.percent.min(30) as f32;
        r.minutes = (r.minutes * known + minutes) / (known + drop as f32);
        r.percent = r.percent.saturating_add(drop);
        true
    }
}

/// "about 9 h left"
pub fn left(rate: Option<&Rate>, level: u8, charging: bool) -> String {
    let Some(r) = rate.filter(|r| !charging && r.percent >= ENOUGH && r.minutes.is_finite() && r.minutes > 0.) else { return String::new() };
    let minutes = r.minutes * f32::from(level);
    match minutes {
        m if m < 60. => format!("about {} min left", ((m / 10.).round() * 10.).max(10.)),
        m if m < 48. * 60. => format!("about {} h left", (m / 60.).round()),
        m => format!("about {} days left", (m / 60. / 24.).round()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns_only_from_time_in_use() {
        let (mut w, mut all, mut t) = (Watch::default(), BTreeMap::new(), Instant::now());
        let minute = Duration::from_secs(60);
        // Ten minutes for each percent. The first one was already running.
        for level in (70..80).rev() {
            for _ in 0..10 {
                t += minute;
                w.look(&mut all, "a", level, false, t);
            }
        }
        assert_eq!(all["a"].percent, 8);
        assert!((all["a"].minutes - 10.).abs() < 0.01);
        assert_eq!(left(all.get("a"), 70, false), "about 12 h left");
        // Off for the night, and a little lower in the morning.
        let before = all["a"];
        assert!(!w.look(&mut all, "a", 66, false, t + Duration::from_secs(30_000)));
        assert_eq!(all["a"], before);
        // Charging teaches nothing and says nothing.
        assert!(!w.look(&mut all, "a", 60, true, t + Duration::from_secs(30_060)));
        assert_eq!(left(all.get("a"), 60, true), "");
        assert_eq!(left(Some(&Rate { minutes: 5., percent: 2 }), 60, false), "", "too early to say");
        assert_eq!(left(Some(&Rate { minutes: 60., percent: 9 }), 96, false), "about 4 days left");
        assert_eq!(left(Some(&Rate { minutes: 5., percent: 9 }), 1, false), "about 10 min left");
    }
}
