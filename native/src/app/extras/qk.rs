//! QK61HE-AL only. Report offsets below exclude HID report ID 1.
//! Firmware layout and command formats follow https://he.qwertykey.eu/.
use hidapi::{HidApi, HidDevice};
use openperipherals::model::KeysBefore;
use std::time::{Duration, Instant};
type Result<T> = std::result::Result<T, &'static str>;
type Report = [u8; 63];
/// A key is row × 22 + column. The table is that of the maker for this model.
pub(super) const WASD: [u8; 4] = [46, 68, 69, 70];
type Key = (u8, &'static str, f32);
/// Each row of the keyboard: the key, what it says and its width. Fn is fixed and has no number.
pub const ROWS: [&[Key]; 5] = [
    &[(22, "Esc", 1.), (23, "1", 1.), (24, "2", 1.), (25, "3", 1.), (26, "4", 1.), (27, "5", 1.), (28, "6", 1.), (29, "7", 1.), (30, "8", 1.),
        (31, "9", 1.), (32, "0", 1.), (33, "-", 1.), (34, "=", 1.), (36, "Back", 2.)],
    &[(44, "Tab", 1.5), (45, "Q", 1.), (46, "W", 1.), (47, "E", 1.), (48, "R", 1.), (49, "T", 1.), (50, "Y", 1.), (51, "U", 1.), (52, "I", 1.),
        (53, "O", 1.), (54, "P", 1.), (55, "[", 1.), (56, "]", 1.), (58, "\\", 1.5)],
    &[(66, "Caps", 1.75), (68, "A", 1.), (69, "S", 1.), (70, "D", 1.), (71, "F", 1.), (72, "G", 1.), (73, "H", 1.), (74, "J", 1.), (75, "K", 1.),
        (76, "L", 1.), (77, ";", 1.), (78, "'", 1.), (80, "Enter", 2.25)],
    &[(88, "Shift", 2.25), (90, "Z", 1.), (91, "X", 1.), (92, "C", 1.), (93, "V", 1.), (94, "B", 1.), (95, "N", 1.), (96, "M", 1.), (97, ",", 1.),
        (98, ".", 1.), (99, "/", 1.), (100, "Shift", 2.75)],
    &[(110, "Ctrl", 1.25), (111, "Win", 1.25), (112, "Alt", 1.25), (116, "Space", 6.25), (119, "Alt", 1.25), (120, "Menu", 1.25), (121, "Ctrl", 1.25),
        (0, "Fn", 1.25)],
];
pub fn keys() -> impl Iterator<Item = &'static Key> {
    ROWS.iter().flat_map(|r| r.iter()).filter(|k| k.0 != 0)
}
/// The HID usage of each key that Windows sees, in the keyboard's numbering.
pub(super) const HID: [(u8, u8); 60] = [
    (22, 41), (23, 30), (24, 31), (25, 32), (26, 33), (27, 34), (28, 35), (29, 36), (30, 37), (31, 38), (32, 39), (33, 45), (34, 46), (36, 42),
    (44, 43), (45, 20), (46, 26), (47, 8), (48, 21), (49, 23), (50, 28), (51, 24), (52, 12), (53, 18), (54, 19), (55, 47), (56, 48), (58, 49),
    (66, 57), (68, 4), (69, 22), (70, 7), (71, 9), (72, 10), (73, 11), (74, 13), (75, 14), (76, 15), (77, 51), (78, 52), (80, 40),
    (88, 225), (90, 29), (91, 27), (92, 6), (93, 25), (94, 5), (95, 17), (96, 16), (97, 54), (98, 55), (99, 56), (100, 229),
    (110, 224), (111, 227), (112, 226), (116, 44), (119, 230), (120, 101), (121, 228),
];
/// What Windows calls a key, by its HID usage, for the SOCD rules.
pub fn hid_of(slot: u8) -> Option<u8> {
    HID.iter().find(|(s, _)| *s == slot).map(|(_, h)| *h)
}
pub fn slot_of_hid(hid: u8) -> Option<u8> {
    HID.iter().find(|(_, h)| *h == hid).map(|(s, _)| *s)
}
pub fn hid_name(hid: u8) -> &'static str {
    ROWS.iter().flat_map(|r| r.iter()).find(|(slot, ..)| hid_of(*slot) == Some(hid)).map_or("", |k| k.1)
}

/// The lighting effects the keyboard runs, in the order they are shown. The second value is the
/// firmware's own number for it.
pub const LIGHTING: [(&str, i32); 17] = [
    ("Wave", 2), ("Breath", 1), ("Neon", 3), ("Stars", 9), ("Radar", 4), ("Static", 0), ("Auto Ripple", 14),
    ("Mode 15", 15), ("Single", 6), ("Laser", 7), ("Cross", 11), ("Speed", 12), ("Fireworks", 16), ("Ripple", 8),
    ("Marquee", 5), ("Music", 100), ("Custom", 10),
];
/// The index that means the lights are off. All other indices are those of `LIGHTING`.
pub const LIGHT_OFF: i32 = 17;
/// The lighting layer that shows the colours painted on the keys.
pub const LIGHT_CUSTOM: i32 = 16;
/// The directions of the effects, in the order they are shown.

