//! What every battery did over the last days, kept in a small file beside the settings.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};

/// Longer without a word means that the device was off.
const GAP: u32 = 10;
pub const DAY: u32 = 24 * 60;
/// Older than this is forgotten.
const KEEP: u32 = 14 * DAY;
/// Far more than two weeks of use need.
const MOST: usize = 4000;
const FILE: &str = "batteries.json";

/// A time without a change, in minutes since 1970: from, to, percent, charging.
type Run = (u32, u32, u8, bool);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub name: String,
    pub icon: String,
    runs: Vec<Run>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub tracks: BTreeMap<String, Track>,
}

/// A battery as a picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub line: String,
    /// The same, closed towards the bottom.
    pub area: String,
    /// Along the bottom: while it was charging.
    pub charging: String,
}

pub fn now() -> u32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (t.as_secs() / 60) as u32
}

impl Track {
    fn add(&mut self, level: u8, charging: bool, now: u32) {
        // The clock was set back.
        self.runs.retain(|r| r.1 <= now + GAP);
        match self.runs.last_mut() {
            Some(r) if (r.2, r.3) == (level, charging) && now.saturating_sub(r.1) <= GAP => r.1 = r.1.max(now),
            _ => self.runs.push((now, now, level, charging)),
        }
        let many = self.runs.len().saturating_sub(MOST);
        self.runs.drain(..many);
        self.runs.retain(|r| r.1 + KEEP >= now);
    }

    pub fn last(&self) -> Option<(u32, u8, bool)> {
        self.runs.last().map(|r| (r.1, r.2, r.3))
    }

    /// The last `minutes` until `now`, on a picture of this size.
    pub fn draw(&self, now: u32, minutes: u32, (w, h): (f32, f32)) -> Drawn {
        let start = now.saturating_sub(minutes);
        let x = |t: u32| t.max(start).saturating_sub(start).min(minutes) as f32 / minutes as f32 * w;
        let y = |level: u8| h - f32::from(level.min(100)) / 100. * h;
        let mut d = Drawn::default();
        let mut open: Option<(f32, f32, u32)> = None;
        for &(from, to, level, charging) in self.runs.iter().filter(|r| r.1 >= start) {
            let (a, mut b, y) = (x(from), x(to), y(level));
            match open {
                Some((_, _, before)) if from.saturating_sub(before) <= GAP => {
                    d.line += &format!("L {a:.1} {y:.1} L {b:.1} {y:.1} ");
                    d.area += &format!("L {a:.1} {y:.1} L {b:.1} {y:.1} ");
                }
                _ => {
                    if let Some((first, end, _)) = open {
                        d.area += &format!("L {end:.1} {h:.1} L {first:.1} {h:.1} Z ");
                    }
                    // One look alone is still a dot.
                    b = b.max(a + 1.);
                    open = Some((a, b, to));
                    d.line += &format!("M {a:.1} {y:.1} L {b:.1} {y:.1} ");
                    d.area += &format!("M {a:.1} {y:.1} L {b:.1} {y:.1} ");
                }
            }
            if let Some(o) = &mut open {
                (o.1, o.2) = (b, to);
            }
            if charging {
                d.charging += &format!("M {a:.1} {h:.1} L {:.1} {h:.1} ", b.max(a + 1.));
            }
        }
        if let Some((first, end, _)) = open {
            d.area += &format!("L {end:.1} {h:.1} L {first:.1} {h:.1} Z");
        }
        d
    }

    /// Percent and charging at that minute. None: it was off.
    pub fn at(&self, minute: u32) -> Option<(u8, bool)> {
        let r = self.runs.iter().rev().find(|r| r.0 <= minute)?;
        (minute.saturating_sub(r.1) <= GAP).then_some((r.2, r.3))
    }
}

impl History {
    pub fn add(&mut self, id: &str, (name, icon): (&str, &str), level: u8, charging: bool, now: u32) {
        let t = self.tracks.entry(id.into()).or_default();
        (t.name, t.icon) = (name.into(), icon.into());
        t.add(level.min(100), charging, now);
        self.tracks.retain(|_, t| t.last().is_some_and(|l| l.0 + KEEP >= now));
    }

    /// Nothing to read or nothing to make sense of: it begins again.
    pub fn load(dir: &Path) -> Self {
        let mut h: History = fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for t in h.tracks.values_mut() {
            t.runs.retain(|r| r.0 <= r.1 && r.2 <= 100);
            t.runs.sort_unstable();
        }
        h
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        crate::store::write_atomic(&dir.join(FILE), &serde_json::to_vec(self)?)
    }

    /// All recorded changes as CSV, with local times using `offset` minutes from UTC.
    pub fn csv(&self, offset: i32) -> String {
        let mut out = String::from("Device,Start,End,Battery %,Charging\n");
        let cell = |value: &str| {
            if value.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", value.replace('"', "\"\""))
            } else {
                value.to_string()
            }
        };
        for track in self.tracks.values() {
            for &(from, to, level, charging) in &track.runs {
                out.push_str(&format!(
                    "{},{},{},{},{}\n",
                    cell(&track.name),
                    stamp(from, offset),
                    stamp(to, offset),
                    level,
                    if charging { "yes" } else { "no" },
                ));
            }
        }
        out
    }
}

