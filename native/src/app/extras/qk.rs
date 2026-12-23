//! QK61HE-AL only. Report offsets below exclude HID report ID 1.
//! Firmware layout and command formats follow https://he.qwertykey.eu/.
use hidapi::{HidApi, HidDevice};
type Result<T> = std::result::Result<T, &'static str>;
type Report = [u8; 63];
const WASD: [(u8, u8); 4] = [(2, 2), (3, 2), (3, 3), (3, 4)];
const BUSY: &str = "Keyboard unavailable. Close Studio and check the USB connection.";
const UNKNOWN: &str = "Unexpected keyboard response. Check your settings in Studio.";
const VERIFY: &str = "Could not confirm all changes. Check the keyboard in Studio.";
struct Board(HidDevice);

impl Board {
    fn open() -> Result<Self> {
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
    fn send(&self, data: &[u8]) -> Result<()> {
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
    fn key(&self, (r, c): (u8, u8)) -> Result<Report> {
        self.read(&[33, 0, 0, 0, 24, 5, r, c], 0)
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
fn trigger(rapid: bool, travel: i32, reset: i32) -> Result<Report> {
    if !(1..=33).contains(&travel) || !(1..=15).contains(&reset) {
        return Err(UNKNOWN);
    }
    let mut p = [0; 63];
    p[0] = 33;
    p[4] = 24;
    p[5] = if rapid { 13 } else { 0 };
    for (r, c) in WASD {
        p[6 + c as usize] |= 1 << r;
    }
    let [lo, hi] = (travel as u16 * 10).to_le_bytes();
    let step = if rapid { reset as u8 * 10 } else { 0 };
    p[28..36].copy_from_slice(&[lo, lo, step, step, hi, hi, 0, 0]);
    Ok(p)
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
    s.status = format!(
        "W reads {:.2} mm. Sliders use 0.1 mm steps.",
        travel as f32 / 100.
    );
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
        p[5] = *[0, 1, 2, 8]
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
fn step(percent: i32) -> u8 {
    ((percent.clamp(0, 100) + 12) / 25) as u8
}
pub(super) fn run(op: &str, a: i32, b: i32, c: i32) -> Result<String> {
    let h = Board::open()?;
    match op {
        "keys" => {
            config(&h)?;
            for key in WASD {
                if !matches!(h.key(key)?[6], 0 | 12 | 13) {
                    return Err("Custom WASD mapping detected. Use Studio.");
                }
            }
            let p = trigger(a == 1, b, c)?;
            h.send(&p)?;
            for key in WASD {
                let q = h.key(key)?;
                if q[6] != p[5]
                    || q[7] != p[28]
                    || q[11] != p[32]
                    || (a == 1 && q[9..11] != p[30..32])
                {
                    return Err(VERIFY);
                }
            }
        }
        "pair" => h.apply_pair(a)?,
        _ => return Err(UNKNOWN),
    }
    Ok("Confirmed by the keyboard.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lighting_steps_cover_the_entire_range() {
        assert_eq!([0, 25, 50, 75, 100].map(step), [0, 1, 2, 3, 4]);
    }
    #[test]
    fn only_wasd() {
        let p = trigger(true, 30, 3).unwrap();
        assert_eq!(&p[6..11], &[0, 0, 12, 8, 8]);
        assert_eq!(&p[11..28], &[0; 17]);
        assert_eq!(&p[28..36], &[44, 44, 30, 30, 1, 1, 0, 0]);
        assert!(trigger(false, 40, 1).is_err());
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