/// The ways two opposite keys can be resolved.
pub const SOCD_MODES: [(&str, u8); 4] = [("Last wins", 0), ("Key 1 wins", 1), ("Key 2 wins", 2), ("Neutral", 3)];
pub const SOCD_SLOTS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rule {
    pub slot: u8,
    /// 0 last wins, 1 key 1 wins, 2 key 2 wins, 3 neutral.
    pub mode: u8,
    /// HID usage codes.
    pub key1: u8,
    pub key2: u8,
}

/// Which part of the keyboard is being read or changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Light = 0,
    Triggers = 1,
    Device = 2,
}

/// The game lock settings the keyboard stores, besides the Fn + Win switch itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct WinLock {
    pub win: bool,
    pub shift_tab: bool,
    pub alt_tab: bool,
    pub alt_f4: bool,
    pub six: bool,
}

impl WinLock {
    fn from_info(r: &[u8; 18]) -> Self {
        let f = r[15];
        WinLock { win: f & 1 != 0, shift_tab: f & 2 != 0, alt_tab: f & 8 != 0, alt_f4: f & 4 != 0, six: r[17] & 1 != 0 }
    }
    fn mask(&self) -> u8 {
        u8::from(self.win) | u8::from(self.shift_tab) << 1 | u8::from(self.alt_tab) << 2 | u8::from(self.alt_f4) << 3
    }
}

const BUSY: &str = "Keyboard unavailable. Close Studio and check the USB connection.";
const UNKNOWN: &str = "Unexpected keyboard response. Check your settings in Studio.";
const VERIFY: &str = "Could not confirm all changes. Check the keyboard in Studio.";
pub(super) struct Board {
    dev: HidDevice,
    /// 0: a keyboard, 1: Xbox controller, 2: classic controller.
    pub pad: i32,
    pub firmware: String,
}

