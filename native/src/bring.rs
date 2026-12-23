//! Takes over what other programs for gaming devices have saved: macros and DPI steps. Their
//! files are only read. Their formats are not documented, so whatever is not understood is left out.
use crate::model::{Macro, Stroke};
use serde_json::Value;
use std::{
    ffi::{CString, c_char, c_int, c_void},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VSC_TO_VK_EX, MapVirtualKeyW};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub macros: Vec<Macro>,
    pub steps: Vec<u16>,
}

impl Found {
    pub fn is_empty(&self) -> bool {
        self.macros.is_empty() && self.steps.is_empty()
    }
    fn add(&mut self, name: &str, strokes: Vec<Stroke>) {
        let name = name.trim();
        let name = if name.is_empty() { format!("Macro {}", self.macros.len() + 1) } else { name.chars().take(40).collect() };
        if strokes.iter().any(|s| !s.up) && self.macros.len() < 50 && !self.macros.iter().any(|m| m.name == name && m.strokes == strokes) {
            self.macros.push(Macro { name, mode: 0, strokes });
        }
    }
    fn add_steps(&mut self, steps: impl Iterator<Item = u16>) {
        if self.steps.is_empty() {
            self.steps = steps.filter(|s| (50..=32000).contains(s)).take(5).collect();
            self.steps.sort_unstable();
            self.steps.dedup();
        }
    }
}

/// Where G HUB keeps its settings, if it has any here.
pub fn hub() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("LGHUB").join("settings.db");
    p.is_file().then_some(p)
}

/// The Windows key for the number a USB keyboard uses.
fn key_of(usage: u64) -> Option<u16> {
    let side = |k: u16| match k {
        0x10 => 0xa0,
        0x11 => 0xa2,
        0x12 => 0xa4,
        k => k,
    };
    let usage = u16::try_from(usage).ok()?;
    (8..=0xfe).find(|k| crate::hid::onboard::hid(*k) == Some((usage, false))).map(side)
}

pub fn read(path: &Path) -> Result<Found, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > 100_000_000 {
        return Err("This file is too large to hold settings.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut found = Found::default();
    if bytes.starts_with(b"SQLite format 3") {
        for v in tables(path)? {
            walk(&v, "", &mut found);
        }
    } else if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
        walk(&v, "", &mut found);
    } else {
        // UTF-16 is common among files written on Windows.
        let text = match bytes.as_slice() {
            [0xff, 0xfe, rest @ ..] => String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
            b => String::from_utf8_lossy(b).into_owned(),
        };
        xml(&text, &mut found);
    }
    if found.is_empty() { Err("There are no macros or DPI steps in it that this app understands.".into()) } else { Ok(found) }
}

fn number(v: &Value, names: &[&str]) -> Option<u64> {
    names.iter().find_map(|n| v.get(n).and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)).or_else(|| x.as_str()?.parse().ok())))
}

fn text<'a>(v: &'a Value, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|n| v.get(n)?.as_str()).filter(|t| !t.is_empty())
}

/// Look through everything for lists that are macros or DPI steps.
fn walk(v: &Value, name: &str, found: &mut Found) {
    match v {
        Value::Array(list) => list.iter().for_each(|x| walk(x, name, found)),
        Value::Object(map) => {
            let name = text(v, &["name", "Name", "macroName", "actionName"]).unwrap_or(name);
            if let Some(Value::Array(parts)) = map.get("components") {
                found.add(name, components(parts));
            }
            if let Some(k) = map.get("keystroke") {
                let held = k.get("modifiers").and_then(Value::as_array).into_iter().flatten().filter_map(|m| key_of(m.as_u64()?));
                let keys: Vec<u16> = held.chain(number(k, &["code", "hidUsage"]).and_then(key_of)).collect();
                // One plain key is a button, not a macro.
                if keys.len() > 1 {
                    let down = keys.iter().map(|k| Stroke { after: 10, key: *k, up: false });
                    found.add(name, down.chain(keys.iter().rev().map(|k| Stroke { after: 10, key: *k, up: true })).collect());
                }
            }
            for (key, list) in map {
                if let (true, Value::Array(l)) = (key.to_lowercase().contains("dpi"), list) {
                    let steps = l.iter().filter_map(|s| s.as_u64().or_else(|| number(s, &["level", "dpi", "value", "x", "DpiX"])));
                    found.add_steps(steps.filter_map(|s| s.try_into().ok()));
                }
            }
            map.values().for_each(|x| walk(x, name, found));
        }
        _ => {}
    }
}

