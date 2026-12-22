//! HyperX headsets. Every family has its own small command set.
//!
//! Commands follow HyperHeadset (MIT, see THIRD_PARTY.md). Cloud III wired, Alpha S and Alpha 2
//! are written from the protocol facts documented by HeadsetControl.
use super::{Caps, Headset, HidError, Result, Sidetone, Status, Transport, drain, wait_for};
use crate::{
    eq,
    model::{EqState, FREQS},
};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Cloud II Wireless (HyperX USB ID) and Cloud Flight S.
    Cloud2,
    /// Cloud II Wireless (HP USB ID) and Stinger 2 Wireless.
    Cloud2Hp,
    /// Cloud II Core Wireless and Cloud III Wireless.
    Cloud3,
    Cloud3S,
    Alpha,
    Alpha2,
    AlphaS,
    Cloud3Wired,
    Flight,
}

pub struct Model {
    pub vendor: u16,
    pub products: &'static [u16],
    pub name: &'static str,
    pub family: Family,
    /// Usage page of the control interface, where it is known.
    pub usage_page: Option<u16>,
}

const HP: u16 = 0x03f0;
const KINGSTON: u16 = 0x0951;

const fn model(
    vendor: u16,
    products: &'static [u16],
    name: &'static str,
    family: Family,
    usage_page: Option<u16>,
) -> Model {
    Model { vendor, products, name, family, usage_page }
}

pub const MODELS: [Model; 14] = [
    model(KINGSTON, &[0x1718, 0x0b92], "HyperX Cloud II Wireless", Family::Cloud2, None),
    model(KINGSTON, &[0x16ea, 0x16eb], "HyperX Cloud Flight S", Family::Cloud2, None),
    model(HP, &[0x0696, 0x018b, 0x1718], "HyperX Cloud II Wireless", Family::Cloud2Hp, None),
    model(HP, &[0x0d93], "HyperX Cloud Stinger 2 Wireless", Family::Cloud2Hp, None),
    model(HP, &[0x069f, 0x0995], "HyperX Cloud II Core Wireless", Family::Cloud3, None),
    model(HP, &[0x05b7, 0x0c9d], "HyperX Cloud III Wireless", Family::Cloud3, None),
    model(HP, &[0x06be, 0x02cc], "HyperX Cloud III S Wireless", Family::Cloud3S, Some(0x01c0)),
    model(HP, &[0x1743, 0x1765, 0x098d], "HyperX Cloud Alpha Wireless", Family::Alpha, None),
    model(HP, &[0x08be], "HyperX Cloud Alpha 2 Wireless", Family::Alpha2, Some(0xff13)),
    model(KINGSTON, &[0x16ed], "HyperX Cloud Alpha S", Family::AlphaS, Some(0xff13)),
    model(HP, &[0x089d, 0x03cc], "HyperX Cloud III", Family::Cloud3Wired, None),
    model(KINGSTON, &[0x16c4, 0x1723, 0x1749], "HyperX Cloud Flight", Family::Flight, None),
    model(HP, &[0x0e90], "HyperX Cloud Flight", Family::Flight, None),
    // HP reuses the Kingston product ID on some units.
    model(HP, &[0x16c4, 0x1723, 0x1749], "HyperX Cloud Flight", Family::Flight, None),
];

pub fn find(vendor: u16, product: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.vendor == vendor && m.products.contains(&product))
}

impl Family {
    pub fn caps(self) -> Caps {
        use Sidetone::*;
        let c = |battery, sidetone, auto_off, eq| Caps { battery, sidetone, auto_off, eq, light: false };
        match self {
            Self::Cloud2 | Self::Cloud2Hp | Self::Cloud3 => c(true, OnOff, true, false),
            Self::Cloud3S => c(true, OnOff, true, true),
            Self::Alpha => c(true, Levels, true, false),
            Self::Alpha2 => c(true, Levels, false, false),
            Self::AlphaS | Self::Cloud3Wired => c(false, OnOff, false, false),
            Self::Flight => c(true, None, false, false),
        }
    }

