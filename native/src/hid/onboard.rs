//! The memory of a Logitech gaming mouse (HID++ feature 0x8100, profile format 1 to 3): one sector
//! of 255 bytes holds a profile. Only the parts named here are changed, all others stay as they are.
//! The layout is that of libratbag's hidpp20 driver.
pub const SIZE: usize = 255;
const DPI: usize = 3;
const BUTTONS: usize = 32;
/// Unused steps are zero.
pub const STAGES: usize = 5;

/// What the app writes into the mouse.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// One to five steps, and which one is used first.
    pub stages: Vec<u16>,
    pub first: usize,
    /// The step while DPI shift is held.
    pub aim: usize,
    pub hz: u16,
    /// What a button does by itself, by its number from 1.
    pub buttons: Vec<(u8, Bind)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bind {
    /// A key with modifiers, as HID counts them.
    Key { modifiers: u8, code: u8 },
    Media(u16),
    Nothing,
}

impl Bind {
    fn bytes(self) -> [u8; 4] {
        match self {
            Bind::Key { modifiers, code } => [0x80, 2, modifiers, code],
            Bind::Media(m) => [0x80, 3, (m >> 8) as u8, m as u8],
            Bind::Nothing => [0xff; 4],
        }
    }
}

/// CRC-CCITT, as the mouse checks it.
fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0xffff, |mut c: u16, b| {
        c ^= u16::from(*b) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 };
        }
        c
    })
}

/// Whole, and with its own checksum right.
pub fn valid(sector: &[u8]) -> bool {
    sector.len() == SIZE && crc(&sector[..SIZE - 2]).to_be_bytes() == sector[SIZE - 2..]
}

pub fn stages(sector: &[u8]) -> Vec<u16> {
    (0..STAGES).map(|i| u16::from_le_bytes([sector[DPI + 2 * i], sector[DPI + 2 * i + 1]])).take_while(|d| (50..=50000).contains(d)).collect()
}

/// The sector with the wish in it. None if either is not as expected.
pub fn edit(sector: &[u8], wish: &Wish) -> Option<Vec<u8>> {
    let sound = (1..=STAGES).contains(&wish.stages.len())
        && wish.first < wish.stages.len()
        && wish.aim < wish.stages.len()
        && wish.stages.iter().all(|d| (50..=50000).contains(d))
        && [125, 250, 500, 1000].contains(&wish.hz)
        // Left and right click are never touched.
        && wish.buttons.iter().all(|b| (3..=16).contains(&b.0));
    // One this app does not understand is not written over.
    if !sound || !valid(sector) || stages(sector).is_empty() || !matches!(sector[0], 1 | 2 | 4 | 8) {
        return None;
    }
    let mut s = sector.to_vec();
    s[0] = (1000 / wish.hz) as u8;
    s[1] = wish.first as u8;
    s[2] = wish.aim as u8;
    for i in 0..STAGES {
        let d = wish.stages.get(i).copied().unwrap_or(0);
        s[DPI + 2 * i..DPI + 2 * i + 2].copy_from_slice(&d.to_le_bytes());
    }
    for (b, bind) in &wish.buttons {
        let at = BUTTONS + 4 * (usize::from(*b) - 1);
        s[at..at + 4].copy_from_slice(&bind.bytes());
    }
    let sum = crc(&s[..SIZE - 2]).to_be_bytes();
    s[SIZE - 2..].copy_from_slice(&sum);
    Some(s)
}