impl Board {
    pub(super) fn open() -> Result<Self> {
        let api = HidApi::new().map_err(|_| BUSY)?;
        let mut targets = api.device_list().filter(|d| {
            d.vendor_id() == 0x2e3c
                && matches!(d.product_id(), 0xc368 | 0xc366 | 0xc367)
                && d.usage_page() == 0xff1b
                && d.usage() == 0x91
        });
        let d = targets.next().ok_or(BUSY)?;
        let pid = d.product_id();
        if targets.next().is_some() {
            return Err("Connect only one QK61HE-AL.");
        }
        let dev = d.open_device(&api).map_err(|_| BUSY)?;
        let mut board = Self { dev, pad: if pid == 0xc366 { 1 } else if pid == 0xc367 { 2 } else { 0 }, firmware: String::new() };
        let id = board.read(&[13], 0)?;
        let fields: Vec<&[u8]> = id[5..].split(|&x| x == b',').collect();
        if !fields.iter().any(|s| *s == b"QK61USQMJDLHEARGB") {
            return Err(UNKNOWN);
        }
        if let Some(f) = fields.get(5) {
            let text: String = f.iter().filter(|b| (0x20..0x7f).contains(*b)).map(|&b| b as char).collect();
            board.firmware = text.replace('V', "").replace('_', ".");
        }
        Ok(board)
    }
    /// Whatever the keyboard says next.
    #[allow(dead_code)]
    pub(super) fn event(&self, wait: i32) -> Result<Option<Report>> {
        let mut frame = [0; 64];
        match self.dev.read_timeout(&mut frame, wait) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(frame[1..].try_into().unwrap())),
            Err(_) => Err(BUSY),
        }
    }
    /// All pages of one answer, in their order.
    #[allow(dead_code)]
    pub(super) fn stream(&self, ask: [u8; 2], pages: u8) -> Result<Vec<Report>> {
        self.send(&ask)?;
        let mut all: Vec<Option<Report>> = vec![None; pages as usize];
        let end = Instant::now() + Duration::from_secs(2);
        while all.iter().any(Option::is_none) {
            if Instant::now() > end {
                return Err(UNKNOWN);
            }
            let Some(p) = self.event(350)? else { return Err(UNKNOWN) };
            if p[..2] == ask && p[2] == 0 && p[3] < pages && p[4] > 0 && p[4] <= 58 {
                all[p[3] as usize] = Some(p);
            }
        }
        Ok(all.into_iter().flatten().collect())
    }
    pub(super) fn send(&self, data: &[u8]) -> Result<()> {
        let mut frame = [0; 64];
        frame[0] = 1;
        frame[1..=data.len()].copy_from_slice(data);
        if self.dev.write(&frame).map_err(|_| BUSY)? != 64 {
            return Err(BUSY);
        }
        Ok(())
    }
    // Some queries stream multiple pages. Match command, page and subcommand.
    fn read(&self, data: &[u8], page: u8) -> Result<Report> {
        // SOCD pages 0 and 1 arrive together in response to one query.
        if data[0] != 36 || page == 0 {
            self.send(data)?;
        }
        for _ in 0..12 {
            let mut frame = [0; 64];
            if self.dev.read_timeout(&mut frame, 350).map_err(|_| BUSY)? != 64 {
                return Err(UNKNOWN);
            }
            let p = &frame[1..];
            if frame[0] != 1 || p[0] != data[0] || p[3] != page {
                continue;
            }
            let valid = match p[0] {
                13 => p[4] == 50,
                7 => p[4] >= 12,
                36 => p[1] == data[1] && p[4] == if p[1] == 1 { 40 } else { 6 },
                33 => {
                    p[5] == data[5]
                        && if p[5] == 4 {
                            p[4] == 6
                        } else {
                            p[4] == 12 && p[15..17] == data[6..8]
                        }
                }
                _ => false,
            };
            if valid {
                return Ok(p.try_into().unwrap());
            }
        }
        Err(UNKNOWN)
    }
    fn key(&self, slot: u8) -> Result<Report> {
        self.read(&[33, 0, 0, 0, 24, 5, slot / 22, slot % 22], 0)
    }
    fn pairs(&self) -> Result<[u8; 80]> {
        let mut out = [0; 80];
        for (i, page) in out.chunks_exact_mut(40).enumerate() {
            let p = self.read(&[36, 1], i as u8)?;
            page.copy_from_slice(&p[5..45]);
        }
        Ok(out)
    }
    fn power(&self) -> Result<bool> {
        match self.read(&[36, 2], 0)?[5] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(UNKNOWN),
        }
    }
    /// All rules for opposite keys at once. They stay in the keyboard.
    fn set_power(&self, on: bool) -> Result<()> {
        if self.power()? == on {
            return Ok(());
        }
        self.send(&[36, 3, 0, 0, 1, on as u8])?;
        for wait in [20, 60, 150] {
            std::thread::sleep(Duration::from_millis(wait));
            if self.power()? == on {
                return Ok(());
            }
        }
        Err(VERIFY)
    }
    /// The values as the keyboard gives them.
    fn set_keys(&self, mode: u8, values: [u8; 8], keys: &[u8]) -> Result<()> {
        self.send(&raw(mode, values, keys))?;
        for key in keys {
            let q = self.key(*key)?;
            if q[6] != mode || q[7] != values[0] || q[11] != values[4] || (mode != 0 && q[9..11] != values[2..4]) {
                return Err(VERIFY);
            }
        }
        Ok(())
    }
    fn write_rule(&self, pages: &mut [u8; 80], slot: usize, rule: [u8; 4]) -> Result<()> {
        pages[slot * 4..slot * 4 + 4].copy_from_slice(&rule);
        let page = slot / 10;
        let mut p = vec![36, 0, 0, page as u8, 40];
        p.extend_from_slice(&pages[page * 40..page * 40 + 40]);
        self.send(&p)?;
        std::thread::sleep(Duration::from_millis(40));
        if self.pairs()? != *pages {
            return Err(VERIFY);
        }
        Ok(())
    }
    fn read_poll(&self) -> Result<i32> {
        self.send(&[33, 0, 0, 0, 1, 9])?;
        for _ in 0..8 {
            let mut frame = [0; 64];
            if self.dev.read_timeout(&mut frame, 350).map_err(|_| BUSY)? != 64 {
                return Err(UNKNOWN);
            }
            let p = &frame[1..];
            if frame[0] == 1 && p[0] == 33 && p[5] == 9 {
                return Ok(match p[6] {
                    1 | 2 | 4 | 8 => i32::from(p[6]),
                    _ => 4,
                });
            }
        }
        Err(UNKNOWN)
    }
    fn write_poll(&self, rate: i32) -> Result<()> {
        if ![1, 2, 4, 8].contains(&rate) {
            return Err(UNKNOWN);
        }
        self.send(&[33, 0, 0, 0, 0, 9, 1, rate as u8])?;
        std::thread::sleep(Duration::from_millis(80));
        if self.read_poll()? == rate {
            Ok(())
        } else {
            Err(VERIFY)
        }
    }
    /// The deadband of every key, in hundredths of a millimetre.
    fn read_deadband(&self) -> Result<Vec<(u8, u16, u16)>> {
        self.send(&[38, 0])?;
        let mut pages: [Option<Report>; 5] = [None; 5];
        let end = Instant::now() + Duration::from_secs(2);
        while pages.iter().any(Option::is_none) && Instant::now() < end {
            let mut frame = [0; 64];
            match self.dev.read_timeout(&mut frame, 200) {
                Ok(64) => {
                    let p = &frame[1..];
                    if frame[0] == 1 && p[0] == 38 && p[1] == 1 && p[4] <= 58 {
                        let page = (usize::from(p[2]) << 8) | usize::from(p[3]);
                        if page < pages.len() && pages[page].is_none() {
                            pages[page] = Some(p.try_into().unwrap());
                        }
                    }
                }
                Ok(_) => {}
                Err(_) => return Err(BUSY),
            }
        }
        let mut out = Vec::new();
        for (page, p) in pages.into_iter().enumerate() {
            let Some(p) = p else { continue };
            let len = usize::from(p[4]).min(58);
            let data = &p[5..5 + len];
            for s in 0..len / 2 {
                let slot = page * 29 + s;
                if slot < 132 {
                    out.push((slot as u8, u16::from(data[s * 2]), u16::from(data[s * 2 + 1])));
                }
            }
        }
        if out.is_empty() {
            return Err(UNKNOWN);
        }
        Ok(out)
    }
    /// The same deadband for every key of the keyboard.
    fn write_deadband(&self, top: u16, bottom: u16) -> Result<()> {
        let (top, bottom) = (top.min(100) as u8, bottom.min(100) as u8);
        let mut all = [0u8; 264];
        for &(slot, ..) in keys() {
            let at = slot as usize * 2;
            all[at] = top;
            all[at + 1] = bottom;
        }
        let page = 58usize;
        let pages = all.len().div_ceil(page);
        let shown = all.len() % page;
        for f in 0..pages {
            let last = f + 1 == pages;
            let len = if shown > 0 && last { shown } else { page };
            let mut p = [0u8; 63];
            p[0] = 38;
            p[1] = 1;
            p[2] = (f >> 8) as u8;
            p[3] = f as u8;
            p[4] = len as u8;
            p[5..5 + len].copy_from_slice(&all[f * page..f * page + len]);
            self.send(&p)?;
            std::thread::sleep(Duration::from_millis(8));
        }
        std::thread::sleep(Duration::from_millis(100));
        let back = self.read_deadband()?;
        if keys().all(|(k, ..)| back.iter().any(|(s, t, b)| *s == *k && *t == u16::from(top) && *b == u16::from(bottom))) {
            Ok(())
        } else {
            Err(VERIFY)
        }
    }
    /// The feature report of the keyboard, 18 bytes.
    fn device_info(&self) -> Result<[u8; 18]> {
        self.send(&[1])?;
        for _ in 0..12 {
            let mut frame = [0; 64];
            if self.dev.read_timeout(&mut frame, 350).map_err(|_| BUSY)? != 64 {
                return Err(UNKNOWN);
            }
            let p = &frame[1..];
            if frame[0] == 1 && p[0] == 1 {
                return Ok(p[5..23].try_into().unwrap());
            }
        }
        Err(UNKNOWN)
    }
    fn write_win_lock(&self, lock: WinLock) -> Result<()> {
        let mut p = [0u8; 63];
        p[0] = 20;
        p[4] = 1;
        p[12] = u8::from(lock.win);
        p[13] = u8::from(lock.shift_tab);
        p[14] = u8::from(lock.alt_tab);
        p[15] = u8::from(lock.alt_f4);
        p[18] = u8::from(lock.six);
        self.send(&p)?;
        std::thread::sleep(Duration::from_millis(100));
        let back = WinLock::from_info(&self.device_info()?);
        if back.mask() == lock.mask() && back.six == lock.six {
            Ok(())
        } else {
            Err(VERIFY)
        }
    }
}

