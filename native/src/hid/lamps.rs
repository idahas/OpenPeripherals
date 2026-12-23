//! The lights of a G502 LIGHTSPEED and a Yeti Orb, set over HID++ without G HUB or Windows'
//! Dynamic Lighting.
use super::logitech::{effect_id, light_bytes};
use crate::model::{Effect, Light};
use hidapi::HidDevice;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

pub type Result<T> = std::result::Result<T, String>;
/// Lights of mice, and those of newer devices.
const LEDS: u16 = 0x8070;
const RGB: u16 = 0x8071;
pub const ORB: u16 = 0x0ad5;
/// How a wireless device says that it is back.
const WIRELESS: u16 = 0x1d4b;
/// Two threads may ask devices on the same receiver. One waits until the other has its answer.
/// The microphone has a cable of its own and is slow, so nobody else waits for it.
static RECEIVER: Mutex<()> = Mutex::new(());
static CABLE: Mutex<()> = Mutex::new(());
/// `gear` counts its requests from 1 to 7 on the same receiver, so that no answer is mixed up.
const TAGS: std::ops::RangeInclusive<u8> = 8..=14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    G502,
    YetiOrb,
}

pub trait Wire: Send {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    /// The next report, or nothing.
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>>;
}

/// The Orb confirms a change with a short report, which Windows delivers through another door.
struct Doors {
    long: HidDevice,
    short: Option<HidDevice>,
}

impl Wire for Doors {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.long.write(data).map(|_| ()).map_err(|e| e.to_string())
    }
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>> {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
            let mut r = [0u8; 64];
            for (door, wait) in [(self.short.as_ref(), 0), (Some(&self.long), if self.short.is_some() { left.min(5) } else { left })] {
                let Some(door) = door else { continue };
                let n = door.read_timeout(&mut r, wait).map_err(|e| e.to_string())?;
                if n > 0 {
                    return Ok(r[..n].to_vec());
                }
            }
            if left == 0 {
                return Ok(vec![]);
            }
        }
    }
}

struct Zone {
    index: u8,
    /// Effect and its place in the list of this zone.
    effects: Vec<(u16, u8)>,
}

pub struct Lamp {
    wire: Box<dyn Wire>,
    slot: u8,
    tag: u8,
    /// Where the lights are among the features, and which function sets them.
    index: u8,
    set: u8,
    /// The mouse shows its own lights until it is told that a program does.
    asks: bool,
    claimed: bool,
    zones: Vec<Zone>,
    foreign: bool,
    wireless: Option<u8>,
    back: bool,
}

impl Lamp {
    pub fn open(model: Model) -> Result<Lamp> {
        let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
        let logitech = || api.device_list().filter(|d| d.vendor_id() == 0x046d);
        if model == Model::YetiOrb {
            let door = |usage| logitech().find(|d| d.product_id() == ORB && d.usage_page() == 0xff43 && d.usage() == usage);
            let long = door(0x0702).ok_or("Yeti Orb not found")?;
            let long = api.open_path(long.path()).map_err(|e| e.to_string())?;
            let short = door(0x0701).and_then(|d| api.open_path(d.path()).ok());
            return Lamp::start(Box::new(Doors { long, short }), 255, RGB, None);
        }
        let mut why = "G502 not found".to_string();
        for d in logitech().filter(|d| d.usage_page() == 0xff00 && d.usage() == 2) {
            let receiver = d.product_string().unwrap_or_default().to_lowercase().contains("receiver");
            for &slot in if receiver { &[1u8, 2][..] } else { &[255, 1] } {
                let long = api.open_path(d.path()).map_err(|e| e.to_string())?;
                match Lamp::start(Box::new(Doors { long, short: None }), slot, LEDS, Some("G502")) {
                    Ok(l) => return Ok(l),
                    Err(e) => why = e,
                }
            }
        }
        Err(why)
    }

    /// Any other Logitech device behind this door, and its name. `None`: its lights belong to
    /// another page of the app.
    pub fn open_any(api: &hidapi::HidApi, path: &std::ffi::CStr, short: Option<&std::ffi::CStr>, receiver: bool) -> Result<Option<(Lamp, String)>> {
        let (mut why, mut other) = ("No lights found".to_string(), false);
        for slot in if receiver { 1..=6 } else { 255..=255 } {
            let long = api.open_path(path).map_err(|e| e.to_string())?;
            // A receiver says through the short door that nobody is there.
            let short = short.and_then(|p| api.open_path(p).ok());
            match Lamp::any(Box::new(Doors { long, short }), slot) {
                Ok(Some(l)) => return Ok(Some(l)),
                Ok(None) => other = true,
                Err(e) => why = e,
            }
        }
        if other { Ok(None) } else { Err(why) }
    }

