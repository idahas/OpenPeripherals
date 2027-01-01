//! What the keys of the QK61HE-AL do, their own colours, and their calibration. All of it is kept
//! in the keyboard. Formats follow https://he.qwertykey.eu/. Everything written is read again.
use super::qk::{Board, ROWS, keys};
use openperipherals::{hid::onboard, model::KeyPaint};
use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
/// What one key does: a kind and three numbers. All zero is what is printed on it.
pub(crate) type Does = [u8; 4];
const SLOTS: usize = 132;
const PAGE: usize = 14;
const SPECIALS: usize = 40;
const FAILED: &str = "The keyboard did not keep that. Nothing else was changed.";
/// Under the space bar lie more lamps, which get its colour.
const SPACE: u8 = 116;
const BESIDE_SPACE: [usize; 4] = [114, 115, 117, 118];
/// Set while the keys are being measured. Someone may end it before.
pub(crate) static STOP: AtomicBool = AtomicBool::new(false);

const MEDIA: [(u8, u16, &str); 7] = [
    (0x13, 0xb3, "Play / pause"),
    (0x14, 0xb0, "Next track"),
    (0x15, 0xb1, "Previous track"),
    (0x16, 0xb2, "Stop the music"),
    (0x12, 0xad, "Mute"),
    (0x10, 0xaf, "Volume up"),
    (0x11, 0xae, "Volume down"),
];
const MODIFIERS: [(u8, &str); 8] =
    [(0xe0, "Ctrl"), (0xe1, "Shift"), (0xe2, "Alt"), (0xe3, "Win"), (0xe4, "Right Ctrl"), (0xe5, "Right Shift"), (0xe6, "Right Alt"), (0xe7, "Right Win")];

/// A key that does more than one thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Special {
    /// Tap, hold, and after how many hundredths of a second it is a hold.
    TapHold(Does, Does, u8),
    /// The first a little down, the second further down, both in tenths of a millimetre.
    Depths(Does, Does, u8, u8),
    /// On with one press and off with the next.
    Toggle(Does),
    /// Two keys that act together: the one pressed deeper wins.
    Deepest(Does, Does),
}

/// The key's place in the keyboard's own numbering, for a plain key with no modifier.
fn plain_slot(d: Does) -> Option<u8> {
    (d[0] == 0 && d[2] == 0 && d[3] == 0).then(|| super::qk::slot_of_hid(d[1])).flatten()
}