/// The keys as the keyboard counts them, one bit for each.
fn raw(mode: u8, values: [u8; 8], keys: &[u8]) -> Report {
    let mut p = [0; 63];
    p[0] = 33;
    p[4] = 24;
    p[5] = mode;
    for k in keys {
        p[6 + (k % 22) as usize] |= 1 << (k / 22);
    }
    p[28..36].copy_from_slice(&values);
    p
}

/// The trigger bytes for one or more keys. Mode 0 is normal, 12 is single Rapid Trigger and 13 is
/// dual Rapid Trigger, which is the only one with a reset distance of its own.
fn trigger(mode: i32, travel: i32, reset: i32, keys: &[u8]) -> Result<Report> {
    if !(1..=33).contains(&travel) {
        return Err(UNKNOWN);
    }
    let step = match mode {
        0 | 12 => 0,
        13 if (1..=15).contains(&reset) => reset as u8 * 10,
        13 => return Err(UNKNOWN),
        _ => return Err(UNKNOWN),
    };
    let [lo, hi] = (travel as u16 * 10).to_le_bytes();
    Ok(raw(mode as u8, [lo, lo, step, step, hi, hi, 0, 0], keys))
}

/// The keyboard says how far its keys are pressed as long as this lives. They type all the while.
pub(super) struct Live(Board);
impl Live {
    pub fn open() -> Result<Self> {
        let all: Vec<u8> = keys().map(|k| k.0).collect();
        let live = Live(Board::open()?);
        live.0.send(&raw(2, [0; 8], &all))?;
        Ok(live)
    }
    /// The next key that moved and how far it is down, in hundredths of a millimetre.
    pub fn read(&self, wait: i32) -> Result<Option<(u8, u16)>> {
        loop {
            let mut frame = [0; 64];
            match self.0.dev.read_timeout(&mut frame, wait) {
                Ok(0) => return Ok(None),
                Ok(_) => {
                    if let Some(k) = moved(&frame) {
                        return Ok(Some(k));
                    }
                }
                Err(_) => return Err(BUSY),
            }
        }
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.0.send(&[33, 0, 0, 0, 24, 3]);
    }
}
fn moved(frame: &[u8; 64]) -> Option<(u8, u16)> {
    let p = &frame[1..];
    (frame[0] == 1 && p[0] == 33 && p[5] == 1 && p[6] < 6 && p[7] < 22).then(|| (p[6] * 22 + p[7], u16::from_le_bytes([p[8], p[9]])))
}