    /// Report ID of the commands, to tell the control interface from the others.
    pub fn report(self) -> u8 {
        match self {
            Self::Cloud2 | Self::Cloud2Hp | Self::AlphaS => 0x06,
            Self::Cloud3 => 0x66,
            Self::Cloud3S => 0x0c,
            Self::Alpha | Self::Flight => 0x21,
            Self::Alpha2 => 0x50,
            Self::Cloud3Wired => 0x20,
        }
    }

    /// A command with one value, for the families that are just "command, value".
    fn packet(self, command: u8, value: u8) -> Vec<u8> {
        match self {
            Self::Cloud2 => {
                let mut p = vec![0u8; 62];
                p[..16].copy_from_slice(&[6, 0, 2, 0, 0x9a, 0, 0, 0x68, 0x4a, 0x8e, 0x0a, 0, 0, 0, 0xbb, command]);
                p[16] = value;
                p
            }
            Self::Cloud2Hp => padded(&[0x06, 0xff, 0xbb, command, value], 20),
            Self::Cloud3 => padded(&[0x66, command, value], 62),
            Self::Alpha => padded(&[0x21, 0xbb, command, value], 31),
            Self::Flight => padded(&[0x21, 0xff, command, value], 64),
            Self::Cloud3S | Self::Alpha2 | Self::AlphaS | Self::Cloud3Wired => unreachable!("has its own packets"),
        }
    }
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut p = head.to_vec();
    p.resize(len, 0);
    p
}

/// Cloud III S: `0c 02 03 <1 read, 0 write> 00 <command> <values>`.
fn cloud3s(read: bool, command: u8, values: &[u8]) -> Vec<u8> {
    let mut p = padded(&[0x0c, 0x02, 0x03, read as u8, 0x00, command], 64);
    p[6..6 + values.len()].copy_from_slice(values);
    p
}

pub struct HyperX {
    t: Box<dyn Transport>,
    family: Family,
    name: String,
    key: String,
    path: String,
}

/// Cloud Flight battery voltage to percent.
fn flight_percent(mv: u16) -> u8 {
    const STEPS: [u16; 20] = [
        3328, 3584, 3674, 3704, 3732, 3744, 3754, 3764, 3774, 3784, 3794, 3804, 3824, 3840, 3860, 3890, 3910, 3940,
        3960, 3970,
    ];
    (STEPS.partition_point(|&s| s <= mv).max(1) * 5) as u8
}

impl HyperX {
    pub fn new(t: Box<dyn Transport>, m: &Model, path: &str) -> Self {
        HyperX {
            t,
            family: m.family,
            name: m.name.into(),
            key: m.name.to_lowercase().replace(' ', "-"),
            path: path.into(),
        }
    }

    /// Some receivers only take commands as feature reports; Windows then refuses the plain write.
    fn send(&mut self, p: &[u8]) -> Result<()> {
        self.t.write(p).or_else(|e| self.t.send_feature(p).map_err(|_| e))
    }

    fn command(&mut self, command: u8, value: u8) -> Result<()> {
        if self.family == Family::Cloud2 {
            // This receiver only listens after its input report has been read.
            let _ = self.t.get_input(6, 64);
        }
        let p = self.family.packet(command, value);
        self.send(&p)
    }

    fn ask<T>(&mut self, p: &[u8], pick: impl Fn(&[u8]) -> Option<T>) -> Result<T> {
        drain(&mut *self.t)?;
        self.send(p)?;
        wait_for(&mut *self.t, TIMEOUT, |r| pick(r).map(Ok))
    }

