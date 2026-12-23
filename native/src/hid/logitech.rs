//! Logitech headsets, over HID++ 2.0.
//!
//! The G733 commands follow g733-control and oma-logitech (both MIT, see THIRD_PARTY.md).
use super::{Caps, Headset, HidError, Result, Sidetone, Status, Transport, drain, wait_for};
use crate::{
    eq,
    model::{DeviceSettings, Effect, EqState, FREQS, Light},
};
use std::{collections::HashMap, time::Duration};

pub const VENDOR: u16 = 0x046d;
pub const USAGE_PAGE: u16 = 0xff43;
pub const G733: [u16; 3] = [0x0ab5, 0x0afe, 0x0b1f];

const LONG: u8 = 0x11;
/// Headsets answer on the receiver's "direct" index.
const INDEX: u8 = 0xff;
const TIMEOUT: Duration = Duration::from_millis(800);

const LEDS: u16 = 0x8070;
const SIDETONE: u16 = 0x8300;
const EQUALIZER: u16 = 0x8310;
const ADC: u16 = 0x1f20;
const UNIFIED_BATTERY: u16 = 0x1004;
const BATTERY_LEVEL: u16 = 0x1000;

/// HID++ 2.0 requests on one interface.
struct HidPp {
    t: Box<dyn Transport>,
    /// Marks our requests so replies to other programs are not mistaken for ours.
    software: u8,
    /// Feature ID to (index, version). `None` means the headset said it has no such feature.
    features: HashMap<u16, Option<(u8, u8)>>,
}

impl HidPp {
    fn request(&mut self, index: u8, function: u8, params: &[u8]) -> Result<[u8; 16]> {
        drain(&mut *self.t)?;
        let tag = function << 4 | self.software;
        let mut msg = [0u8; 20];
        msg[..4].copy_from_slice(&[LONG, INDEX, index, tag]);
        msg[4..4 + params.len()].copy_from_slice(params);
        self.t.write(&msg)?;
        wait_for(&mut *self.t, TIMEOUT, |r| {
            if r.len() < 6 || !matches!(r[0], 0x10 | 0x11) || r[1] != INDEX {
                return None;
            }
            if matches!(r[2], 0xff | 0x8f) {
                return (r[3] == index && r[4] == tag).then_some(Err(HidError::Device(r[5])));
            }
            (r[2] == index && r[3] == tag).then(|| {
                let mut out = [0u8; 16];
                let n = (r.len() - 4).min(16);
                out[..n].copy_from_slice(&r[4..4 + n]);
                Ok(out)
            })
        })
    }

    fn feature(&mut self, id: u16) -> Result<(u8, u8)> {
        if let Some(known) = self.features.get(&id) {
            return known.ok_or(HidError::Unsupported);
        }
        let [hi, lo] = id.to_be_bytes();
        let r = self.request(0, 0, &[hi, lo])?;
        let found = (r[0] != 0).then_some((r[0], r[2]));
        self.features.insert(id, found);
        found.ok_or(HidError::Unsupported)
    }

    fn call(&mut self, id: u16, function: u8, params: &[u8]) -> Result<[u8; 16]> {
        let (index, _) = self.feature(id)?;
        self.request(index, function, params)
    }