pub fn to_text(sector: &[u8]) -> String {
    sector.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_text(text: &str) -> Option<Vec<u8>> {
    let bytes: Option<Vec<u8>> = (0..text.len() / 2).map(|i| u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()).collect();
    bytes.filter(|b| valid(b))
}

/// The HID code of a Windows key, for what goes into a device. The bool: it is a media key.
pub fn hid(key: u16) -> Option<(u16, bool)> {
    let code = match key {
        0x41..=0x5a => key - 0x41 + 0x04,
        0x31..=0x39 => key - 0x31 + 0x1e,
        0x30 => 0x27,
        0x70..=0x7b => key - 0x70 + 0x3a,
        0x7c..=0x87 => key - 0x7c + 0x68,
        0x0d => 0x28,
        0x1b => 0x29,
        0x08 => 0x2a,
        0x09 => 0x2b,
        0x20 => 0x2c,
        0xbd => 0x2d,
        0xbb => 0x2e,
        0xdb => 0x2f,
        0xdd => 0x30,
        0xdc => 0x31,
        0xba => 0x33,
        0xde => 0x34,
        0xc0 => 0x35,
        0xbc => 0x36,
        0xbe => 0x37,
        0xbf => 0x38,
        0x14 => 0x39,
        0x2c => 0x46,
        0x91 => 0x47,
        0x13 => 0x48,
        0x2d => 0x49,
        0x24 => 0x4a,
        0x21 => 0x4b,
        0x2e => 0x4c,
        0x23 => 0x4d,
        0x22 => 0x4e,
        0x27 => 0x4f,
        0x25 => 0x50,
        0x28 => 0x51,
        0x26 => 0x52,
        0x5d => 0x65,
        0x11 | 0xa2 => 0xe0,
        0x10 | 0xa0 => 0xe1,
        0x12 | 0xa4 => 0xe2,
        0x5b => 0xe3,
        0xa3 => 0xe4,
        0xa1 => 0xe5,
        0xa5 => 0xe6,
        0x5c => 0xe7,
        0xb0 => return Some((0xb5, true)),
        0xb1 => return Some((0xb6, true)),
        0xb2 => return Some((0xb7, true)),
        0xb3 => return Some((0xcd, true)),
        0xad => return Some((0xe2, true)),
        0xaf => return Some((0xe9, true)),
        0xae => return Some((0xea, true)),
        _ => return None,
    };
    Some((code, false))
}

/// Windows counts Alt, Ctrl, Shift, Win; HID counts Ctrl, Shift, Alt, Win.
pub fn hid_modifiers(m: u32) -> u8 {
    (m as u8 >> 1 & 1) | (m as u8 >> 2 & 1) << 1 | (m as u8 & 1) << 2 | (m as u8 >> 3 & 1) << 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sector() -> Vec<u8> {
        let mut s = vec![0u8; SIZE];
        s[..13].copy_from_slice(&[1, 1, 0, 0x90, 1, 0x20, 3, 0x40, 6, 0x80, 0x0c, 0, 0]);
        for i in 0..11 {
            s[32 + 4 * i..36 + 4 * i].copy_from_slice(&[0x80, 1, 0, 1 << (i % 5)]);
        }
        s[200] = 0x5a;
        let sum = crc(&s[..SIZE - 2]).to_be_bytes();
        s[SIZE - 2..].copy_from_slice(&sum);
        s
    }

    #[test]
    fn the_checksum_is_the_known_one() {
        assert_eq!(crc(b"123456789"), 0x29b1);
    }

    #[test]
    fn only_what_is_wished_changes() {
        let old = sector();
        assert_eq!(stages(&old), [400, 800, 1600, 3200]);
        let wish = Wish { stages: vec![800, 1200, 400], first: 1, aim: 2, hz: 500, buttons: vec![(7, Bind::Key { modifiers: 1, code: 6 }), (9, Bind::Nothing)] };
        let new = edit(&old, &wish).unwrap();
        assert!(valid(&new));
        assert_eq!((new[0], new[1], new[2], stages(&new)), (2, 1, 2, vec![800, 1200, 400]));
        assert_eq!((&new[56..60], &new[64..68]), (&[0x80, 2, 1, 6][..], &[0xff; 4][..]));
        let changed: Vec<usize> = (0..SIZE).filter(|i| old[*i] != new[*i]).collect();
        assert!(changed.iter().all(|i| *i < 13 || (56..60).contains(i) || (64..68).contains(i) || *i >= SIZE - 2), "{changed:?}");
        assert_eq!(from_text(&to_text(&new)), Some(new));
    }

    #[test]
    fn a_strange_sector_or_wish_is_refused() {
        let good = Wish { stages: vec![800], first: 0, aim: 0, hz: 1000, buttons: vec![] };
        let mut broken = sector();
        broken[40] ^= 1;
        assert_eq!(edit(&broken, &good), None);
        assert_eq!(edit(&[0; 20], &good), None);
        for bad in [
            Wish { stages: vec![], ..good.clone() },
            Wish { first: 1, ..good.clone() },
            Wish { hz: 333, ..good.clone() },
            Wish { buttons: vec![(1, Bind::Nothing)], ..good.clone() },
        ] {
            assert_eq!(edit(&sector(), &bad), None, "{bad:?}");
        }
        assert_eq!(from_text("zz"), None);
        assert_eq!(from_text(&"0".repeat(510)), None);
    }

    #[test]
    fn keys_have_their_hid_codes() {
        assert_eq!([hid(0x41), hid(0x5a), hid(0x30), hid(0x70)], [Some((4, false)), Some((0x1d, false)), Some((0x27, false)), Some((0x3a, false))]);
        assert_eq!((hid(0xb3), hid(0)), (Some((0xcd, true)), None));
        // Alt 1, Ctrl 2, Shift 4, Win 8.
        assert_eq!([hid_modifiers(1), hid_modifiers(2), hid_modifiers(4), hid_modifiers(8)], [4, 1, 2, 8]);
    }
}
