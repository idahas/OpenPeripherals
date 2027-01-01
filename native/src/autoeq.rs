//! The open AutoEq database of measured headphones.
use crate::{
    apo, eq,
    model::{EqState, FREQS},
};
use std::{fs, path::Path, time::Duration};

const BASE: &str = "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub by: String,
    pub rig: String,
}

impl Entry {
    pub fn source(&self) -> String {
        match (self.by.is_empty(), self.rig.is_empty()) {
            (true, true) => "in the AutoEq database".into(),
            (false, true) => format!("by {}", self.by),
            (true, false) => format!("on {}", self.rig),
            _ => format!("by {} on {}", self.by, self.rig),
        }
    }

    /// Tells it apart from all others.
    pub fn title(&self) -> String {
        format!("{} {}", self.name, self.source())
    }

    /// Whose measurements are usually preferred.
    fn rank(&self) -> usize {
        let by = self.by.to_lowercase();
        ["oratory1990", "crinacle", "rtings"].iter().position(|n| *n == by).unwrap_or(3)
    }
}

/// Lines look like `- [Name](./source/rig/Name) by source on rig`; names may hold brackets.
pub fn parse_index(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.trim().strip_prefix("- [")?.split_once("](./")?;
            let end = rest.char_indices().find_map(|(i, c)| {
                let tail = &rest[i + c.len_utf8()..];
                (c == ')' && (tail.is_empty() || tail.starts_with(" by ") || tail.starts_with(" on "))).then_some(i)
            })?;
            let tail = &rest[end + 1..];
            let (by, rig) = match tail.strip_prefix(" by ") {
                Some(t) => t.split_once(" on ").unwrap_or((t, "")),
                None => ("", tail.strip_prefix(" on ").unwrap_or("")),
            };
            Some(Entry { name: name.into(), path: rest[..end].into(), by: by.trim().into(), rig: rig.trim().into() })
        })
        .collect()
}

/// The words that tell models apart. "LIGHTSPEED" or "Gaming Headset" is written by some and
/// left out by others.
fn model(name: &str) -> Vec<String> {
    const NOISE: [&str; 7] = ["g", "wireless", "lightspeed", "gaming", "headset", "usb", "rgb"];
    let name = name.split('(').next().unwrap_or_default().to_lowercase();
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !NOISE.contains(w))
        .map(Into::into)
        .collect()
}

/// Every measurement of exactly this headset model, the best one first.
pub fn all<'a>(index: &'a [Entry], headset: &str) -> Vec<&'a Entry> {
    let wanted = model(headset);
    if wanted.len() < 2 {
        return vec![];
    }
    let mut found: Vec<_> = index.iter().filter(|e| model(&e.name) == wanted).collect();
    found.sort_by_key(|e| (!e.name.eq_ignore_ascii_case(headset), e.name.contains('('), e.rank()));
    found
}