    fn any(wire: Box<dyn Wire>, slot: u8) -> Result<Option<(Lamp, String)>> {
        let mut l = Lamp { wire, slot, tag: 0, index: 0, set: 0, asks: false, claimed: false, zones: vec![], foreign: false, wireless: None, back: false };
        let at = l.find(0x0005)?;
        let size = l.request(at, 0, &[])?[0].min(64);
        let mut name = vec![];
        while name.len() < size as usize {
            name.extend(l.request(at, 1, &[name.len() as u8])?);
        }
        name.truncate(size as usize);
        let name = String::from_utf8_lossy(&name).trim_matches(['\0', ' ']).to_string();
        // Side tone and an equalizer: a headset, which the engine looks after.
        let headset = [0x8300, 0x8310].into_iter().any(|f| l.find(f).is_ok());
        let feature = [LEDS, RGB].into_iter().find(|f| l.find(*f).is_ok());
        let own_page = name.to_uppercase().contains("G502") && feature == Some(LEDS);
        let Some(feature) = feature.filter(|_| !headset && !own_page) else { return Ok(None) };
        let wireless = l.find(WIRELESS).ok();
        let Lamp { wire, .. } = l;
        let mut l = Lamp::start(wire, slot, feature, None)?;
        l.wireless = wireless;
        Ok(Some((l, name)))
    }

    fn start(wire: Box<dyn Wire>, slot: u8, feature: u16, name: Option<&str>) -> Result<Lamp> {
        let mouse = feature == LEDS;
        let set = if mouse { 3 } else { 1 };
        let mut l = Lamp { wire, slot, tag: 0, index: 0, set, asks: mouse, claimed: false, zones: vec![], foreign: false, wireless: None, back: false };
        if let Some(name) = name {
            let at = l.find(0x0005)?;
            let part = l.request(at, 1, &[0])?;
            if !String::from_utf8_lossy(&part).to_uppercase().contains(name) {
                return Err("Another device".into());
            }
        }
        l.index = l.find(feature)?;
        let count = if mouse { l.request(l.index, 0, &[])?[0] } else { l.request(l.index, 0, &[0xff, 0xff, 0])?[2] };
        let ask = if mouse { 2 } else { 0 };
        for index in 0..count.min(8) {
            let mut effects = vec![];
            for place in 0..8 {
                // The end of the list is an error.
                let Ok(r) = l.request(l.index, ask, &[index, place, 0]) else { break };
                // Some name effect 0 once more after the last.
                if r[..2] != [index, place] || place > 0 && r[2..4] == [0, 0] {
                    break;
                }
                effects.push((u16::from_be_bytes([r[2], r[3]]), place));
            }
            l.zones.push(Zone { index, effects });
        }
        if l.zones.iter().all(|z| z.effects.is_empty()) {
            return Err("No lights found".into());
        }
        Ok(l)
    }

    fn find(&mut self, feature: u16) -> Result<u8> {
        match self.request(0, 0, &feature.to_be_bytes())?[0] {
            0 => Err("Unsupported feature".into()),
            i => Ok(i),
        }
    }

    /// Asked again if nothing comes: reports of other programs can push an answer out.
    fn request(&mut self, index: u8, function: u8, data: &[u8]) -> Result<[u8; 16]> {
        let _turn = if self.slot == 255 { &CABLE } else { &RECEIVER }.lock();
        // Answers to somebody else may still lie here.
        self.hear()?;
        for _ in 0..2 {
            self.tag = if TAGS.contains(&self.tag) && self.tag < *TAGS.end() { self.tag + 1 } else { *TAGS.start() };
            let tag = function << 4 | self.tag;
            let mut m = [0u8; 20];
            m[..4].copy_from_slice(&[0x11, self.slot, index, tag]);
            m[4..4 + data.len()].copy_from_slice(data);
            self.wire.write(&m)?;
            let end = Instant::now() + Duration::from_millis(300);
            while Instant::now() < end {
                let r = self.wire.read(Duration::from_millis(40))?;
                if r.len() < 6 || !matches!(r[0], 0x10 | 0x11) || r[1] != self.slot {
                    continue;
                }
                if matches!(r[2], 0xff | 0x8f) && r[3] == index && r[4] == tag {
                    return Err(format!("HID++ error {}", r[5]));
                }
                if r[2] == index && r[3] == tag {
                    let mut out = [0; 16];
                    let n = (r.len() - 4).min(16);
                    out[..n].copy_from_slice(&r[4..4 + n]);
                    return Ok(out);
                }
                self.watch(&r);
            }
        }
        Err("No answer".into())
    }