/// Set the keyboard for a game. `before` tells how it was, as soon as something is changed.
/// 1: no SOCD, 2: no Rapid Trigger either, 3: Rapid Trigger for the given keys.
pub(super) fn game(plan: u8, (travel, reset): (u8, u8), rapid: &[u8], before: &mut Option<KeysBefore>) -> Result<bool> {
    let h = Board::open()?;
    let mut sets: Vec<(u8, [u8; 8], Vec<u8>)> = vec![];
    if plan > 1 {
        config(&h)?;
        for (k, ..) in keys() {
            let q = h.key(*k)?;
            // A key with a function of its own, set in Studio, keeps that.
            let on = matches!(q[6], 12 | 13);
            if !(on || q[6] == 0 && plan == 3 && rapid.contains(k)) {
                continue;
            }
            let values: [u8; 8] = q[7..15].try_into().unwrap();
            match sets.iter_mut().find(|s| (s.0, s.1) == (q[6], values)) {
                Some(s) => s.2.push(*k),
                None => sets.push((q[6], values, vec![*k])),
            }
        }
    }
    let was = KeysBefore { socd: h.power()?, sets };
    let changed = was.socd || !was.sets.is_empty();
    *before = Some(was.clone());
    h.set_power(false)?;
    for (_, v, keys) in &was.sets {
        let (fast, plain): (Vec<u8>, Vec<u8>) = keys.iter().partition(|k| plan == 3 && rapid.contains(k));
        if !plain.is_empty() {
            h.set_keys(0, [v[0], v[0], 0, 0, v[4], v[4], 0, 0], &plain)?;
        }
        if !fast.is_empty() {
            let p = trigger(13, travel.into(), reset.into(), &fast)?;
            h.set_keys(p[5], p[28..36].try_into().unwrap(), &fast)?;
        }
    }
    Ok(changed)
}

/// Put back what `game` has changed.
pub(super) fn restore(before: &KeysBefore) -> Result<()> {
    if !before.socd && before.sets.is_empty() {
        return Ok(());
    }
    let h = Board::open()?;
    for (mode, values, keys) in &before.sets {
        // Read from a file, so nothing else gets through to the keyboard.
        if !matches!(mode, 0 | 12 | 13) || keys.iter().any(|k| !self::keys().any(|x| x.0 == *k)) {
            return Err(UNKNOWN);
        }
        h.set_keys(*mode, *values, keys)?;
    }
    if before.socd { h.set_power(true) } else { Ok(()) }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Settings {
    /// For lights: the index in `LIGHTING`, or `LIGHT_OFF`. For triggers: 0 normal, 1 single, 2 dual Rapid Trigger.
    pub mode: i32,
    pub level: i32,
    pub speed: i32,
    pub rgb: [u8; 3],
    pub bg: [u8; 3],
    pub direction: i32,
    /// All colours instead of one.
    pub rainbow: bool,
    // Triggers
    pub travel: i32,
    pub reset: i32,
    /// The keys with Rapid Trigger.
    pub rapid: Vec<u8>,
    /// Where each key acts, in hundredths of a millimetre.
    pub acts: Vec<(u8, u16)>,
    // Opposite keys
    pub socd: bool,
    pub rules: Vec<Rule>,
    // Device
    pub firmware: String,
    pub poll: i32,
    /// Top and bottom deadband of every key, in hundredths of a millimetre.
    pub deadband: Vec<(u8, u16, u16)>,
    /// 0 keyboard, 1 Xbox controller, 2 classic controller.
    pub pad: i32,
    pub win: WinLock,
    /// The Fn + Win game lock switch is on.
    pub locked: bool,
    pub calibrated: bool,
    pub status: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: 0,
            level: 75,
            speed: 50,
            rgb: [82, 218, 218],
            bg: [5, 5, 5],
            direction: 0,
            rainbow: false,
            travel: 15,
            reset: 5,
            rapid: vec![],
            acts: vec![],
            socd: false,
            rules: vec![],
            firmware: String::new(),
            poll: 4,
            deadband: vec![],
            pad: 0,
            win: WinLock::default(),
            locked: false,
            calibrated: true,
            status: String::new(),
        }
    }
}
impl Settings {
    /// Keep what was just applied.
    pub fn applied(&mut self, op: &str, a: i32, b: i32, c: i32, rgb: [u8; 3]) {
        match op {
            "light" => (self.mode, self.level, self.rainbow, self.rgb) = (a, b, c == 1, rgb),
            "keys" => (self.mode, self.travel, self.reset) = (a, b, c),
            _ => {}
        }
    }
}
fn config(h: &Board) -> Result<()> {
    let cfg = h.read(&[33, 0, 0, 0, 24, 4], 0)?;
    if (cfg[6], cfg[7], cfg[9]) != (84, 1, 1) {
        return Err(UNKNOWN);
    }
    Ok(())
}
fn rules_of(pages: &[u8; 80]) -> Vec<Rule> {
    pages
        .chunks_exact(4)
        .enumerate()
        .filter_map(|(i, r)| match r {
            [1, mode, k1, k2] if *mode <= 3 && *k1 != 0 && *k2 != 0 => Some(Rule { slot: i as u8, mode: *mode, key1: *k1, key2: *k2 }),
            _ => None,
        })
        .collect()
}
fn light_from(p: &Report) -> Settings {
    let mut s = Settings::default();
    if p[16] != 0 {
        s.mode = LIGHT_OFF;
        s.status = "Lights are off.".into();
    } else {
        s.mode = LIGHTING.iter().position(|e| e.1 == i32::from(p[5])).map_or(-1, |i| i as i32);
        s.status = if s.mode < 0 { "Custom effect. Choose an effect to replace it." } else { "Read from the keyboard." }.into();
    }
    s.level = i32::from(p[6].min(4)) * 25;
    s.speed = i32::from(p[7].min(4)) * 25;
    s.rgb.copy_from_slice(&p[8..11]);
    s.bg.copy_from_slice(&p[11..14]);
    s.direction = if p[14] < 6 { i32::from(p[14]) } else { 0 };
    s.rainbow = p[15] == 1;
    // Wave can report a black foreground while the firmware generates its own colors.
    if s.rainbow && s.rgb == [0; 3] {
        s.rgb = [82, 218, 218];
    }
    s
}
pub(super) fn inspect(view: View) -> Result<Settings> {
    let h = Board::open()?;
    let mut s = Settings::default();
    s.firmware = h.firmware.clone();
    s.pad = h.pad;
    match view {
        View::Light => {
            let p = h.read(&[7, 1], 0)?;
            Ok(light_from(&p))
        }
        View::Triggers => {
            config(&h)?;
            let w = h.key(WASD[0])?;
            let pages = h.pairs()?;
            s.socd = h.power()?;
            s.rules = rules_of(&pages);
            let travel = u16::from_le_bytes([w[7], w[11]]);
            s.travel = ((travel as i32 + 5) / 10).clamp(1, 33);
            s.mode = match w[6] {
                0 => 0,
                12 => 1,
                _ => 2,
            };
            s.reset = if s.mode == 2 { ((u16::from_le_bytes([w[9], w[13]]) as i32 + 5) / 10).clamp(1, 15) } else { 5 };
            for (k, ..) in keys() {
                let q = h.key(*k)?;
                if matches!(q[6], 12 | 13) {
                    s.rapid.push(*k);
                }
                s.acts.push((*k, u16::from_le_bytes([q[7], q[11]])));
            }
            let name = match s.mode { 0 => "Normal", 1 => "Single RT", _ => "Dual RT" };
            s.status = format!("{name}: {:.2} mm on {} of {} keys.", travel as f32 / 100., s.rapid.len(), keys().count());
            Ok(s)
        }
        View::Device => {
            config(&h)?;
            s.poll = h.read_poll()?;
            s.deadband = h.read_deadband()?;
            let info = h.device_info()?;
            s.locked = info[0] == 1;
            s.calibrated = info[14] == 1;
            s.win = WinLock::from_info(&info);
            s.pad = h.pad;
            s.status = "Read from the keyboard.".into();
            Ok(s)
        }
    }
}