    /// Ask a "command, value" headset. The reply is matched by its header and one of `codes`,
    /// and handed on from the byte after the code.
    fn query(&mut self, command: u8, codes: &[u8]) -> Result<[u8; 4]> {
        let (head, at): (&[(usize, u8)], usize) = match self.family {
            Family::Cloud2 => {
                let _ = self.t.get_input(6, 64);
                (&[(0, 0x0b), (2, 0xbb)], 3)
            }
            Family::Cloud2Hp => (&[(0, 0x06), (1, 0xff), (2, 0xbb)], 3),
            Family::Cloud3 => (&[(0, 0x66)], 1),
            Family::Alpha => (&[(0, 0x21), (1, 0xbb)], 2),
            _ => (&[(0, 0x21), (1, 0xff)], 2),
        };
        let p = self.family.packet(command, 0);
        self.ask(&p, |r| {
            let ours = r.len() > at && head.iter().all(|&(i, v)| r[i] == v) && codes.contains(&r[at]);
            ours.then(|| std::array::from_fn(|i| r.get(at + 1 + i).copied().unwrap_or(0)))
        })
    }

    fn cloud3s_read(&mut self, command: u8) -> Result<u8> {
        self.ask(&cloud3s(true, command, &[]), |r| {
            (r.len() > 6 && r[0] == 0x0c && r[3] == 1 && r[5] == command).then(|| r[6])
        })
    }

    /// Alpha 2: wait for reply `code`, or for the plain acknowledgement if there is none.
    fn alpha2(&mut self, head: &[u8], code: Option<u8>) -> Result<Vec<u8>> {
        drain(&mut *self.t)?;
        self.send(&padded(head, 64))?;
        let (cmd, sub) = (head[0], head[1]);
        wait_for(&mut *self.t, TIMEOUT, |r| {
            let about_us = r.len() > 15 && r[0] == 0xff && r[14] == cmd && r[15] == sub;
            if about_us && r[1] == 2 {
                return Some(Err(HidError::Device(2)));
            }
            let done = match code {
                Some(c) => r.len() > 15 && r[0] == c && r[1] == sub,
                None => about_us && r[1] == 1,
            };
            done.then(|| Ok(r.to_vec()))
        })
    }

    /// Alpha S: parameter 9 is the status, 7 flips the sidetone.
    fn alpha_s(&mut self, parameter: u8) -> Result<Vec<u8>> {
        let mut p = vec![0u8; 62];
        p[..11].copy_from_slice(&[6, 0, 1, 0, 0x9b, 0, 0, 0x68, 0x4a, 0x8e, parameter]);
        self.send(&p)?;
        std::thread::sleep(Duration::from_millis(100));
        let r = self.t.get_input(6, 62)?;
        let ok = r.len() > 21 && r[0] == 6 && r[4] == 0x9b && r[5] & 0x80 != 0;
        if ok { Ok(r) } else { Err(HidError::Timeout) }
    }

    fn status(&mut self) -> Result<Status> {
        let on = |battery: u8, charging: bool| Status { online: true, battery: Some(battery.min(100)), charging };
        let off = Status::default();
        Ok(match self.family {
            Family::Cloud2 | Family::Cloud2Hp => {
                let level = self.query(2, &[2])?[3];
                let charging = self.query(3, &[3]).is_ok_and(|r| r[0] == 1);
                on(level, charging)
            }
            Family::Cloud3 => {
                if self.query(130, &[130, 11])?[0] != 1 {
                    return Ok(off);
                }
                let b = self.query(137, &[137, 13])?;
                let charging = self.query(138, &[138, 12]).is_ok_and(|r| r[0] == 1);
                // Both leading bytes are zero until the headset has measured its battery.
                Status { online: true, battery: (b[0] != 0 || b[1] != 0).then(|| b[2].min(100)), charging }
            }
            Family::Cloud3S => {
                if self.cloud3s_read(0x02)? != 2 {
                    return Ok(off);
                }
                let level = self.cloud3s_read(0x06)?;
                if level > 100 {
                    return Ok(off);
                }
                let charging = self.cloud3s_read(0x48).is_ok_and(|c| c == 1);
                on(level, charging)
            }
            Family::Alpha => {
                if self.query(3, &[3, 36])?[0] != 2 {
                    return Ok(off);
                }
                let charging = self.query(12, &[12, 38]).is_ok_and(|r| r[0] == 1);
                on(self.query(11, &[11, 37])?[0], charging)
            }
            Family::Alpha2 => {
                if self.alpha2(&[0x52, 1], Some(0x53))?[2] == 0 {
                    return Ok(off);
                }
                let r = self.alpha2(&[0x50, 2], Some(0x51))?;
                on(r[2], r[3] == 1)
            }
            Family::AlphaS => {
                self.alpha_s(9)?;
                Status { online: true, ..off }
            }
            // Wired and without a status command: plugged in means on.
            Family::Cloud3Wired => Status { online: true, ..off },
            Family::Flight => {
                let r = self.query(5, &[5])?;
                let mv = u16::from_be_bytes([r[0], r[1]]);
                let charging = mv >= 0x1014;
                Status { online: true, battery: (!charging).then(|| flight_percent(mv)), charging }
            }
        })
    }
}