/// Headphones whose name holds all these words, the closest first.
pub fn search<'a>(index: &'a [Entry], text: &str, limit: usize) -> Vec<&'a Entry> {
    let split = |s: &str| -> Vec<String> {
        s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(Into::into).collect()
    };
    let words = split(text);
    if words.is_empty() {
        return vec![];
    }
    let mut found: Vec<_> = index
        .iter()
        .filter_map(|e| {
            let name = split(&e.name);
            let mut parts = 0;
            for w in &words {
                if !name.contains(w) {
                    // The beginning of a word is enough while it is being typed.
                    name.iter().any(|n| n.starts_with(w.as_str())).then_some(())?;
                    parts += 1;
                }
            }
            Some(((parts, name.len(), e.rank()), e))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    found.into_iter().take(limit).map(|(_, e)| e).collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn profile_url(e: &Entry) -> Option<String> {
    let parts: Vec<String> = e.path.split('/').map(percent_decode).collect();
    if parts.iter().any(|p| p.is_empty() || p == "." || p == ".." || p.contains(['/', '\\'])) {
        return None;
    }
    let folder: Vec<_> = parts.iter().map(|p| percent_encode(p)).collect();
    Some(format!("{BASE}/{}/{}", folder.join("/"), percent_encode(&format!("{} ParametricEQ.txt", parts.last()?))))
}

fn get(url: &str) -> Result<String, String> {
    let agent: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let explain = |e: ureq::Error| match e {
        ureq::Error::StatusCode(404) => "That profile is no longer in the AutoEq database.".to_string(),
        ureq::Error::StatusCode(c) => format!("GitHub answered with error {c}. Try again later."),
        _ => "Could not reach GitHub. Check your internet connection.".to_string(),
    };
    agent.get(url).call().map_err(explain)?.body_mut().read_to_string().map_err(explain)
}

/// The list of headphones, kept for a day. An older copy is used if there is no connection.
pub fn index(dir: &Path) -> Result<Vec<Entry>, String> {
    let file = dir.join("autoeq-index.md");
    let fresh = fs::metadata(&file)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|a| a < Duration::from_secs(86400)));
    if !fresh {
        match get(&format!("{BASE}/INDEX.md")) {
            Ok(t) => {
                let list = parse_index(&t);
                if !list.is_empty() {
                    let _ = crate::store::write_atomic(&file, t.as_bytes());
                    return Ok(list);
                }
            }
            Err(e) if !file.exists() => return Err(e),
            Err(_) => {}
        }
    }
    let list = parse_index(&fs::read_to_string(&file).unwrap_or_default());
    if list.is_empty() { Err("The AutoEq list could not be read.".into()) } else { Ok(list) }
}

/// The same curve on the ten bands that headsets have, in whole dB.
pub fn ten_bands(e: &EqState) -> EqState {
    let mut gains = [0.; 10];
    gains.iter_mut().zip(eq::gains_at(e, &FREQS)).for_each(|(g, v)| *g = v as f32);
    EqState::from_gains(&e.preset, &gains)
}

