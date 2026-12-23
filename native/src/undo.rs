//! Taking back what was changed last. A step holds only the settings that it changed, so taking it
//! back leaves alone what else happened since.
use crate::model::Settings;
use serde_json::Value;

const STEPS: usize = 40;

/// What the app itself keeps here, what lies on a device or on the disk, and who may control it.
const LEFT_ALONE: &[&[&str]] = &[
    &["drain"],
    &["triggers"],
    &["key_paint"],
    &["mice"],
    &["one_output"],
    &["board", "clips"],
    &["control", "levels"],
    &["control", "routes"],
    &["control", "remote"],
    &["control", "remote_key"],
    &["desk", "active"],
    &["desk", "before"],
    &["desk", "speakers"],
    &["desk", "keyboard_before"],
    &["desk", "keyboard_dark"],
    &["prefs", "tray_tip_shown"],
    &["prefs", "setup_shown"],
];

#[derive(Clone, Debug, PartialEq)]
struct Change {
    path: Vec<String>,
    was: Option<Value>,
    is: Option<Value>,
}

type Step = Vec<Change>;

#[derive(Default)]
pub struct Past {
    seen: Option<Value>,
    done: Vec<Step>,
    undone: Vec<Step>,
}

fn compare(was: &Value, is: &Value, path: &mut Vec<String>, all: &mut Step) {
    if was == is || LEFT_ALONE.iter().any(|p| p.iter().eq(path.iter())) {
        return;
    }
    let (Value::Object(a), Value::Object(b)) = (was, is) else {
        return all.push(Change { path: path.clone(), was: Some(was.clone()), is: Some(is.clone()) });
    };
    for k in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
        path.push(k.clone());
        match (a.get(k), b.get(k)) {
            (Some(x), Some(y)) => compare(x, y, path, all),
            (x, y) => all.push(Change { path: path.clone(), was: x.cloned(), is: y.cloned() }),
        }
        path.pop();
    }
}

/// Whether anything was put back. What is no longer as the step left it stays.
fn put_back(now: &mut Value, step: &Step) -> bool {
    let mut any = false;
    for c in step {
        let Some((name, above)) = c.path.split_last() else { continue };
        let place = above.iter().try_fold(&mut *now, |v, k| v.get_mut(k)).and_then(Value::as_object_mut);
        let Some(place) = place.filter(|p| p.get(name) == c.is.as_ref()) else { continue };
        match &c.was {
            Some(v) => place.insert(name.clone(), v.clone()),
            None => place.remove(name),
        };
        any = true;
    }
    any
}

/// What a step was about, for the message.
fn about(step: &Step) -> &'static str {
    let has = |a: &str, b: &str| step.iter().any(|c| c.path[0] == a && (b.is_empty() || c.path.get(1).is_some_and(|p| p == b)));
    if has("profile", "") || has("desk", "scenes") || has("desk", "scene") {
        "Profiles"
    } else if has("curves", "") || has("devices", "") || has("presets", "") || has("endpoint_fx", "") || has("room", "") {
        "Sound"
    } else if has("profiles", "") {
        "Profiles"
    } else if has("hotkeys", "") || has("custom_keys", "") || has("button_maps", "") || has("control", "shortcuts") || has("control", "panel_key") {
        "Shortcuts"
    } else if has("control", "") {
        "Control"
    } else if has("voice", "") || has("voices", "") {
        "Voice"
    } else if has("lamps", "") || has("desk", "") {
        "Desk"
    } else {
        "Settings"
    }
}