pub(crate) struct LightChange {
    pub mode: i32,
    pub level: i32,
    pub speed: i32,
    pub rainbow: bool,
    /// None leaves the foreground colour as it is.
    pub rgb: Option<[u8; 3]>,
    /// None leaves the background colour as it is.
    pub bg: Option<[u8; 3]>,
    /// None leaves the direction as it is.
    pub direction: Option<i32>,
}

pub(super) fn light(c: &LightChange) -> Result<String> {
    let h = Board::open()?;
    let mut p = h.read(&[7, 1], 0)?;
    p[..5].copy_from_slice(&[7, 0, 0, 0, 14]);
    let off = c.mode == LIGHT_OFF;
    p[16] = u8::from(off);
    if !off {
        let fw = LIGHTING.get(c.mode as usize).map(|e| e.1).ok_or("Select a lighting effect first.")?;
        p[5] = fw as u8;
        p[6] = step(c.level);
        p[7] = step(c.speed);
        if let Some(rgb) = c.rgb {
            p[8..11].copy_from_slice(&rgb);
        }
        if let Some(bg) = c.bg {
            p[11..14].copy_from_slice(&bg);
        }
        if let Some(d) = c.direction {
            p[14] = d.clamp(0, 5) as u8;
        } else if p[14] >= 6 {
            p[14] = 0;
        }
        p[15] = u8::from(c.rainbow && fw != 0);
    }
    h.send(&p)?;
    // A write acknowledgement may arrive before the new lighting state.
    for wait in [55, 110, 200] {
        std::thread::sleep(Duration::from_millis(wait));
        if let Ok(q) = h.read(&[7, 1], 0) {
            if q[16] == p[16]
                && (off
                    || (q[5..8] == p[5..8]
                        && q[15] == p[15]
                        && q[11..14] == p[11..14]
                        && q[14] == p[14]
                        && (c.rainbow || c.rgb.is_none_or(|rgb| q[8..11] == rgb))))
            {
                return Ok("Confirmed by the keyboard.".into());
            }
        }
    }
    Err(VERIFY)
}
/// Only the switch for the lights. Everything else stays stored as it is. False: it was so already.
pub(super) fn dark(on: bool) -> Result<bool> {
    let h = Board::open()?;
    let mut p = h.read(&[7, 1], 0)?;
    if (p[16] != 0) == on {
        return Ok(false);
    }
    p[..5].copy_from_slice(&[7, 0, 0, 0, 14]);
    p[16] = u8::from(on);
    h.send(&p)?;
    for wait in [55, 110, 200] {
        std::thread::sleep(Duration::from_millis(wait));
        if h.read(&[7, 1], 0).is_ok_and(|q| q[16] == p[16]) {
            return Ok(true);
        }
    }
    Err(VERIFY)
}
fn step(percent: i32) -> u8 {
    ((percent.clamp(0, 100) + 12) / 25) as u8
}
/// Returns what to tell, and the keys that were set.
pub(super) fn run(op: &str, a: i32, b: i32, c: i32, wanted: &[u8]) -> Result<(String, Vec<u8>)> {
    // Everything at once, for the device page.
    let all: Vec<u8>;
    let (op, wanted) = if op == "reset-all" {
        all = keys().map(|k| k.0).collect();
        ("reset", &all[..])
    } else {
        (op, wanted)
    };
    if matches!(op, "keys" | "reset") && wanted.is_empty() {
        return Err("Choose at least one key first.");
    }
    let h = Board::open()?;
    match op {
        "keys" | "reset" => {
            let (mode, travel, reset) = if op == "reset" {
                (2, 15, 5)
            } else {
                (a.clamp(0, 2), b, c)
            };
            let protocol = [0, 12, 13][mode as usize];
            config(&h)?;
            // A key with a function of its own, set in Studio, keeps that.
            let mut keys = vec![];
            for key in wanted {
                if matches!(h.key(*key)?[6], 0 | 12 | 13) {
                    keys.push(*key);
                }
            }
            if keys.is_empty() {
                return Err("These keys have functions of their own. Use Studio.");
            }
            let p = trigger(protocol, travel, reset, &keys)?;
            h.send(&p)?;
            for key in &keys {
                let q = h.key(*key)?;
                if q[6] != p[5]
                    || q[7] != p[28]
                    || q[11] != p[32]
                    || (protocol == 13 && q[9..11] != p[30..32])
                {
                    return Err(VERIFY);
                }
            }
            let left = wanted.len() - keys.len();
            let rest = if left > 0 { format!(" {left} with functions of their own were left alone.") } else { String::new() };
            return Ok((format!("Confirmed by the keyboard for {} keys.{rest}", keys.len()), keys));
        }
        "poll" => {
            h.write_poll(a)?;
            return Ok(("The keyboard now reports at this rate.".into(), vec![]));
        }
        "deadband" => {
            h.write_deadband(a.clamp(0, 100) as u16, b.clamp(0, 100) as u16)?;
            return Ok(("Deadband saved in the keyboard.".into(), vec![]));
        }
        "deadband-reset" => {
            h.write_deadband(0, 0)?;
            return Ok(("Deadband reset.".into(), vec![]));
        }
        "win" => {
            let lock = WinLock { win: a & 1 != 0, shift_tab: a & 2 != 0, alt_tab: a & 4 != 0, alt_f4: a & 8 != 0, six: b != 0 };
            h.write_win_lock(lock)?;
            return Ok(("Game lock saved in the keyboard.".into(), vec![]));
        }
        "socd-power" => {
            h.set_power(a != 0)?;
            return Ok(("SOCD saved in the keyboard.".into(), vec![]));
        }
        "socd-put" => {
            let mode = b.clamp(0, 3) as u8;
            let (k1, k2) = (c.clamp(0, 255) as u8, (c >> 8).clamp(0, 255) as u8);
            if k1 == k2 || slot_of_hid(k1).is_none() || slot_of_hid(k2).is_none() {
                return Err("Choose two different keys for this rule.");
            }
            let mut pages = h.pairs()?;
            let slot = if (0..SOCD_SLOTS as i32).contains(&a) {
                a as usize
            } else {
                pages.chunks_exact(4).position(|r| r == [0; 4]).ok_or("All twenty SOCD slots are in use.")?
            };
            h.write_rule(&mut pages, slot, [1, mode, k1, k2])?;
            if !h.power()? {
                h.set_power(true)?;
            }
            return Ok(("SOCD saved in the keyboard.".into(), vec![]));
        }
        "socd-remove" => {
            if !(0..SOCD_SLOTS as i32).contains(&a) {
                return Err(UNKNOWN);
            }
            let mut pages = h.pairs()?;
            h.write_rule(&mut pages, a as usize, [0; 4])?;
            return Ok(("SOCD rule removed.".into(), vec![]));
        }
        _ => Err(UNKNOWN),
    }
}
/// Read the SOCD state without reading the whole trigger page.
pub(super) fn socd() -> Result<(bool, Vec<Rule>)> {
    let h = Board::open()?;
    let pages = h.pairs()?;
    Ok((h.power()?, rules_of(&pages)))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lighting_steps_cover_the_entire_range() {
        assert_eq!([0, 25, 50, 75, 100].map(step), [0, 1, 2, 3, 4]);
    }
    #[test]
    fn every_key_has_one_place() {
        let all: std::collections::BTreeSet<u8> = keys().map(|k| k.0).collect();
        assert_eq!((all.len(), keys().count()), (60, 60));
        for r in ROWS {
            assert_eq!(r.iter().map(|k| k.2).sum::<f32>(), 15.);
        }
        for (k, name) in WASD.iter().zip(["W", "A", "S", "D"]) {
            assert!(keys().any(|x| x.0 == *k && x.1 == name));
        }
        let list: Vec<u8> = all.iter().copied().collect();
        let p = trigger(13, 10, 2, &list).unwrap();
        let bits: Vec<u8> = (0..132u8).filter(|k| p[6 + (k % 22) as usize] & (1 << (k / 22)) != 0).collect();
        assert_eq!(bits, list);
        assert!(run("keys", 1, 10, 2, &[]).is_err());
    }
    #[test]
    fn every_key_has_a_hid_usage() {
        assert_eq!(HID.len(), keys().count());
        assert_eq!((hid_of(68), hid_of(70), slot_of_hid(4), slot_of_hid(7)), (Some(4), Some(7), Some(68), Some(70)));
        assert_eq!((hid_of(0), slot_of_hid(0)), (None, None));
        let mut seen: Vec<u8> = HID.iter().map(|(_, h)| *h).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), HID.len());
        assert_eq!(hid_name(4), "A");
        assert_eq!(hid_name(29), "Z");
    }
    #[test]
    fn lighting_modes_are_known() {
        let values: Vec<i32> = LIGHTING.iter().map(|e| e.1).collect();
        for want in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 15, 16, 100] {
            assert!(values.contains(&want), "firmware value {want}");
        }
        let mut p = [0u8; 63];
        p[4] = 12;
        p[5] = 9;
        p[6] = 2;
        p[7] = 1;
        p[8..11].copy_from_slice(&[1, 2, 3]);
        p[11..14].copy_from_slice(&[4, 5, 6]);
        p[14] = 3;
        p[15] = 1;
        let s = light_from(&p);
        assert_eq!((s.mode, s.level, s.speed, s.rgb, s.bg, s.direction, s.rainbow), (3, 50, 25, [1, 2, 3], [4, 5, 6], 3, true));
        assert_eq!(light_from(&{ let mut q = p; q[16] = 1; q }).mode, LIGHT_OFF);
    }
    #[test]
    fn trigger_modes_are_written_as_the_keyboard_expects() {
        let p = trigger(13, 15, 5, &WASD).unwrap();
        assert_eq!(p[5], 13);
        assert_eq!(&p[28..36], &[150, 150, 50, 50, 0, 0, 0, 0]);
        let single = trigger(12, 15, 5, &WASD).unwrap();
        assert_eq!(single[5], 12);
        assert_eq!(&single[28..36], &[150, 150, 0, 0, 0, 0, 0, 0]);
        let normal = trigger(0, 22, 8, &WASD).unwrap();
        assert_eq!(normal[5], 0);
        assert_eq!(&normal[28..36], &[220, 220, 0, 0, 0, 0, 0, 0]);
        assert!(trigger(13, 15, 0, &WASD).is_err());
        assert!(trigger(7, 15, 5, &WASD).is_err());
        assert!(trigger(13, 40, 1, &WASD).is_err());
    }
    #[test]
    fn socd_rules_are_read_and_written() {
        let mut pages = [0u8; 80];
        assert!(rules_of(&pages).is_empty());
        pages[..4].copy_from_slice(&[1, 0, 4, 7]);
        pages[76..].copy_from_slice(&[1, 3, 82, 81]);
        assert_eq!(rules_of(&pages), vec![Rule { slot: 0, mode: 0, key1: 4, key2: 7 }, Rule { slot: 19, mode: 3, key1: 82, key2: 81 }]);
        let rules = rules_of(&pages);
        assert_eq!((rules[0].key1, rules[0].key2), (4, 7));
    }
    #[test]
    fn a_moving_key_is_understood() {
        let mut f = [0; 64];
        f[..12].copy_from_slice(&[1, 33, 0, 0, 0, 5, 1, 2, 2, 0x2c, 1, 0]);
        assert_eq!(moved(&f), Some((46, 300)));
        f[8] = 22;
        assert_eq!(moved(&f), None);
        f[1] = 7;
        assert_eq!(moved(&f), None);
    }
    #[test]
    fn a_file_cannot_set_other_keys() {
        let bad = |mode, key| KeysBefore { socd: false, sets: vec![(mode, [0; 8], vec![key])] };
        assert!(restore(&KeysBefore::default()).is_ok());
        assert!(restore(&bad(13, 131)).is_err() && restore(&bad(7, 46)).is_err());
    }
    #[test]
    fn game_lock_bits_cover_the_response() {
        let mut r = [0u8; 18];
        r[15] = 1 | 2 | 4 | 8;
        r[17] = 1;
        let lock = WinLock::from_info(&r);
        assert_eq!(lock, WinLock { win: true, shift_tab: true, alt_tab: true, alt_f4: true, six: true });
        assert_eq!(lock.mask(), 15);
        r[15] = 8;
        let lock = WinLock::from_info(&r);
        assert_eq!((lock.win, lock.shift_tab, lock.alt_tab, lock.alt_f4), (false, false, true, false));
        assert_eq!(lock.mask(), 4);
    }
    /// Reads only. Needs the keyboard: cargo test -- --ignored every_key_answers
    #[test]
    #[ignore]
    fn every_key_answers() {
        let s = inspect(View::Triggers).unwrap();
        println!("{} {:?} {:?}", s.status, s.rapid, s.rules);
        let l = inspect(View::Light).unwrap();
        println!("{} mode {} level {} direction {} rainbow {} {:?} {:?}", l.status, l.mode, l.level, l.direction, l.rainbow, l.rgb, l.bg);
        let d = inspect(View::Device).unwrap();
        println!("firmware {} poll {} locked {} calibrated {} win {:?} deadband {}", d.firmware, d.poll, d.locked, d.calibrated, d.win, d.deadband.len());
    }
    #[test]
    fn only_wasd() {
        let p = trigger(13, 30, 3, &WASD).unwrap();
        assert_eq!(&p[6..11], &[0, 0, 12, 8, 8]);
        assert_eq!(&p[11..28], &[0; 17]);
        assert_eq!(&p[28..36], &[44, 44, 30, 30, 1, 1, 0, 0]);
        assert!(trigger(13, 40, 1, &WASD).is_err());
    }
}