    fn watch(&mut self, r: &[u8]) {
        self.foreign |= r.len() >= 4 && matches!(r[0], 0x10 | 0x11) && r[1..3] == [self.slot, self.index] && r[3] >> 4 == self.set && r[3] & 15 != 0;
        self.back |= r.len() >= 5 && self.wireless == Some(r[2]) && r[1] == self.slot && r[3] == 0 && r[4] == 1;
    }

    /// Another program has set these lights since the last look.
    pub fn touched(&mut self) -> Result<bool> {
        self.hear()?;
        Ok(std::mem::take(&mut self.foreign))
    }

    /// The device was off or asleep and is back. It has forgotten its light.
    pub fn returned(&mut self) -> Result<bool> {
        self.hear()?;
        Ok(std::mem::take(&mut self.back))
    }

    fn hear(&mut self) -> Result<()> {
        for _ in 0..64 {
            let r = self.wire.read(Duration::ZERO)?;
            if r.is_empty() {
                break;
            }
            self.watch(&r);
        }
        Ok(())
    }

    /// `passing`: for a moment only, so nothing is stored in the device.
    pub fn set(&mut self, light: &Light, passing: bool) -> Result<()> {
        if self.asks && !self.claimed {
            self.request(self.index, 8, &[1])?;
            self.claimed = true;
        }
        let dark = Light { color: [0; 3], effect: Effect::Solid, ..*light };
        let mut done = false;
        for i in 0..self.zones.len() {
            let z = &self.zones[i];
            let place = |l: &Light| z.effects.iter().find(|e| e.0 == effect_id(l.effect)).map(|e| (e.1, light_bytes(l)));
            let Some((place, bytes)) = place(light).or_else(|| (light.effect == Effect::Off).then(|| place(&dark)).flatten()) else {
                continue;
            };
            let mut p = [0u8; 13];
            p[..2].copy_from_slice(&[z.index, place]);
            p[2..12].copy_from_slice(&bytes);
            p[12] = (!self.asks && !passing) as u8;
            self.request(self.index, self.set, &p)?;
            done = true;
        }
        // What was heard meanwhile came before this change.
        self.foreign = false;
        if done { Ok(()) } else { Err("This effect is not available here".into()) }
    }

    /// Ask a newer device to leave its lights to the app. Not all of them have to be asked.
    pub fn take(&mut self, all: bool) {
        if !self.asks {
            let _ = self.request(self.index, 5, if all { &[1, 3, 5] } else { &[1, 0, 0] });
        }
    }