pub fn load(e: &Entry) -> Result<EqState, String> {
    let url = profile_url(e).ok_or("That entry has an unexpected path.")?;
    apo::parse(&get(&url)?).ok_or("That profile has no filters.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = "# Index\n- [Logitech G733](./Rtings/over-ear/Logitech%20G733) by Rtings on HMS II.3\n- [HyperX Cloud II (wired)](./oratory1990/over-ear/HyperX%20Cloud%20II%20(wired)) by oratory1990\n- [HyperX Cloud II](./crinacle/HyperX%20Cloud%20II) by crinacle on GRAS 43AG-7\nnot a line";

    #[test]
    fn parses_names_with_brackets() {
        let i = parse_index(INDEX);
        assert_eq!(i.len(), 3);
        assert_eq!((i[0].by.as_str(), i[0].rig.as_str()), ("Rtings", "HMS II.3"));
        assert_eq!(i[1].path, "oratory1990/over-ear/HyperX%20Cloud%20II%20(wired)");
    }

    #[test]
    fn finds_exactly_the_connected_model() {
        let i = parse_index(
            "- [Logitech G733 LIGHTSPEED](./Filk/a) by Filk\n\
             - [Logitech G733 LIGHTSPEED](./Rtings/b) by Rtings on HMS II.3\n\
             - [Logitech G735](./Rtings/c) by Rtings on HMS II.3\n\
             - [Logitech G PRO X 2 LIGHTSPEED (fabric earpads)](./Filk/d) by Filk\n\
             - [Logitech G PRO X 2 LIGHTSPEED](./Filk/e) by Filk\n\
             - [HyperX Cloud II](./oratory1990/f) by oratory1990\n\
             - [HyperX Cloud II Wireless](./Rtings/g) by Rtings on HMS II.3\n\
             - [HyperX Cloud III](./Rtings/h) by Rtings on HMS II.3\n\
             - [HyperX Cloud Stinger 2](./Rtings/i) by Rtings on HMS II.3",
        );
        let path = |n: &str| all(&i, n).first().map(|e| e.path.as_str());
        assert_eq!(path("Logitech G733"), Some("Rtings/b"));
        assert_eq!(path("Logitech PRO X 2 LIGHTSPEED"), Some("Filk/e"));
        assert_eq!(path("HyperX Cloud II Wireless"), Some("Rtings/g"));
        assert_eq!(path("HyperX Cloud Stinger 2 Wireless"), Some("Rtings/i"));
        // Another model is never taken instead.
        assert_eq!(path("HyperX Cloud III S Wireless"), None);
        assert_eq!(path("HyperX Cloud II Core Wireless"), None);
        assert_eq!(path("Logitech headset"), None);
        // And every measurement of the right one is offered, its variants last.
        let paths = |n: &str| all(&i, n).iter().map(|e| e.path.as_str()).collect::<Vec<_>>();
        assert_eq!(paths("Logitech G733"), ["Rtings/b", "Filk/a"]);
        assert_eq!(paths("Logitech PRO X 2 LIGHTSPEED"), ["Filk/e", "Filk/d"]);
    }

    #[test]
    fn inzone_generations_are_not_interchangeable() {
        let list = parse_index(
            "- [Sony INZONE H9](./Rtings/a) by Rtings\n\
             - [Sony INZONE H7](./Rtings/b) by Rtings",
        );
        assert!(all(&list, "Sony INZONE H9 II").is_empty());
        assert_eq!(search(&list, "H9", 5)[0].name, "Sony INZONE H9");
        let updated = parse_index("- [Sony INZONE H9 II](./Rtings/c) by Rtings");
        assert_eq!(all(&updated, "Sony INZONE H9 II").len(), 1);
        assert!(all(&updated, "Sony INZONE H9").is_empty());
    }

    #[test]
    fn search_finds_by_words_and_their_beginnings() {
        let i = parse_index(
            "- [HyperX Cloud III](./Rtings/h) by Rtings on HMS II.3\n\
             - [HyperX Cloud II Wireless](./Rtings/g) by Rtings on HMS II.3\n\
             - [HyperX Cloud II](./Filk/x) by Filk\n\
             - [HyperX Cloud II](./oratory1990/f) by oratory1990\n\
             - [Sennheiser HD 600](./oratory1990/s) by oratory1990",
        );
        let found = |t: &str| search(&i, t, 9).iter().map(|e| e.path.as_str()).collect::<Vec<_>>();
        assert_eq!(found("cloud ii"), ["oratory1990/f", "Filk/x", "Rtings/g", "Rtings/h"]);
        assert_eq!(found("  HD-600 senn"), ["oratory1990/s"]);
        assert_eq!(found("cloud 9"), [""; 0]);
        assert_eq!(found(" - "), [""; 0]);
        assert_eq!(search(&i, "hyperx", 2).len(), 2);
    }

    #[test]
    fn ten_bands_follow_the_curve() {
        let e = apo::parse("Preamp: -4 dB\nFilter 1: ON PK Fc 4000 Hz Gain 5.0 dB Q 1.41").unwrap();
        let t = ten_bands(&e);
        assert!(eq::is_graphic(&t));
        assert_eq!((t.bands[7].gain, t.bands[0].gain), (5., 0.));
    }

    #[test]
    fn urls_are_encoded_and_cannot_escape() {
        let i = parse_index(INDEX);
        assert_eq!(
            profile_url(&i[0]).unwrap(),
            format!("{BASE}/Rtings/over-ear/Logitech%20G733/Logitech%20G733%20ParametricEQ.txt")
        );
        for p in ["a/../b", "a/%2e%2e/b", "a//b", "a/b%2f..%2fc"] {
            assert!(profile_url(&Entry { path: p.into(), ..i[0].clone() }).is_none(), "{p}");
        }
    }
}