fn components(parts: &[Value]) -> Vec<Stroke> {
    let (mut all, mut wait) = (vec![], 0u64);
    for p in parts {
        if let Some(d) = p.get("delay") {
            wait += number(d, &["durationMs", "duration"]).or_else(|| d.as_u64()).unwrap_or(0);
        }
        let key = p.get("keyboard").and_then(|k| Some((key_of(number(k, &["hidUsage", "code"])?)?, k)));
        let button = p.get("mouse").and_then(|m| {
            let m = m.get("button").filter(|b| b.is_object()).unwrap_or(m);
            Some(([1u16, 2, 4, 5, 6].get(number(m, &["hidUsage", "button"])?.checked_sub(1)? as usize).copied()?, m))
        });
        if let Some((key, k)) = key.or(button) {
            let up = !k.get("isDown").and_then(Value::as_bool).unwrap_or(true);
            all.push(Stroke { after: wait.min(60_000) as u16, key, up });
            wait = 0;
        }
        if all.len() >= 1000 {
            break;
        }
    }
    all
}

/// What stands between a tag and its end, one after the other.
fn tags<'a>(text: &'a str, tag: &'a str) -> impl Iterator<Item = &'a str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let at = rest.find(&format!("<{tag}"))?;
            let after = &rest[at + tag.len() + 1..];
            if !after.starts_with(['>', ' ', '\r', '\n', '\t']) {
                rest = after;
                continue;
            }
            let from = after.find('>')? + 1;
            let len = after[from..].find(&format!("</{tag}>"))?;
            rest = &after[from + len..];
            return Some(&after[from..from + len]);
        }
    })
}

fn xml(text: &str, found: &mut Found) {
    let whole = |t: &str, tag: &str| tags(t, tag).next().map(|s| s.trim().to_string());
    let parsed = |t: &str, tag: &str| whole(t, tag).and_then(|s| s.parse::<f64>().ok());
    for events in tags(text, "MacroEvents") {
        // The name stands before its events.
        let at = events.as_ptr() as usize - text.as_ptr() as usize;
        let name = text[..at].rfind("<Name>").and_then(|i| text[i + 6..].split('<').next()).unwrap_or_default();
        let (mut all, mut wait) = (vec![], 0.);
        for e in tags(events, "MacroEvent").take(1000) {
            // Seconds in one version and milliseconds in the other.
            wait += parsed(e, "Number").map(|s| s * 1000.).or_else(|| parsed(e, "Delay")).unwrap_or(0.);
            let key = tags(e, "KeyEvent").next().and_then(|k| {
                let code = parsed(k, "Makecode")? as u32;
                let vk = unsafe { MapVirtualKeyW(code & 0xffff, MAPVK_VSC_TO_VK_EX) } as u16;
                Some((vk, k)).filter(|k| k.0 != 0)
            });
            let button = tags(e, "MouseEvent").next().and_then(|m| {
                Some(([1u16, 2, 4, 5, 6].get(parsed(m, "MouseButton").or_else(|| parsed(m, "Button"))? as usize).copied()?, m))
            });
            if let Some((key, k)) = key.or(button) {
                let up = parsed(k, "State") == Some(1.);
                all.push(Stroke { after: wait.clamp(0., 60_000.) as u16, key, up });
                wait = 0.;
            }
        }
        found.add(name, all);
    }
    for tag in ["DPIStages", "DpiStages", "SensitivityStages"] {
        for stages in tags(text, tag) {
            let steps = ["DPIX", "DpiX", "SensitivityX", "X"].iter().find_map(|t| {
                let all: Vec<u16> = tags(stages, t).filter_map(|s| s.trim().parse().ok()).collect();
                (!all.is_empty()).then_some(all)
            });
            found.add_steps(steps.into_iter().flatten());
        }
    }
}

// Windows brings its own SQLite.
#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "system" {
    fn sqlite3_open_v2(file: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, len: c_int, stmt: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_count(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_blob(stmt: *mut c_void, i: c_int) -> *const u8;
    fn sqlite3_column_bytes(stmt: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

struct Db(*mut c_void);
impl Drop for Db {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.0) };
    }
}

impl Db {
    /// Every cell of the answer.
    fn ask(&self, sql: &str) -> Vec<Vec<u8>> {
        let (mut all, mut stmt) = (vec![], null_mut());
        let Ok(sql) = CString::new(sql) else { return all };
        unsafe {
            if sqlite3_prepare_v2(self.0, sql.as_ptr(), -1, &mut stmt, null_mut()) == 0 {
                while sqlite3_step(stmt) == 100 {
                    for i in 0..sqlite3_column_count(stmt) {
                        let (p, n) = (sqlite3_column_blob(stmt, i), sqlite3_column_bytes(stmt, i));
                        if !p.is_null() && n > 0 {
                            all.push(std::slice::from_raw_parts(p, n as usize).to_vec());
                        }
                    }
                }
                sqlite3_finalize(stmt);
            }
        }
        all
    }
}

