//! Sony WH-G910N, PC transceiver only. Protocol reference:
//! https://github.com/marcinjakubowski/zoneout/blob/main/SPECS.md
use hidapi::{HidApi, HidDevice};
type Packet = [u8; 64];

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Status {
    pub battery: u8,
    pub charging: bool,
    pub volume: u8,
    pub balance: u8,
    pub mode: u8,
    pub ambient: u8,
    pub focus: bool,
    pub cycle: [u8; 3],
    pub startup: u8,
    pub bluetooth: u8,
    pub bt_on: bool,
    pub connected: bool,
    pub timer: u8,
    pub language: u8,
    pub alerts: bool,
}

fn request(cmd: u8) -> Packet {
    let mut b = [0; 64];
    b[..14].copy_from_slice(&[2, 12, 1, 0, 252, 8, 150, 195, 65, cmd, 1, 1, 0, 156 + cmd]);
    b
}
fn reply(b: &Packet, c: u8) -> bool {
    let end = b[1] as usize + 1;
    (14..64).contains(&end)
        && b[0] == 2
        && b[2] == 4
        && b[6..11] == [150, 195, 20, c, 16]
        && b[6..end].iter().fold(0u8, |s, v| s.wrapping_add(*v)) == b[end]
}
fn encode(seq: u8, key: &str, v: u8, s: &Status) -> Option<Packet> {
    let mut b = [0; 64];
    let (cmd, data): (u8, Vec<u8>) = match key {
        "volume" if v <= 30 => (0x21, vec![0, v, 255]),
        "balance" if v <= 100 => (0x22, vec![v]),
        "mode" if v <= 2 => (0x41, vec![v, s.ambient, 255, s.focus as u8]),
        "ambient" if s.mode == 2 && v <= 20 => (0x41, vec![2, v, 255, s.focus as u8]),
        "focus" if s.mode == 2 && v <= 1 => (0x41, vec![2, s.ambient, 255, v]),
        "cycle" if (1..=7).contains(&v) => (0x42, vec![v & 1, (v >> 1) & 1, (v >> 2) & 1]),
        "startup" if v <= 3 => (0x43, vec![v]),
        "bluetooth" if v <= 2 => (0x63, vec![v]),
        "timer" if [0, 5, 15, 30, 60, 180].contains(&v) => (0x81, vec![v, 5]),
        "language" if v <= 2 => (0x83, vec![v]),
        "alerts" if v <= 1 => (0x84, vec![v]),
        _ => return None,
    };
    let n = 12 + data.len() as u8;
    b[..13].copy_from_slice(&[2, n, 1, 0, 252, n - 4, 150, 195, 65, cmd, 2, seq, 0]);
    let end = n as usize + 1;
    b[13..end].copy_from_slice(&data);
    b[end] = b[6..end].iter().fold(0u8, |s, v| s.wrapping_add(*v));
    Some(b)
}

pub struct Receiver {
    dev: HidDevice,
    seq: u8,
}
impl Receiver {
    pub fn open() -> Option<Self> {
        let api = HidApi::new().ok()?;
        let mut found = api.device_list().filter(|d| {
            (
                d.vendor_id(),
                d.product_id(),
                d.interface_number(),
                d.usage_page(),
                d.usage(),
            ) == (0x054c, 0x0fa8, 5, 0xff04, 1)
        });
        let info = found.next()?;
        if found.next().is_some() {
            return None;
        }
        Some(Self {
            dev: info.open_device(&api).ok()?,
            seq: 1,
        })
    }
    fn query(&self, c: u8) -> Option<Packet> {
        let mut b = [0; 64];
        for _ in 0..16 {
            if self.dev.read_timeout(&mut b, 0).ok()? == 0 {
                break;
            }
        }
        if self.dev.write(&request(c)).ok()? != 64 {
            return None;
        }
        for _ in 0..12 {
            if self.dev.read_timeout(&mut b, 35).ok()? == 64 && reply(&b, c) {
                return Some(b);
            }
        }
        None
    }
    pub fn firmware(&self) -> Option<String> {
        let b = self.query(3)?;
        let version = |i: usize| {
            format!(
                "{:02}.{:03}.{:03}",
                b[i],
                b[i + 1],
                u16::from_le_bytes([b[i + 2], b[i + 3]])
            )
        };
        Some(format!("Headset {}   ·   USB {}", version(13), version(17)))
    }
    pub fn read(&self) -> Option<Status> {
        let a = self.query(6)?;
        let n = self.query(7)?;
        let p = self.query(8)?;
        if a[1] != 21
            || n[1] != 22
            || p[1] != 24
            || a[15] > 100
            || a[17] > 30
            || a[19] > 100
            || n[16] > 2
            || n[17] > 20
            || n[19] > 1
        {
            return None;
        }
        Some(Status {
            battery: a[15],
            charging: a[14] == 1,
            volume: a[17],
            balance: a[19],
            mode: n[16],
            ambient: n[17],
            focus: n[19] == 1,
            cycle: [n[20], n[21], n[22]],
            startup: p[13],
            bluetooth: p[17],
            bt_on: p[14] == 1,
            connected: p[15] == 1,
            timer: p[18],
            language: p[21],
            alerts: p[22] == 1,
        })
    }
    pub fn change(&mut self, key: &str, value: u8, s: &Status) -> bool {
        let Some(b) = encode(self.seq, key, value, s) else {
            return false;
        };
        self.seq = self.seq.wrapping_add(1).max(1);
        self.dev.write(&b).ok() == Some(64)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_status() {
        let mut a = [0; 64];
        a[..23].copy_from_slice(&[
            2, 21, 4, 255, 18, 0, 150, 195, 20, 6, 16, 1, 0, 5, 0, 28, 0, 30, 255, 50, 4, 255, 247,
        ]);
        assert!(reply(&a, 6));
        assert!(!reply(&a, 8));
        a[15] += 1;
        assert!(!reply(&a, 6));
    }
    #[test]
    fn controls() {
        let s = Status {
            mode: 2,
            ambient: 20,
            ..Default::default()
        };
        assert_eq!(
            &encode(1, "volume", 30, &s).unwrap()[13..17],
            &[0, 30, 255, 219]
        );
        assert_eq!(&encode(1, "balance", 50, &s).unwrap()[13..15], &[50, 241]);
        assert_eq!(
            &encode(1, "ambient", 12, &s).unwrap()[13..18],
            &[2, 12, 255, 0, 235]
        );
        for (k, v) in [
            ("volume", 31),
            ("balance", 101),
            ("ambient", 21),
            ("timer", 42),
            ("sidetone", 1),
        ] {
            assert!(encode(1, k, v, &s).is_none())
        }
    }
}
