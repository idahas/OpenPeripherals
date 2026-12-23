//! QK61HE-AL only. Report offsets below exclude HID report ID 1.
//! Firmware layout and command formats follow https://he.qwertykey.eu/.
use hidapi::{HidApi, HidDevice};
use openperipherals::model::KeysBefore;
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
const BUSY: &str = "Keyboard unavailable. Close Studio and check the USB connection.";
const UNKNOWN: &str = "Unexpected keyboard response. Check your settings in Studio.";
const VERIFY: &str = "Could not confirm all changes. Check the keyboard in Studio.";
pub(super) struct Board(HidDevice);

impl Board {
    pub(super) fn open() -> Result<Self> {
        let api = HidApi::new().map_err(|_| BUSY)?;
        let mut targets = api.device_list().filter(|d| {
            d.vendor_id() == 0x2e3c
                && d.product_id() == 0xc368
                && d.usage_page() == 0xff1b
                && d.usage() == 0x91
                && d.product_string() == Some("QK61HE-AL")
        });
        let d = targets.next().ok_or(BUSY)?;
        if targets.next().is_some() {
            return Err("Connect only one QK61HE-AL.");
        }
        let board = Self(d.open_device(&api).map_err(|_| BUSY)?);
        let id = board.read(&[13], 0)?;
        if !id[5..]
            .split(|&x| x == b',')
            .any(|s| s == b"QK61USQMJDLHEARGB")
        {
            return Err(UNKNOWN);
        }
        Ok(board)
    }
    /// Whatever the keyboard says next.
    #[allow(dead_code)]
    pub(super) fn event(&self, wait: i32) -> Result<Option<Report>> {
        let mut frame = [0; 64];
        match self.0.read_timeout(&mut frame, wait) {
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
        let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while all.iter().any(Option::is_none) {
            if std::time::Instant::now() > end {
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
        if self.0.write(&frame).map_err(|_| BUSY)? != 64 {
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
            if self.0.read_timeout(&mut frame, 350).map_err(|_| BUSY)? != 64 {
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
            std::thread::sleep(std::time::Duration::from_millis(wait));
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
    fn apply_pair(&self, choice: i32) -> Result<()> {
        let mut pages = self.pairs()?;
        let power = self.power()?;
        if let Some(i) = edit(&mut pages, choice, power)? {
            let mut p = [36, 0, 0, i as u8, 40].to_vec();
            p.extend_from_slice(&pages[i * 40..i * 40 + 40]);
            self.send(&p)?;
            if self.pairs()? != pages {
                return Err(VERIFY);
            }
        }
        if choice != 0 && !power {
            self.send(&[36, 3, 0, 0, 1, 1])?;
        }
        if choice != 0 && !self.power()? {
            return Err(VERIFY);
        }
        Ok(())
    }
}
fn edit(pages: &mut [u8; 80], choice: i32, power: bool) -> Result<Option<usize>> {
    let mut target = None;
    let mut empty = None;
    for (i, row) in pages.chunks_exact(4).enumerate() {
        match row {
            [0, 0, 0, 0] => {
                empty.get_or_insert(i);
            }
            [1, _, 4, 7] | [1, _, 7, 4] if target.is_none() => target = Some(i),
            [1, _, 4 | 7, _] | [1, _, _, 4 | 7] => {
                return Err("A or D belongs to another rule. Edit it in Studio.");
            }
            [1, _, _, _] if power || choice == 0 => (),
            _ => return Err("Other rules may be affected. Use Studio for this layout."),
        }
    }
    if choice == 0 && target.is_none() {
        return Ok(None);
    }
    let i = target.or(empty).ok_or("No empty SOCD slot.")?;
    let mode = *[0, 0, 3, 1, 2].get(choice as usize).ok_or(UNKNOWN)?;
    let rule = if choice == 0 { [0; 4] } else { [1, mode, 4, 7] };
    pages[i * 4..i * 4 + 4].copy_from_slice(&rule);
    Ok(Some(i / 10))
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
fn trigger(rapid: bool, travel: i32, reset: i32, keys: &[u8]) -> Result<Report> {
    if !(1..=33).contains(&travel) || !(1..=15).contains(&reset) {
        return Err(UNKNOWN);
    }
    let [lo, hi] = (travel as u16 * 10).to_le_bytes();
    let step = if rapid { reset as u8 * 10 } else { 0 };
    Ok(raw(if rapid { 13 } else { 0 }, [lo, lo, step, step, hi, hi, 0, 0], keys))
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
            match self.0.0.read_timeout(&mut frame, wait) {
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
            let p = trigger(true, travel.into(), reset.into(), &fast)?;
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
    pub mode: i32,
    pub level: i32,
    pub travel: i32,
    pub reset: i32,
    pub pair: i32,
    pub rgb: [u8; 3],
    /// All colours instead of one.
    pub rainbow: bool,
    pub speed: i32,
    /// The keys with Rapid Trigger.
    pub rapid: Vec<u8>,
    /// Where each key acts, in hundredths of a millimetre.
    pub acts: Vec<(u8, u16)>,
    pub status: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: 0,
            level: 75,
            travel: 17,
            reset: 3,
            pair: 0,
            rgb: [82, 218, 218],
            rainbow: false,
            speed: 50,
            rapid: vec![],
            acts: vec![],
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
            "pair" => self.pair = a,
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
pub(super) fn inspect(performance: bool) -> Result<Settings> {
    let h = Board::open()?;
    let mut s = Settings::default();
    if !performance {
        let p = h.read(&[7, 1], 0)?;
        s.mode = match p[5] {
            0 => 0,
            1 => 1,
            2 => 2,
            8 => 3,
            10 => 5,
            _ => -1,
        };
        s.level = i32::from(p[6].min(4)) * 25;
        s.speed = i32::from(p[7].min(4)) * 25;
        s.rgb.copy_from_slice(&p[8..11]);
        s.rainbow = p[15] == 1;
        // Wave can report a black foreground while the firmware generates its own colors.
        if s.rainbow && s.rgb == [0; 3] {
            s.rgb = [82, 218, 218];
        }
        if p[16] != 0 {
            s.mode = 4;
        }
        s.status = if p[16] != 0 {
            "Lights are off."
        } else if s.mode < 0 {
            "Custom effect. Choose an effect to replace it."
        } else {
            "Read from the keyboard."
        }
        .into();
        return Ok(s);
    }
    config(&h)?;
    let w = h.key(WASD[0])?;
    let pages = h.pairs()?;
    if h.power()? {
        s.pair = pages
            .chunks_exact(4)
            .find_map(|p| match p {
                [1, 0, 4, 7] | [1, 0, 7, 4] => Some(1),
                [1, 3, 4, 7] | [1, 3, 7, 4] => Some(2),
                [1, 1, 4, 7] | [1, 2, 7, 4] => Some(3),
                [1, 2, 4, 7] | [1, 1, 7, 4] => Some(4),
                _ => None,
            })
            .unwrap_or(0);
    }
    let travel = u16::from_le_bytes([w[7], w[11]]);
    s.travel = ((travel as i32 + 5) / 10).clamp(1, 33);
    s.mode = i32::from(matches!(w[6], 12 | 13));
    if s.mode == 1 {
        s.reset = ((u16::from_le_bytes([w[9], w[13]]) as i32 + 5) / 10).clamp(1, 15);
    }
    for (k, ..) in keys() {
        let q = h.key(*k)?;
        if matches!(q[6], 12 | 13) {
            s.rapid.push(*k);
        }
        s.acts.push((*k, u16::from_le_bytes([q[7], q[11]])));
    }
    s.status = format!("Rapid Trigger is on for {} of {} keys. W acts at {:.2} mm.", s.rapid.len(), keys().count(), travel as f32 / 100.);
    Ok(s)
}
pub(super) fn light(
    mode: i32,
    level: i32,
    speed: i32,
    rainbow: bool,
    rgb: [u8; 3],
) -> Result<String> {
    let h = Board::open()?;
    let mut p = h.read(&[7, 1], 0)?;
    p[..5].copy_from_slice(&[7, 0, 0, 0, 14]);
    p[16] = u8::from(mode == 4);
    if mode != 4 {
        p[5] = *[0, 1, 2, 8, 0, 10]
            .get(mode as usize)
            .ok_or("Select a lighting effect first.")?;
        p[6] = step(level);
        p[7] = step(speed);
        p[8..11].copy_from_slice(&rgb);
        if p[14] >= 6 {
            p[14] = 0;
        }
        p[15] = u8::from(rainbow && mode != 0);
    }
    h.send(&p)?;
    // A write acknowledgement may arrive before the new lighting state.
    for wait in [55, 110, 200] {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        if let Ok(q) = h.read(&[7, 1], 0) {
            if q[16] == p[16]
                && (mode == 4
                    || (q[5..8] == p[5..8] && q[15] == p[15] && (rainbow || q[8..11] == p[8..11])))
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
        std::thread::sleep(std::time::Duration::from_millis(wait));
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
    if op == "keys" && wanted.is_empty() {
        return Err("Choose at least one key first.");
    }
    let h = Board::open()?;
    match op {
        "keys" => {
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
            let p = trigger(a == 1, b, c, &keys)?;
            h.send(&p)?;
            for key in &keys {
                let q = h.key(*key)?;
                if q[6] != p[5]
                    || q[7] != p[28]
                    || q[11] != p[32]
                    || (a == 1 && q[9..11] != p[30..32])
                {
                    return Err(VERIFY);
                }
            }
            let left = wanted.len() - keys.len();
            let rest = if left > 0 { format!(" {left} with functions of their own were left alone.") } else { String::new() };
            return Ok((format!("Confirmed by the keyboard for {} keys.{rest}", keys.len()), keys));
        }
        "pair" => h.apply_pair(a)?,
        _ => return Err(UNKNOWN),
    }
    Ok(("Confirmed by the keyboard.".into(), vec![]))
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
        let p = trigger(true, 10, 2, &list).unwrap();
        let bits: Vec<u8> = (0..132u8).filter(|k| p[6 + (k % 22) as usize] & (1 << (k / 22)) != 0).collect();
        assert_eq!(bits, list);
        assert!(run("keys", 1, 10, 2, &[]).is_err());
    }
    /// Reads only. Needs the keyboard: cargo test -- --ignored every_key_answers
    #[test]
    #[ignore]
    fn every_key_answers() {
        let s = inspect(true).unwrap();
        println!("{} {:?}", s.status, s.rapid);
        let l = inspect(false).unwrap();
        println!("{} mode {} level {} rainbow {} {:?}", l.status, l.mode, l.level, l.rainbow, l.rgb);
        let h = Board::open().unwrap();
        for (k, name, _) in keys() {
            let p = h.key(*k).unwrap();
            println!("{name} {k}: mode {} travel {}", p[6], u16::from_le_bytes([p[7], p[11]]));
        }
    }
    #[test]
    fn only_wasd() {
        let p = trigger(true, 30, 3, &WASD).unwrap();
        assert_eq!(&p[6..11], &[0, 0, 12, 8, 8]);
        assert_eq!(&p[11..28], &[0; 17]);
        assert_eq!(&p[28..36], &[44, 44, 30, 30, 1, 1, 0, 0]);
        assert!(trigger(false, 40, 1, &WASD).is_err());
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
    fn keep_other_rules() {
        let mut p = [0; 80];
        p[..4].copy_from_slice(&[1, 0, 8, 9]);
        p[76..].copy_from_slice(&[1, 0, 7, 4]);
        assert!(edit(&mut p, 1, false).is_err());
        assert_eq!(edit(&mut p, 2, true), Ok(Some(1)));
        assert_eq!(&p[76..], &[1, 3, 4, 7]);
        edit(&mut p, 0, true).unwrap();
        assert_eq!(&p[..4], &[1, 0, 8, 9]);
        assert_eq!(&p[4..], &[0; 76]);
    }
    #[test]
    fn reject_overlap() {
        let mut p = [0; 80];
        p[..4].copy_from_slice(&[1, 0, 4, 9]);
        assert!(edit(&mut p, 1, true).is_err());
    }
}