/// All JSON in a database. A copy is read, so that the program it belongs to is not disturbed.
fn tables(path: &Path) -> Result<Vec<Value>, String> {
    let dir = std::env::temp_dir().join(format!("openperipherals-bring-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let copy = dir.join("copy.db");
    let result = (|| {
        std::fs::copy(path, &copy).map_err(|e| e.to_string())?;
        for end in ["-wal", "-shm"] {
            let mut from = path.as_os_str().to_owned();
            from.push(end);
            let _ = std::fs::copy(from, dir.join(format!("copy.db{end}")));
        }
        let name = CString::new(copy.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let mut db = null_mut();
        // 2: read and write, which the notes beside the file need.
        let opened = unsafe { sqlite3_open_v2(name.as_ptr(), &mut db, 2, null_mut()) };
        let db = Db(db);
        if opened != 0 {
            return Err("The database could not be opened.".to_string());
        }
        let mut all = vec![];
        for t in db.ask("SELECT name FROM sqlite_master WHERE type='table'") {
            let t = String::from_utf8_lossy(&t).replace('"', "\"\"");
            all.extend(db.ask(&format!("SELECT * FROM \"{t}\"")).iter().filter(|c| c.first() == Some(&b'{')).filter_map(|c| serde_json::from_slice(c).ok()));
        }
        Ok(all)
    })();
    for f in ["copy.db", "copy.db-wal", "copy.db-shm"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = std::fs::remove_dir(&dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"cards":{"cards":[
        {"name":"Reload","macro":{"type":"SEQUENCE","sequence":{"simpleSequence":{"components":[
            {"keyboard":{"displayName":"R","hidUsage":21,"isDown":true}},{"delay":{"durationMs":50}},
            {"keyboard":{"displayName":"R","hidUsage":21,"isDown":false}}]}}}},
        {"name":"Copy","macro":{"type":"KEYSTROKE","keystroke":{"code":6,"modifiers":[224]}}},
        {"name":"Just A","macro":{"type":"KEYSTROKE","keystroke":{"code":4,"modifiers":[]}}},
        {"mouseSettings":{"dpiTable":[{"level":1600},{"level":400},{"level":800}]}}]}}"#;

    fn stroke(after: u16, key: u16, up: bool) -> Stroke {
        Stroke { after, key, up }
    }

    #[test]
    fn macros_and_steps_are_found_in_json() {
        let mut f = Found::default();
        walk(&serde_json::from_str(JSON).unwrap(), "", &mut f);
        assert_eq!(f.steps, [400, 800, 1600]);
        assert_eq!(f.macros.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Reload", "Copy"]);
        assert_eq!(f.macros[0].strokes, [stroke(0, 0x52, false), stroke(50, 0x52, true)]);
        assert_eq!(f.macros[1].strokes.iter().map(|s| (s.key, s.up)).collect::<Vec<_>>(), [(0xa2, false), (0x43, false), (0x43, true), (0xa2, true)]);
    }

    #[test]
    fn macros_are_found_in_xml() {
        let mut f = Found::default();
        xml("<Macro><Name>Jump</Name><MacroEvents><MacroEvent><Type>1</Type><KeyEvent><Makecode>57</Makecode><State>0</State></KeyEvent></MacroEvent>\
            <MacroEvent><Delay>40</Delay></MacroEvent><MacroEvent><KeyEvent><Makecode>57</Makecode><State>1</State></KeyEvent></MacroEvent></MacroEvents></Macro>\
            <DPIStages><DPIStage><DPIX>800</DPIX></DPIStage><DPIStage><DPIX>1600</DPIX></DPIStage></DPIStages>", &mut f);
        assert_eq!((f.macros.len(), f.macros[0].name.as_str()), (1, "Jump"));
        assert_eq!(f.macros[0].strokes, [stroke(0, 0x20, false), stroke(40, 0x20, true)]);
        assert_eq!(f.steps, [800, 1600]);
        let mut none = Found::default();
        xml("<MacroEvents><MacroEvent><KeyEvent>", &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn a_database_is_read_from_a_copy() {
        let path = std::env::temp_dir().join(format!("openperipherals-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let name = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        let mut db = null_mut();
        assert_eq!(unsafe { sqlite3_open_v2(name.as_ptr(), &mut db, 6, null_mut()) }, 0);
        let db = Db(db);
        db.ask("CREATE TABLE data (_id INTEGER, file BLOB)");
        db.ask(&format!("INSERT INTO data VALUES (1, '{JSON}')"));
        drop(db);
        let f = read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((f.macros.len(), f.steps.len()), (2, 3));
    }
}