    /// Like `feature`, but "no such feature" is an answer and not an error.
    fn has(&mut self, id: u16) -> Result<Option<u8>> {
        match self.feature(id) {
            Ok((_, version)) => Ok(Some(version)),
            // Any other error means the headset is off or busy, and says nothing about the feature.
            Err(HidError::Unsupported) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

struct Zone {
    index: u8,
    /// Effect ID and the slot it has in this zone.
    effects: Vec<(u16, u8)>,
}

pub struct Logitech {
    pp: HidPp,
    name: String,
    key: String,
    path: String,
    caps: Caps,
    /// Features have been read from the headset, not assumed.
    known: bool,
    zones: Option<Vec<Zone>>,
    bands: Option<Vec<f32>>,
}

/// Battery voltage to percent for the G633/G733 family.
pub fn percent(mv: u16) -> u8 {
    const CURVE: [(i32, i32); 8] =
        [(4100, 100), (3950, 80), (3850, 60), (3750, 40), (3650, 20), (3500, 10), (3300, 5), (3150, 0)];
    let mv = mv as i32;
    if mv >= CURVE[0].0 {
        return 100;
    }
    CURVE
        .windows(2)
        .find(|w| mv >= w[1].0)
        .map_or(0, |w| (w[1].1 + (mv - w[1].0) * (w[0].1 - w[1].1) / (w[0].0 - w[1].0)) as u8)
}

pub(crate) fn effect_id(e: Effect) -> u16 {
    match e {
        Effect::Off => 0x0000,
        Effect::Solid => 0x0001,
        Effect::Cycle => 0x0003,
        Effect::Breathing => 0x000a,
    }
}

/// The ten effect bytes of "set zone effect".
pub fn light_bytes(l: &Light) -> [u8; 10] {
    let [r, g, b] = l.color;
    let bright = l.brightness.min(100);
    let [hi, lo] = l.period_ms.max(500).to_be_bytes();
    match l.effect {
        Effect::Off => [0; 10],
        Effect::Solid => {
            let s = |v: u8| ((v as u16 * bright as u16 + 50) / 100) as u8;
            [s(r), s(g), s(b), 0, 0, 0, 0, 0, 0, 0]
        }
        Effect::Breathing => [r, g, b, hi, lo, 0, bright, 0, 0, 0],
        Effect::Cycle => [0, 0, 0, 0, 0, hi, lo, bright, 0, 0],
    }
}

impl Logitech {
    pub fn new(t: Box<dyn Transport>, product: u16, name: &str, path: &str) -> Self {
        let g733 = G733.contains(&product);
        Logitech {
            pp: HidPp { t, software: (std::process::id() % 15) as u8 + 1, features: HashMap::new() },
            name: if g733 { "Logitech G733".into() } else { name.into() },
            key: if g733 { "logitech-g733".into() } else { format!("logitech-{product:04x}") },
            path: path.into(),
            // What every G733 has, for while it is switched off.
            caps: if g733 {
                Caps { battery: true, sidetone: Sidetone::Levels, auto_off: false, eq: true, light: true }
            } else {
                Caps::default()
            },
            known: false,
            zones: None,
            bands: None,
        }
    }

    /// True for a headset. Logitech keyboards and mice use the same protocol.
    pub fn is_headset(&self) -> bool {
        self.key == "logitech-g733" || self.caps.sidetone != Sidetone::None
    }

    fn discover(&mut self) -> Result<()> {
        let p = &mut self.pp;
        let adc = p.has(ADC)?;
        let battery = adc.is_some() || p.has(UNIFIED_BATTERY)?.is_some() || p.has(BATTERY_LEVEL)?.is_some();
        self.caps = Caps {
            battery,
            sidetone: if p.has(SIDETONE)?.is_some() { Sidetone::Levels } else { Sidetone::None },
            auto_off: adc.is_some_and(|v| v >= 2),
            eq: p.has(EQUALIZER)?.is_some(),
            light: p.has(LEDS)?.is_some(),
        };
        self.known = true;
        Ok(())
    }

    fn zones(&mut self) -> Result<&[Zone]> {
        if self.zones.is_none() {
            let count = self.pp.call(LEDS, 0, &[])?[0].min(8);
            let mut zones = vec![];
            for z in 0..count {
                let info = self.pp.call(LEDS, 1, &[z, 0xff, 0])?;
                let mut effects = vec![];
                for slot in 0..info[3].min(16) {
                    let e = self.pp.call(LEDS, 2, &[z, slot, 0])?;
                    effects.push((u16::from_be_bytes([e[2], e[3]]), slot));
                }
                zones.push(Zone { index: z, effects });
            }
            self.zones = Some(zones);
        }
        Ok(self.zones.as_deref().unwrap_or_default())
    }

    fn bands(&mut self) -> Result<Vec<f32>> {
        if let Some(b) = &self.bands {
            return Ok(b.clone());
        }
        let count = self.pp.call(EQUALIZER, 0, &[])?[0].min(15) as usize;
        let mut bands = vec![];
        while bands.len() < count {
            let r = self.pp.call(EQUALIZER, 1, &[bands.len() as u8])?;
            for pair in r[1..15].chunks(2).take(count - bands.len()) {
                bands.push(u16::from_be_bytes([pair[0], pair[1]]).max(20) as f32);
            }
        }
        self.bands = Some(bands.clone());
        Ok(bands)
    }

    /// Gains stored in the headset.
    pub fn gains(&mut self) -> Result<Vec<i8>> {
        let n = self.bands()?.len();
        let r = self.pp.call(EQUALIZER, 2, &[0])?;
        Ok(r[..n.min(16)].iter().map(|&g| g as i8).collect())
    }
}

impl Headset for Logitech {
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
        self.caps
    }

    fn poll(&mut self) -> Result<Status> {
        let off = Status::default();
        if !self.known {
            match self.discover() {
                Ok(()) => {}
                Err(HidError::Timeout | HidError::Device(_)) => return Ok(off),
                Err(e) => return Err(e),
            }
        }
        let p = &mut self.pp;
        let answer = if p.has(ADC)?.is_some() {
            p.call(ADC, 0, &[]).map(|r| {
                let mv = u16::from_be_bytes([r[0], r[1]]);
                let online = r[2] & 1 != 0 && mv > 0;
                Status { online, battery: online.then(|| percent(mv)), charging: online && r[2] & 2 != 0 }
            })
        } else if p.has(UNIFIED_BATTERY)?.is_some() {
            p.call(UNIFIED_BATTERY, 1, &[])
                .map(|r| Status { online: true, battery: Some(r[0].min(100)), charging: matches!(r[2], 1 | 2) })
        } else if p.has(BATTERY_LEVEL)?.is_some() {
            p.call(BATTERY_LEVEL, 0, &[])
                .map(|r| Status { online: true, battery: Some(r[0].min(100)), charging: matches!(r[2], 1 | 2 | 4) })
        } else {
            p.request(0, 1, &[0, 0, 0x5a]).map(|_| Status { online: true, ..off })
        };
        match answer {
            Err(HidError::Timeout | HidError::Device(_)) => Ok(off),
            other => other,
        }
    }

    fn read_current(&mut self) -> DeviceSettings {
        let mut s = DeviceSettings::default();
        if self.caps.sidetone != Sidetone::None {
            s.sidetone = self.pp.call(SIDETONE, 0, &[]).ok().map(|r| r[0].min(100));
        }
        if self.caps.auto_off {
            s.auto_off = self.pp.call(ADC, 1, &[]).ok().map(|r| r[0] as u16);
        }
        if self.caps.eq
            && let (Ok(bands), Ok(gains)) = (self.bands(), self.gains())
            && bands == FREQS
        {
            let mut g = [0f32; 10];
            g.iter_mut().zip(&gains).for_each(|(g, &v)| *g = v as f32);
            let name = crate::model::BUILT_IN.iter().find(|(_, b)| *b == g).map_or("From headset", |b| b.0);
            let mut eq = EqState { output: crate::model::Output::Headset, ..EqState::from_gains(name, &g) };
            eq.sanitize();
            s.eq = Some(eq);
        }
        s
    }

    fn set_sidetone(&mut self, percent: u8) -> Result<()> {
        self.pp.call(SIDETONE, 1, &[percent.min(100)]).map(|_| ())
    }

    fn set_auto_off(&mut self, minutes: u16) -> Result<()> {
        if !self.caps.auto_off {
            return Err(HidError::Unsupported);
        }
        self.pp.call(ADC, 2, &[minutes.min(255) as u8]).map(|_| ())
    }

    /// The G733 only accepts writes to permanent memory, so equal gains are not written again.
    fn set_eq(&mut self, e: &EqState) -> Result<()> {
        let bands = self.bands()?;
        let gains = eq::gains_at(e, &bands);
        if self.gains().is_ok_and(|g| g == gains) {
            return Ok(());
        }
        let mut params = vec![0x02];
        params.extend(gains.iter().map(|&g| g as u8));
        self.pp.call(EQUALIZER, 3, &params).map(|_| ())
    }

    /// Lighting goes to the headset's working memory only; the app sends it again on reconnect.
    fn set_light(&mut self, l: &Light) -> Result<()> {
        let id = effect_id(l.effect);
        let targets: Vec<(u8, u8)> = self
            .zones()?
            .iter()
            .filter_map(|z| Some((z.index, z.effects.iter().find(|e| e.0 == id)?.1)))
            .collect();
        if targets.is_empty() {
            return Err(HidError::Unsupported);
        }
        for (zone, slot) in targets {
            let mut params = [0u8; 13];
            params[..2].copy_from_slice(&[zone, slot]);
            params[2..12].copy_from_slice(&light_bytes(l));
            self.pp.call(LEDS, 3, &params)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::Fake;
    use super::*;
    use crate::model::Output;
    use std::sync::{Arc, Mutex};

    /// Behaves like the G733 described in oma-logitech's protocol notes.
    fn g733(gains: [i8; 10]) -> (Logitech, Arc<Mutex<Vec<Vec<u8>>>>) {
        let mut stored = gains;
        let (fake, sent) = Fake::new(move |m| {
            let reply = |p: &[u8]| {
                let mut r = vec![0u8; 20];
                r[..4].copy_from_slice(&m[..4]);
                r[4..4 + p.len()].copy_from_slice(p);
                r
            };
            let answer = match (m[2], m[3] >> 4) {
                (0, 0) => match u16::from_be_bytes([m[4], m[5]]) {
                    LEDS => reply(&[4, 0, 1]),
                    EQUALIZER => reply(&[6, 0, 1]),
                    SIDETONE => reply(&[7, 0, 0]),
                    ADC => reply(&[8, 0, 1]),
                    _ => reply(&[0]),
                },
                (4, 0) => reply(&[2]),
                (4, 1) => reply(&[m[4], 0, 2 - m[4], 4]),
                (4, 2) => reply(&[m[4], m[5], 0, [0, 1, 0x0a, 3][m[5] as usize]]),
                (6, 0) => reply(&[10, 12, 1]),
                (6, 1) => {
                    let start = m[4] as usize;
                    let mut p = vec![start as u8];
                    FREQS.iter().skip(start).take(7).for_each(|&f| p.extend((f as u16).to_be_bytes()));
                    reply(&p)
                }
                (6, 2) => reply(&stored.map(|g| g as u8)),
                (6, 3) => {
                    assert_eq!(m[4], 2, "only permanent memory is accepted");
                    (0..10).for_each(|i| stored[i] = m[5 + i] as i8);
                    reply(&[])
                }
                (7, 0) => reply(&[35]),
                (8, 0) => reply(&[0x0e, 0x97, 0x01]),
                _ => reply(&[]),
            };
            // A volume key, then a reply to another program, then ours.
            let mut other = answer.clone();
            other[3] = (m[3] & 0xf0) | ((m[3] & 0x0f) % 15 + 1);
            other[4..].fill(0x77);
            vec![vec![0x01, 0x02], other, answer]
        });
        (Logitech::new(Box::new(fake), 0x0ab5, "x", "p"), sent)
    }

    #[test]
    fn battery_curve() {
        for (mv, pct) in [(5000, 100), (4100, 100), (3750, 40), (3735, 37), (3650, 20), (3150, 0), (0, 0)] {
            assert_eq!(percent(mv), pct, "{mv}");
        }
    }

    #[test]
    fn breathing_matches_the_captured_packet() {
        let l = Light { color: [0, 0xb6, 0xff], effect: Effect::Breathing, brightness: 100, period_ms: 4000 };
        assert_eq!(light_bytes(&l), [0x00, 0xb6, 0xff, 0x0f, 0xa0, 0x00, 0x64, 0, 0, 0]);
        let solid = Light { color: [200, 100, 0], effect: Effect::Solid, brightness: 50, ..l };
        assert_eq!(light_bytes(&solid)[..3], [100, 50, 0]);
    }

    #[test]
    fn reads_status_and_controls_while_ignoring_other_programs() {
        let (mut h, _) = g733([0; 10]);
        assert_eq!(h.poll(), Ok(Status { online: true, battery: Some(37), charging: false }));
        assert_eq!(
            h.caps(),
            Caps { battery: true, sidetone: Sidetone::Levels, auto_off: false, eq: true, light: true }
        );
        let now = h.read_current();
        assert_eq!((now.sidetone, now.auto_off), (Some(35), None));
        let eq = now.eq.unwrap();
        assert_eq!((eq.preset.as_str(), eq.output), ("Flat", Output::Headset));
    }

    #[test]
    fn eq_is_written_once_and_only_when_different() {
        let (mut h, sent) = g733([0; 10]);
        h.poll().unwrap();
        let e = EqState::from_gains("x", &[-5., -4., -2., 0., 1., 2., 4., 6., 4., 2.]);
        h.set_eq(&e).unwrap();
        h.set_eq(&e).unwrap();
        let writes: Vec<_> = sent.lock().unwrap().iter().filter(|m| m[2] == 6 && m[3] >> 4 == 3).cloned().collect();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0][4..15], [2, 0xfb, 0xfc, 0xfe, 0, 1, 2, 4, 6, 4, 2]);
    }

    #[test]
    fn lighting_goes_to_every_zone_without_being_stored() {
        let (mut h, sent) = g733([0; 10]);
        h.poll().unwrap();
        h.set_light(&Light { color: [1, 2, 3], ..Light::default() }).unwrap();
        let writes: Vec<_> = sent.lock().unwrap().iter().filter(|m| m[2] == 4 && m[3] >> 4 == 3).cloned().collect();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0][4..17], [0, 2, 1, 2, 3, 0x0f, 0xa0, 0, 100, 0, 0, 0, 0]);
        assert_eq!(writes[1][4], 1);
    }

    #[test]
    fn errors_and_silence() {
        let (fake, _) = Fake::new(|m| vec![vec![0x11, 0xff, 0xff, m[2], m[3], 5, 0]]);
        let mut h = Logitech::new(Box::new(fake), 0x0ab5, "x", "p");
        assert_eq!(h.pp.request(7, 1, &[1]), Err(HidError::Device(5)));
        assert_eq!(h.poll(), Ok(Status::default()), "an error from the receiver means off");
        assert!(h.caps().light && !h.known, "and the controls are read again later");
        let (fake, _) = Fake::new(|_| vec![]);
        let mut h = Logitech::new(Box::new(fake), 0x0ab5, "x", "p");
        assert_eq!(h.poll(), Ok(Status::default()), "a silent headset is off, not broken");
        assert!(h.caps().light, "the G733 keeps its pages while it is off");
    }
}