impl Past {
    /// Settings as they were saved. `by_hand` is false for what happened without the user.
    pub fn saw(&mut self, s: &Settings, by_hand: bool) {
        let Ok(now) = serde_json::to_value(s) else { return };
        if let Some(was) = self.seen.replace(now).filter(|_| by_hand) {
            let mut step = vec![];
            compare(&was, self.seen.as_ref().unwrap(), &mut vec![], &mut step);
            if !step.is_empty() {
                self.undone.clear();
                self.done.push(step);
                if self.done.len() > STEPS {
                    self.done.remove(0);
                }
            }
        }
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.done.is_empty(), !self.undone.is_empty())
    }

    /// The settings without the last step, or with it again, and what it was about.
    pub fn back(&mut self, s: &Settings, again: bool) -> Option<(Settings, &'static str)> {
        let mut now = serde_json::to_value(s).ok()?;
        loop {
            let step = if again { self.undone.pop() } else { self.done.pop() }?;
            // Something else has replaced all of it since. Then the one before is meant.
            if !put_back(&mut now, &step) {
                continue;
            }
            let mut new: Settings = serde_json::from_value(now).ok()?;
            new.sanitize();
            let what = about(&step);
            let turned = step.into_iter().map(|c| Change { path: c.path, was: c.is, is: c.was }).collect();
            if again { self.done.push(turned) } else { self.undone.push(turned) }
            self.seen = serde_json::to_value(&new).ok();
            return Some((new, what));
        }
    }

    pub fn forget(&mut self) {
        *self = Past::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DeskScene, Profile, When};

    fn start() -> (Past, Settings) {
        let (mut p, s) = (Past::default(), Settings::default());
        p.saw(&s, false);
        (p, s)
    }

    #[test]
    fn a_step_is_taken_back_and_made_again() {
        let (mut p, mut s) = start();
        assert_eq!(p.can(), (false, false));
        s.prefs.palette = 3;
        p.saw(&s, true);
        let (old, what) = p.back(&s, false).unwrap();
        assert_eq!((old.prefs.palette, what, p.can()), (Settings::default().prefs.palette, "Settings", (false, true)));
        assert_eq!(p.back(&old, true).unwrap().0, s);
        assert_eq!(p.can(), (true, false));
    }

    #[test]
    fn a_deleted_profile_comes_back_with_its_rules() {
        let (mut p, mut s) = start();
        s.profiles.push(Profile { name: "A".into(), ..Default::default() });
        s.desk.put(DeskScene { name: "A".into(), profile: Some("A".into()), sound: Some(Profile::default()), ..Default::default() });
        s.desk.add(When::Headset(true), "A".into(), true);
        p.saw(&s, false);
        let full = s.clone();
        s.profiles.retain(|p| p.name != "A");
        s.desk.remove("A");
        p.saw(&s, true);
        let (back, what) = p.back(&s, false).unwrap();
        assert_eq!((back.profiles, back.desk, what), (full.profiles, full.desk, "Profiles"));
    }

    #[test]
    fn what_happened_since_stays() {
        let (mut p, mut s) = start();
        s.prefs.palette = 3;
        p.saw(&s, true);
        // Not by hand, and in another place.
        s.desk.off = true;
        p.saw(&s, false);
        let (back, _) = p.back(&s, false).unwrap();
        assert!(back.desk.off && back.prefs.palette != 3);
        // The same place, so there is nothing left to take back.
        let (mut p, mut s) = start();
        s.prefs.palette = 3;
        p.saw(&s, true);
        s.prefs.palette = 4;
        p.saw(&s, false);
        assert!(p.back(&s, false).is_none());
        assert_eq!(p.can(), (false, false));
    }

    #[test]
    fn its_own_notes_are_no_steps() {
        let (mut p, mut s) = start();
        s.prefs.tray_tip_shown = !s.prefs.tray_tip_shown;
        s.control.remote_key = "secret".into();
        s.control.routes.insert("game.exe".into(), "x".into());
        p.saw(&s, true);
        assert_eq!(p.can(), (false, false));
        s.prefs.palette = 2;
        p.saw(&s, true);
        assert_eq!(p.back(&s, false).unwrap().0.control, s.control);
    }

    #[test]
    fn a_new_step_ends_what_was_taken_back() {
        let (mut p, mut s) = start();
        for i in 1..=50 {
            s.room = i;
            p.saw(&s, true);
        }
        assert_eq!(p.done.len(), STEPS);
        let (mut s, _) = p.back(&s, false).unwrap();
        s.prefs.palette = 5;
        p.saw(&s, true);
        assert_eq!(p.can(), (true, false));
    }

    #[test]
    fn every_name_that_is_left_alone_exists() {
        let v = serde_json::to_value(Settings::default()).unwrap();
        for p in LEFT_ALONE {
            assert!(p.iter().try_fold(&v, |v, k| v.get(k)).is_some(), "{p:?}");
        }
    }
}