    /// The mouse shows the lights of its own profile again. False if the device has none.
    pub fn release(&mut self) -> Result<bool> {
        if self.asks {
            self.request(self.index, 8, &[0])?;
            self.claimed = false;
        }
        Ok(self.asks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    type Sent = Arc<Mutex<Vec<Vec<u8>>>>;
    /// Two zones with off, solid, cycle and breathing, or the order of the Orb.
    struct Pretend {
        mouse: bool,
        sent: Sent,
        replies: Arc<Mutex<VecDeque<Vec<u8>>>>,
        deaf: usize,
    }
    impl Wire for Pretend {
        fn write(&mut self, m: &[u8]) -> Result<()> {
            self.sent.lock().unwrap().push(m.to_vec());
            if self.deaf > 0 {
                self.deaf -= 1;
                return Ok(());
            }
            let long = |p: &[u8]| {
                let mut r = vec![0u8; 20];
                r[..4].copy_from_slice(&m[..4]);
                r[4..4 + p.len()].copy_from_slice(p);
                r
            };
            let ids = if self.mouse { [0, 1, 3, 10] } else { [0, 1, 10, 3] };
            let effect = |z: u8, e: u8| match ids.get(e as usize) {
                Some(id) => long(&[z, e, 0, *id]),
                None => [0x11, m[1], 0xff, m[2], m[3], 2].into_iter().chain([0; 14]).collect(),
            };
            let r = match (m[2], m[3] >> 4) {
                (0, 0) => long(&[if m[5] == 5 { 2 } else { 7 }]),
                (2, 1) => long(b"G502 LIGHTSPEED"),
                (7, 0) if self.mouse => long(&[2]),
                (7, 0) if m[4] == 0xff => long(&[0xff, 0xff, 2]),
                (7, 2) if self.mouse => effect(m[4], m[5]),
                (7, 0) => effect(m[4], m[5]),
                // The Orb's short confirmation.
                (7, 1) => vec![0x10, m[1], m[2], m[3], 0, 0, 0],
                _ => long(&[]),
            };
            self.replies.lock().unwrap().push_back(r);
            Ok(())
        }
        fn read(&mut self, _: Duration) -> Result<Vec<u8>> {
            Ok(self.replies.lock().unwrap().pop_front().unwrap_or_default())
        }
    }
    fn lamp(mouse: bool, deaf: usize) -> (Lamp, Sent, Arc<Mutex<VecDeque<Vec<u8>>>>) {
        let (sent, replies) = (Sent::default(), Arc::default());
        let p = Pretend { mouse, sent: sent.clone(), replies: Arc::clone(&replies), deaf };
        let l = if mouse { Lamp::start(Box::new(p), 1, LEDS, Some("G502")) } else { Lamp::start(Box::new(p), 255, RGB, None) };
        sent.lock().unwrap().clear();
        (l.unwrap(), sent, replies)
    }
    const RED: Light = Light { color: [255, 0, 0], effect: Effect::Solid, brightness: 100, period_ms: 4000 };

    #[test]
    fn the_mouse_is_claimed_once_and_given_back() {
        let (mut l, sent, _) = lamp(true, 0);
        l.set(&RED, false).unwrap();
        l.set(&Light { effect: Effect::Cycle, ..RED }, false).unwrap();
        assert!(l.release().unwrap());
        let m: Vec<_> = sent.lock().unwrap().iter().map(|m| (m[3] >> 4, m[4..17].to_vec())).collect();
        assert_eq!((m.len(), m[0].0, m[0].1[0], m[5].0, m[5].1[0]), (6, 8, 1, 8, 0));
        assert_eq!(m[1], (3, vec![0, 1, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(m[2].1[..2], [1, 1]);
        assert_eq!(m[3], (3, vec![0, 2, 0, 0, 0, 0, 0, 0x0f, 0xa0, 100, 0, 0, 0]));
    }
    #[test]
    fn the_orb_confirms_with_a_short_report() {
        let (mut l, sent, _) = lamp(false, 0);
        l.set(&Light { effect: Effect::Cycle, ..RED }, false).unwrap();
        l.set(&RED, true).unwrap();
        assert!(!l.release().unwrap());
        let m: Vec<_> = sent.lock().unwrap().iter().map(|m| (m[3] >> 4, m[4], m[5], m[16])).collect();
        // Only a light that stays is stored.
        assert_eq!(m, [(1, 0, 3, 1), (1, 1, 3, 1), (1, 0, 1, 0), (1, 1, 1, 0)]);
    }
    #[test]
    fn other_models_are_found_by_what_they_can_do() {
        let any = |headset| {
            let mut answers = VecDeque::from([
                // Name: where it is, how long it is, and its text.
                vec![2], vec![4], b"G915".to_vec(),
            ]);
            answers.extend(if headset { vec![vec![5]] } else { vec![vec![0], vec![0]] });
            // No mouse lights, newer lights, wireless.
            answers.extend([vec![0], vec![7], vec![8]]);
            // Newer lights again, one zone with one effect, then the end of the list.
            answers.extend([vec![7], vec![0xff, 0xff, 1], vec![0, 0, 0, 1], vec![9, 9]]);
            struct List(VecDeque<Vec<u8>>, Vec<u8>);
            impl Wire for List {
                fn write(&mut self, m: &[u8]) -> Result<()> {
                    self.1 = vec![0; 20];
                    self.1[..4].copy_from_slice(&m[..4]);
                    let a = self.0.pop_front().unwrap_or_default();
                    self.1[4..4 + a.len()].copy_from_slice(&a);
                    Ok(())
                }
                fn read(&mut self, _: Duration) -> Result<Vec<u8>> {
                    Ok(std::mem::take(&mut self.1))
                }
            }
            Lamp::any(Box::new(List(answers, vec![])), 1).unwrap()
        };
        let (mut l, name) = any(false).unwrap();
        assert_eq!((name.as_str(), l.index, l.zones.len(), l.wireless), ("G915", 7, 1, Some(8)));
        l.watch(&[0x11, 1, 8, 0, 1, 1]);
        assert!(l.returned().unwrap() && !l.returned().unwrap());
        assert!(any(true).is_none());
    }
    #[test]
    fn asks_again_when_nothing_came() {
        lamp(true, 1);
    }
    #[test]
    fn notices_other_programs() {
        let (mut l, _, replies) = lamp(false, 0);
        l.set(&RED, false).unwrap();
        assert!(!l.touched().unwrap());
        // A question is no change, and neither is a change of another device.
        replies.lock().unwrap().extend([vec![0x11, 255, 7, 0x0b, 0, 0], vec![0x10, 1, 7, 0x1b, 0, 0, 0]]);
        assert!(!l.touched().unwrap());
        replies.lock().unwrap().push_back(vec![0x10, 255, 7, 0x1b, 0, 0, 0]);
        assert!(l.touched().unwrap());
        assert!(!l.touched().unwrap());
    }
}