impl Headset for HyperX {
    fn name(&self) -> &str {
        &self.name
    }
    fn key(&self) -> &str {
        &self.key
    }
    fn path(&self) -> &str {
        &self.path
    }
    fn caps(&self) -> Caps {
        self.family.caps()
    }

    fn poll(&mut self) -> Result<Status> {
        match self.status() {
            Err(HidError::Timeout | HidError::Device(_)) => Ok(Status::default()),
            other => other,
        }
    }

    fn set_sidetone(&mut self, percent: u8) -> Result<()> {
        let on = percent > 0;
        match self.family {
            Family::Cloud2 => self.command(25, on as u8),
            Family::Cloud2Hp => self.command(33, on as u8),
            Family::Cloud3 => self.command(1, on as u8),
            Family::Cloud3S => self.send(&cloud3s(false, 0x0d, &[on as u8])),
            Family::Alpha => {
                self.command(16, on as u8)?;
                if on { self.command(17, percent.min(100)) } else { Ok(()) }
            }
            Family::Alpha2 => {
                // The base station takes its whole audio block at once; change only the sidetone.
                let r = self.alpha2(&[0x60, 2], Some(0x61))?;
                let mut block: [u8; 12] = r[4..16].try_into().map_err(|_| HidError::Timeout)?;
                if block[4] > 1 || block[5] > 20 || !(1..=3).contains(&block[11]) {
                    return Err(HidError::Unsupported);
                }
                block[4] = on as u8;
                if on {
                    block[5] = (percent.min(100) as u16 * 20 / 100).max(1) as u8;
                }
                let mut msg = vec![0x60, 1];
                msg.extend(block);
                self.alpha2(&msg, None).map(|_| ())
            }
            Family::AlphaS => {
                let now = self.alpha_s(9)?[14] & 1 != 0;
                if now != on {
                    self.alpha_s(7)?;
                }
                Ok(())
            }
            Family::Cloud3Wired => self.t.send_feature(&padded(&[0x20, 0x86, on as u8], 62)),
            Family::Flight => Err(HidError::Unsupported),
        }
    }

    fn set_auto_off(&mut self, minutes: u16) -> Result<()> {
        let m = minutes.min(90);
        match self.family {
            Family::Cloud2 => self.command(24, m as u8),
            Family::Cloud2Hp => self.command(34, m as u8),
            Family::Cloud3 => self.command(2, m as u8),
            Family::Alpha => self.command(18, m as u8),
            Family::Cloud3S => {
                // 0x7ac0 is what HyperX's own software sends for "never".
                let seconds = if m == 0 { 0x7ac0 } else { m * 60 };
                self.send(&cloud3s(false, 0x4a, &seconds.to_be_bytes()))
            }
            _ => Err(HidError::Unsupported),
        }
    }