/// A local date and time for a minute since 1970.
fn stamp(minute: u32, offset: i32) -> String {
    let local = (minute as i64 + i64::from(offset)).max(0) as u32;
    let (year, month, day) = civil_from_days(local / DAY);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", local % DAY / 60, local % 60)
}

/// The year, month and day of a count of days since 1970, by Howard Hinnant's algorithm.
fn civil_from_days(days: u32) -> (i64, u32, u32) {
    let z = i64::from(days) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// The marks below the picture: where, from 0 to 1, and the local minute.
pub fn marks(now: u32, minutes: u32, offset: i32) -> Vec<(f32, u32)> {
    let step = if minutes <= DAY { 6 * 60 } else { DAY };
    let local = (now as i32 + offset).max(0) as u32;
    let start = local.saturating_sub(minutes);
    (0..).map(|n| (start / step + 1 + n) * step).take_while(|t| *t < local).map(|t| ((t - start) as f32 / minutes as f32, t)).collect()
}

/// 0 for Monday.
pub fn weekday(local: u32) -> i32 {
    // The first day of 1970 was a Thursday.
    ((local / DAY + 3) % 7) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: u32 = 30_000_000;

    #[test]
    fn keeps_only_what_changes_and_leaves_gaps() {
        let mut h = History::default();
        let mut add = |level, charging, t| h.add("a", ("Mouse", "mouse"), level, charging, t);
        for m in 0..60 {
            add(80, false, T + m);
        }
        add(79, false, T + 60);
        // Off for five hours, then charging.
        add(70, true, T + 360);
        add(75, true, T + 361);
        let t = &h.tracks["a"];
        assert_eq!(t.runs, [(T, T + 59, 80, false), (T + 60, T + 60, 79, false), (T + 360, T + 360, 70, true), (T + 361, T + 361, 75, true)]);
        assert_eq!((t.at(T + 30), t.at(T + 200), t.at(T + 361), t.at(T - 1)), (Some((80, false)), None, Some((75, true)), None));
        let d = t.draw(T + 400, 400, (400., 100.));
        assert_eq!(d.line, "M 0.0 20.0 L 59.0 20.0 L 60.0 21.0 L 60.0 21.0 M 360.0 30.0 L 361.0 30.0 L 361.0 25.0 L 361.0 25.0 ");
        assert_eq!(d.charging, "M 360.0 100.0 L 361.0 100.0 M 361.0 100.0 L 362.0 100.0 ");
        assert_eq!(d.area.matches('Z').count(), 2);
        // Only the end of it.
        assert!(t.draw(T + 400, 30, (400., 100.)).line.is_empty());
        assert!(t.draw(T + 90, 60, (60., 100.)).line.starts_with("M 0.0 20.0 L 29.0 20.0"));
    }

    #[test]
    fn forgets_what_is_old_and_survives_a_new_clock() {
        let mut h = History::default();
        h.add("old", ("", ""), 50, false, T);
        h.add("a", ("", ""), 50, false, T);
        h.add("a", ("", ""), 40, false, T + KEEP + 1);
        assert_eq!((h.tracks.len(), h.tracks["a"].runs.len()), (1, 1));
        h.add("a", ("", ""), 30, false, T);
        assert_eq!(h.tracks["a"].runs, [(T, T, 30, false)]);
        for i in 0..MOST as u32 + 50 {
            h.add("a", ("", ""), (i % 2) as u8, false, T + 1 + i);
        }
        assert_eq!(h.tracks["a"].runs.len(), MOST);
    }

    #[test]
    fn is_kept_on_disk() {
        let dir = crate::store::temp_dir("batteries");
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(History::load(&dir), History::default());
        let mut h = History::default();
        h.add("a", ("Mouse", "mouse"), 50, true, T);
        h.save(&dir).unwrap();
        assert_eq!(History::load(&dir), h);
        fs::write(dir.join(FILE), "{ broken").unwrap();
        assert_eq!(History::load(&dir), History::default());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn marks_are_whole_hours_of_this_place() {
        // 1970-01-05, a Monday, 07:30 in UTC and 08:30 here.
        let now = 4 * DAY + 7 * 60 + 30;
        let m = marks(now, DAY, 60);
        let clock: Vec<u32> = m.iter().map(|m| m.1 % DAY / 60).collect();
        assert_eq!(clock, [12, 18, 0, 6]);
        assert!((m[3].0 - (1. - 2.5 / 24.)).abs() < 1e-4);
        assert_eq!(weekday(m[3].1), 0);
        assert_eq!(marks(now + 30 * DAY, 7 * DAY, 0).len(), 7);
    }

    #[test]
    fn csv_has_local_times_and_escapes_names() {
        let mut h = History::default();
        let t = 4 * DAY + 7 * 60 + 30; // 1970-01-05 07:30 UTC
        h.add("mouse", ("Mouse", "mouse"), 80, true, t);
        h.add("mouse", ("Mouse", "mouse"), 79, false, t + 5);
        h.add("pad", ("Desk, \"main\" pad", "keyboard"), 50, false, t + 60);
        let csv = h.csv(60);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "Device,Start,End,Battery %,Charging");
        assert_eq!(lines[1], "Mouse,1970-01-05 08:30,1970-01-05 08:30,80,yes");
        assert_eq!(lines[2], "Mouse,1970-01-05 08:35,1970-01-05 08:35,79,no");
        assert_eq!(lines[3], "\"Desk, \"\"main\"\" pad\",1970-01-05 09:30,1970-01-05 09:30,50,no");
    }
}