impl Special {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Special::Depths(a, b, first, second) => {
                let mut v = vec![1, *first, *second, second.saturating_sub(5).max(1), first.saturating_sub(5).max(1)];
                for (key, steps) in [(*a, [1, 0, 0, 0]), (*b, [0, 1, 0, 0]), ([0; 4], [0; 4]), ([0; 4], [0; 4])] {
                    v.extend(key);
                    v.extend(steps);
                }
                v
            }
            Special::TapHold(tap, hold, time) => [&[2][..], hold, tap, &[*time]].concat(),
            Special::Toggle(key) => [&[3][..], key].concat(),
            Special::Deepest(a, b) => {
                let (Some(sa), Some(sb)) = (plain_slot(*a), plain_slot(*b)) else { return vec![] };
                [&[4][..], a, &[sa / 22, sa % 22], b, &[sb / 22, sb % 22]].concat()
            }
        }
    }
    fn read(d: &[u8]) -> Option<Special> {
        let key = |i: usize| -> Does { d[i..i + 4].try_into().unwrap() };
        match d[0] {
            1 => Some(Special::Depths(key(5), key(13), d[1], d[2])),
            2 => Some(Special::TapHold(key(5), key(1), d[9])),
            3 => Some(Special::Toggle(key(1))),
            4 => Some(Special::Deepest(key(1), key(7))),
            _ => None,
        }
    }
    fn sound(&self) -> bool {
        let plain = |d: &Does| matches!(d[0], 0 | 7) && *d != [0; 4];
        match self {
            Special::TapHold(a, b, t) => plain(a) && plain(b) && (1..=200).contains(t),
            Special::Depths(a, b, x, y) => plain(a) && plain(b) && *x >= 1 && x < y && *y <= 33,
            Special::Toggle(a) => plain(a),
            Special::Deepest(a, b) => a != b && plain_slot(*a).is_some() && plain_slot(*b).is_some(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Map {
    /// Without and with Fn.
    pub keys: [Vec<Does>; 2],
    /// As the keyboard keeps them.
    pub specials: Vec<Vec<u8>>,
}

impl Map {
    pub fn does(&self, fun: bool, slot: u8) -> Does {
        self.keys[fun as usize].get(slot as usize).copied().unwrap_or_default()
    }
    pub fn special(&self, fun: bool, slot: u8) -> Option<Special> {
        let d = self.does(fun, slot);
        if d[0] != 23 { None } else { Special::read(self.specials.get(d[1] as usize)?) }
    }
    /// Nothing for a key that does what is printed on it.
    pub fn name(&self, fun: bool, slot: u8) -> String {
        match self.special(fun, slot) {
            Some(Special::TapHold(a, b, _)) => format!("{} · hold {}", name(a), name(b)),
            Some(Special::Depths(a, b, ..)) => format!("{} · deep {}", name(a), name(b)),
            Some(Special::Toggle(a)) => format!("{} on/off", name(a)),
            Some(Special::Deepest(a, b)) => format!("{} / {} deepest", name(a), name(b)),
            None => name(self.does(fun, slot)),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Ask {
    Read,
    Put(bool, u8, Does),
    Special(bool, u8, Special),
    Paint(Box<[[u8; 3]; SLOTS]>, i32),
    Calibrate,
}

/// The number of a key among those of a USB keyboard, from the Windows one.
fn plain(key: u16) -> Option<Does> {
    match onboard::hid(key)? {
        (code, false) => Some([0, code as u8, 0, 0]),
        (_, true) => MEDIA.iter().find(|m| m.1 == key).map(|m| [7, m.0, 0, 0]),
    }
}

/// Every single thing a key can do, by name.
pub(crate) fn choices(windows: &[(u16, String)]) -> Vec<(String, Does)> {
    let keys = windows.iter().filter_map(|(k, n)| Some((n.clone(), plain(*k)?)));
    let more = [("PrtSc", 0x46), ("Scroll Lock", 0x47), ("Pause", 0x48), ("Page Up", 0x4b), ("Page Down", 0x4e), ("Menu", 0x65), ("`", 0x35)];
    keys.chain(more.map(|(n, c)| (n.to_string(), [0, c, 0, 0])))
        .chain(MODIFIERS.map(|(c, n)| (n.to_string(), [0, c, 0, 0])))
        .chain(MEDIA.map(|(c, _, n)| (n.to_string(), [7, c, 0, 0])))
        .collect()
}

/// One modifier and a key, as the keyboard sends them together.
pub(crate) fn together(modifiers: u32, key: u16) -> Option<Does> {
    let m = onboard::hid_modifiers(modifiers);
    let Some([0, code, ..]) = plain(key) else { return None };
    (m.count_ones() == 1).then(|| [13, 0xe0 + m.trailing_zeros() as u8, code, 0])
}

pub(crate) fn name(d: Does) -> String {
    let key = |code: u8| {
        let mut all = choices(&super::super::shortcuts::keys::choices()).into_iter();
        all.find(|(_, x)| *x == [0, code, 0, 0]).map_or_else(|| format!("Key {code}"), |x| x.0)
    };
    match d {
        [0, 0, 0, 0] => String::new(),
        [0, code, 0, 0] => key(code),
        [7, m, ..] => MEDIA.iter().find(|x| x.0 == m).map_or("Media key", |x| x.2).into(),
        [13, m, k, _] => format!("{} + {}", key(m), key(k)),
        [16, ..] => "Macro".into(),
        [23, ..] => "Special".into(),
        [1, ..] => "Fn".into(),
        _ => "Set in Studio".into(),
    }
}

/// The colour of every lamp: the lowest layer, and the painted keys on it.
pub(crate) fn colors(p: &KeyPaint) -> Box<[[u8; 3]; SLOTS]> {
    let mut all = Box::new([[0; 3]; SLOTS]);
    for row in ROWS {
        let mut x = 0.;
        for (slot, _, wide) in row.iter().copied() {
            let at = (x + wide / 2.) / 15.;
            x += wide;
            // Fn is the only key without a number of its own here.
            let slot = if slot == 0 { 122 } else { slot };
            let base = match p.base {
                0 => p.colors[0],
                1 => std::array::from_fn(|i| (f32::from(p.colors[0][i]) * (1. - at) + f32::from(p.colors[1][i]) * at).round() as u8),
                2 => [0., 1. / 3., 2. / 3.].map(|c| ((2. - ((at - c + 0.5f32).rem_euclid(1.) - 0.5).abs() * 6.).clamp(0., 1.) * 255.) as u8),
                _ => [0; 3],
            };
            all[slot as usize] = p.keys.get(&slot).copied().unwrap_or(base);
        }
    }
    BESIDE_SPACE.iter().for_each(|i| all[*i] = all[SPACE as usize]);
    all
}

fn read(h: &Board) -> Result<Map> {
    let mut map = Map::default();
    for (i, layer) in [128, 130].into_iter().enumerate() {
        for page in h.stream([24, layer], 10)? {
            map.keys[i].extend(page[5..5 + page[4].min(56) as usize].chunks_exact(4).map(|d| -> Does { d.try_into().unwrap() }));
        }
        if map.keys[i].len() != SLOTS {
            return Err("The keyboard answered in a way this app does not know. Nothing was changed.");
        }
    }
    map.specials = h.stream([34, 128], SPECIALS as u8)?.iter().map(|p| p[5..45].to_vec()).collect();
    Ok(map)
}

/// Change one key and leave the thirteen others of its page as they are.
fn put(h: &Board, map: &Map, fun: bool, slot: u8, does: Does) -> Result<()> {
    if !keys().any(|k| k.0 == slot) {
        return Err("This key is fixed.");
    }
    let page = slot as usize / PAGE;
    let mut all = map.keys[fun as usize].clone();
    all[slot as usize] = does;
    let part = all.chunks(PAGE).nth(page).ok_or(FAILED)?;
    let mut p = vec![24, if fun { 2 } else { 0 }, 0, page as u8, part.len() as u8 * 4];
    p.extend(part.iter().flatten());
    h.send(&p)?;
    settle();
    let now = read(h)?;
    if now.keys[fun as usize] == all && now.keys[!fun as usize] == map.keys[!fun as usize] { Ok(()) } else { Err(FAILED) }
}

fn settle() {
    std::thread::sleep(Duration::from_millis(60));
}

fn write_special(h: &Board, place: usize, data: &[u8]) -> Result<()> {
    let mut p = vec![34, place as u8, 0, 0, 50];
    p.extend(data);
    h.send(&p)?;
    settle();
    let now = read(h)?;
    if now.specials[place].starts_with(data) && now.specials[place][data.len()..].iter().all(|b| *b == 0) { Ok(()) } else { Err(FAILED) }
}

/// The place of a special key that no key uses any more.
fn unused(map: &Map, place: usize) -> bool {
    map.keys.iter().flatten().all(|d| d[0] != 23 || d[1] as usize != place)
}

pub(crate) fn run(ask: Ask, mut progress: impl FnMut(Vec<u8>)) -> Result<(Map, &'static str)> {
    let h = Board::open()?;
    let map = read(&h)?;
    let note = match ask {
        Ask::Read => return Ok((map, "")),
        Ask::Put(fun, slot, does) => {
            let old = map.does(fun, slot);
            put(&h, &map, fun, slot, does)?;
            if old[0] == 23 {
                let now = read(&h)?;
                if unused(&now, old[1] as usize) && (old[1] as usize) < SPECIALS {
                    write_special(&h, old[1] as usize, &[0; 40])?;
                }
            }
            "Saved in the keyboard."
        }
        Ask::Special(fun, slot, what) => {
            if !what.sound() {
                return Err("Choose every key first. For two depths, the second has to be the deeper one.");
            }
            let old = map.does(fun, slot);
            // Its own place again, unless another key shares it.
            let own = (old[0] == 23).then_some(old[1] as usize).filter(|i| *i < SPECIALS && map.keys.iter().flatten().filter(|d| **d == old).count() == 1);
            let free = || (0..SPECIALS).find(|i| unused(&map, *i) && map.specials[*i].iter().all(|b| *b == 0));
            let place = own.or_else(free).ok_or("All forty special keys are in use.")?;
            write_special(&h, place, &what.bytes())?;
            put(&h, &read(&h)?, fun, slot, [23, place as u8, place as u8, 0])?;
            "Saved in the keyboard."
        }
        Ask::Paint(colors, level) => {
            let bytes: Vec<u8> = colors.iter().flatten().copied().collect();
            for (i, part) in bytes.chunks(54).enumerate() {
                let mut p = vec![9, 0, 0, i as u8, part.len() as u8];
                p.extend(part);
                h.send(&p)?;
                std::thread::sleep(Duration::from_millis(12));
            }
            settle();
            let now: Vec<u8> = h.stream([9, 128], 8)?.iter().flat_map(|p| p[5..5 + p[4].min(54) as usize].to_vec()).collect();
            if now != bytes {
                return Err(FAILED);
            }
            drop(h);
            super::qk::light(&super::qk::LightChange {
                mode: super::qk::LIGHT_CUSTOM, level, speed: 50, rainbow: false, rgb: None, bg: None, direction: None,
            })?;
            return Ok((map, "The keyboard shows it."));
        }
        Ask::Calibrate => calibrate(&h, &mut progress)?,
    };
    Ok((read(&h)?, note))
}

fn calibrate(h: &Board, progress: &mut impl FnMut(Vec<u8>)) -> Result<&'static str> {
    STOP.store(false, Relaxed);
    h.send(&[33, 0, 0, 0, 24, 8])?;
    let mut end = Instant::now() + Duration::from_secs(60);
    let result = loop {
        if STOP.load(Relaxed) || Instant::now() > end {
            break Ok("Stopped. Keys you did not press keep what they had.");
        }
        match h.event(100) {
            Err(e) => break Err(e),
            Ok(None) => {}
            Ok(Some(p)) if p[0] == 33 && p[5] == 8 => match p[6] {
                0 => return Ok("Every key is calibrated."),
                1 => {
                    progress((0..SLOTS as u8).filter(|s| p[7 + (s % 22) as usize] >> (s / 22) & 1 == 1).collect());
                    end = Instant::now() + Duration::from_secs(60);
                }
                _ => break Err("The keyboard could not measure its keys. Try it again."),
            },
            Ok(_) => {}
        }
    };
    let _ = h.send(&[33, 0, 0, 0, 24, 8, 1]);
    settle();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Map {
        Map { keys: [vec![[0; 4]; SLOTS], vec![[0; 4]; SLOTS]], specials: vec![vec![0; 40]; SPECIALS] }
    }

    #[test]
    fn special_keys_are_written_as_the_maker_does() {
        let k = |c| [0, c, 0, 0];
        // Captured from the maker's page: hold comes first.
        assert_eq!(Special::TapHold(k(4), k(5), 20).bytes(), [2, 0, 5, 0, 0, 0, 4, 0, 0, 20]);
        assert_eq!(Special::Toggle(k(6)).bytes(), [3, 0, 6, 0, 0]);
        let deep = Special::Depths(k(7), k(8), 11, 33);
        assert_eq!(deep.bytes()[..21], [1, 11, 33, 28, 6, 0, 7, 0, 0, 1, 0, 0, 0, 0, 8, 0, 0, 0, 1, 0, 0]);
        for s in [Special::TapHold(k(4), k(5), 20), Special::Toggle(k(6)), deep] {
            let mut d = s.bytes();
            assert!(s.sound() && d.len() <= 40);
            d.resize(40, 0);
            assert_eq!(Special::read(&d), Some(s));
        }
        assert!(!Special::Depths(k(7), k(8), 20, 10).sound() && !Special::Toggle([0; 4]).sound());
    }

    #[test]
    fn keys_have_names() {
        let mut m = map();
        assert_eq!(m.name(false, 46), "");
        m.keys[0][46] = together(2, 0x43).unwrap();
        m.keys[1][46] = [7, 0x13, 0, 0];
        assert_eq!((m.name(false, 46), m.name(true, 46)), ("Ctrl + C".into(), "Play / pause".into()));
        m.keys[0][66] = [23, 3, 3, 0];
        m.specials[3] = { let mut d = Special::TapHold([0, 0x29, 0, 0], [0, 0xe0, 0, 0], 20).bytes(); d.resize(40, 0); d };
        assert_eq!(m.name(false, 66), "Esc · hold Ctrl");
        assert!(!unused(&m, 3) && unused(&m, 4));
        assert_eq!((together(6, 0x43), together(2, 0xb3)), (None, None));
    }

    #[test]
    fn painted_keys_lie_on_the_base() {
        let mut p = KeyPaint { base: 1, colors: [[0; 3], [150, 0, 0]], keys: Default::default() };
        p.keys.insert(46, [1, 2, 3]);
        p.keys.insert(SPACE, [9, 9, 9]);
        let c = colors(&p);
        assert_eq!((c[46], c[114], c[118]), ([1, 2, 3], [9; 3], [9; 3]));
        assert!(c[22][0] < c[36][0], "from left to right");
        assert_eq!(colors(&KeyPaint { base: 3, ..Default::default() }).iter().flatten().max(), Some(&0));
    }
}