    fn set_eq(&mut self, e: &EqState) -> Result<()> {
        if self.family != Family::Cloud3S {
            return Err(HidError::Unsupported);
        }
        for (band, gain) in eq::gains_at(e, &FREQS).into_iter().enumerate() {
            let [hi, lo] = (gain as i16 * 100).to_be_bytes();
            // The last band carries a flag that applies the whole curve.
            self.send(&cloud3s(false, 0x5f, &[band as u8, hi, lo, (band == 9) as u8]))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::Fake;
    use super::*;
    use std::sync::{Arc, Mutex};

    type Sent = Arc<Mutex<Vec<Vec<u8>>>>;

    fn headset(family: Family, answer: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static) -> (HyperX, Sent) {
        let (fake, sent) = Fake::new(answer);
        let m = MODELS.iter().find(|m| m.family == family).unwrap();
        (HyperX::new(Box::new(fake), m, "p"), sent)
    }

    fn sent_by(family: Family, f: impl FnOnce(&mut HyperX)) -> Vec<Vec<u8>> {
        let (mut h, sent) = headset(family, |_| vec![]);
        f(&mut h);
        sent.lock().unwrap().clone()
    }

    fn report(head: &[u8]) -> Vec<Vec<u8>> {
        vec![vec![0x05, 0], padded(head, 64)]
    }

    #[test]
    fn product_ids_are_unique() {
        let mut ids: Vec<_> = MODELS.iter().flat_map(|m| m.products.iter().map(|p| (m.vendor, *p))).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }

    #[test]
    fn command_bytes() {
        let cloud2 = sent_by(Family::Cloud2, |h| h.set_sidetone(50).unwrap());
        assert_eq!(cloud2[0][..17], [6, 0, 2, 0, 0x9a, 0, 0, 0x68, 0x4a, 0x8e, 0x0a, 0, 0, 0, 0xbb, 25, 1]);
        assert_eq!(cloud2[0].len(), 62);
        let hp = sent_by(Family::Cloud2Hp, |h| h.set_auto_off(20).unwrap());
        assert_eq!((&hp[0][..5], hp[0].len()), (&[6, 0xff, 0xbb, 34, 20][..], 20));
        let c3 = sent_by(Family::Cloud3, |h| {
            h.set_sidetone(0).unwrap();
            h.set_auto_off(30).unwrap();
        });
        assert_eq!((&c3[0][..3], &c3[1][..3]), (&[0x66, 1, 0][..], &[0x66, 2, 30][..]));
        let alpha = sent_by(Family::Alpha, |h| h.set_sidetone(40).unwrap());
        assert_eq!((&alpha[0][..4], &alpha[1][..4]), (&[0x21, 0xbb, 16, 1][..], &[0x21, 0xbb, 17, 40][..]));
        let wired = sent_by(Family::Cloud3Wired, |h| h.set_sidetone(1).unwrap());
        assert_eq!((&wired[0][..3], wired[0].len()), (&[0x20, 0x86, 1][..], 62));
    }

    #[test]
    fn cloud3s_commands() {
        let s = sent_by(Family::Cloud3S, |h| {
            h.set_auto_off(10).unwrap();
            h.set_auto_off(0).unwrap();
            h.set_sidetone(9).unwrap();
        });
        assert_eq!(s[0][..8], [0x0c, 2, 3, 0, 0, 0x4a, 0x02, 0x58]);
        assert_eq!(s[1][6..8], [0x7a, 0xc0]);
        assert_eq!(s[2][..7], [0x0c, 2, 3, 0, 0, 0x0d, 1]);
        let e = EqState::from_gains("x", &[6., 0., -3., 0., 0., 0., 0., 0., 0., 1.]);
        let s = sent_by(Family::Cloud3S, |h| h.set_eq(&e).unwrap());
        assert_eq!(s.len(), 10);
        assert_eq!(s[0][5..10], [0x5f, 0, 0x02, 0x58, 0]);
        assert_eq!(s[2][5..10], [0x5f, 2, 0xfe, 0xd4, 0]);
        assert_eq!(s[9][5..10], [0x5f, 9, 0x00, 0x64, 1]);
    }

    #[test]
    fn battery_of_each_family() {
        let on = |battery, charging| Ok(Status { online: true, battery: Some(battery), charging });
        let (mut h, _) = headset(Family::Cloud2, |m| match m.get(15) {
            Some(2) => report(&[0x0b, 0, 0xbb, 2, 0, 0, 0, 77]),
            Some(3) => report(&[0x0b, 0, 0xbb, 3, 1]),
            _ => vec![],
        });
        assert_eq!(h.poll(), on(77, true));
        let (mut h, _) = headset(Family::Cloud2Hp, |m| match m[3] {
            2 => report(&[6, 0xff, 0xbb, 2, 0, 0, 0, 64]),
            _ => report(&[6, 0xff, 0xbb, 3, 0]),
        });
        assert_eq!(h.poll(), on(64, false));
        let (mut h, _) = headset(Family::Cloud3, |m| match m[1] {
            130 => report(&[0x66, 130, 1]),
            137 => report(&[0x66, 13, 14, 180, 55]),
            _ => report(&[0x66, 138, 1]),
        });
        assert_eq!(h.poll(), on(55, true));
        let (mut h, _) = headset(Family::Cloud3S, |m| match m[5] {
            2 => report(&[0x0c, 2, 3, 1, 0, 2, 2]),
            6 => report(&[0x0c, 2, 3, 1, 0, 6, 91]),
            _ => report(&[0x0c, 2, 3, 1, 0, 0x48, 0]),
        });
        assert_eq!(h.poll(), on(91, false));
        let (mut h, _) = headset(Family::Alpha, |m| match m[2] {
            3 => report(&[0x21, 0xbb, 3, 2]),
            11 => report(&[0x21, 0xbb, 11, 80]),
            _ => report(&[0x21, 0xbb, 12, 0]),
        });
        assert_eq!(h.poll(), on(80, false));
        let (mut h, _) = headset(Family::Flight, |_| report(&[0x21, 0xff, 5, 0x0f, 0x00]));
        assert_eq!(h.poll(), on(70, false));
    }

    #[test]
    fn switched_off_or_silent_is_offline() {
        let (mut h, _) = headset(Family::Cloud3S, |m| report(&[0x0c, 2, 3, 1, 0, m[5], 0]));
        assert_eq!(h.poll(), Ok(Status::default()));
        let (mut h, _) = headset(Family::Alpha, |_| vec![]);
        assert_eq!(h.poll(), Ok(Status::default()));
    }

    #[test]
    fn flight_battery_steps() {
        assert_eq!([3000, 3328, 3583, 3840, 4100].map(flight_percent), [5, 5, 5, 70, 100]);
    }

    #[test]
    fn alpha_s_toggles_only_when_needed() {
        let status = |on: u8| {
            let mut r = padded(&[6, 0, 1, 0, 0x9b, 0x80], 62);
            r[14] = on;
            r
        };
        let (mut h, sent) = headset(Family::AlphaS, move |_| vec![status(1)]);
        h.set_sidetone(50).unwrap();
        assert_eq!(sent.lock().unwrap().iter().map(|m| m[10]).collect::<Vec<_>>(), [9]);
        h.set_sidetone(0).unwrap();
        assert_eq!(sent.lock().unwrap().iter().map(|m| m[10]).collect::<Vec<_>>(), [9, 9, 7]);
    }

    #[test]
    fn alpha2_changes_only_the_sidetone() {
        let block = [9, 8, 7, 6, 0, 3, 5, 4, 0x80, 2, 1, 2];
        let (mut h, sent) = headset(Family::Alpha2, move |m| {
            if m[1] == 2 {
                let mut r = vec![0x61, 2, 0, 0];
                r.extend(block);
                return vec![padded(&[0xfb, 0x0a], 64), padded(&r, 64)];
            }
            let mut ack = vec![0u8; 64];
            (ack[0], ack[1], ack[14], ack[15]) = (0xff, 1, m[0], m[1]);
            vec![ack]
        });
        h.set_sidetone(50).unwrap();
        let sent = sent.lock().unwrap();
        assert_eq!(sent[1][..14], [0x60, 1, 9, 8, 7, 6, 1, 10, 5, 4, 0x80, 2, 1, 2]);
    }
}
