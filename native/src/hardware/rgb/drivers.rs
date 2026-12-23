//! The devices whose lights the app can set over USB, and what each wants to hear. A driver only
//! turns colours into reports. Nothing here is stored in a device: every light is one that passes.
//! Where each protocol comes from is listed in THIRD_PARTY.md.
use super::{Color, Info, Port, Result, Step, razer};
use std::time::Duration;
use Step::{Ask, Feature, Pause, Write};

pub trait Driver: Send {
    /// How many lights there are, at least one.
    fn leds(&self) -> usize;
    /// Take over from whatever the device shows by itself.
    fn begin(&self) -> Vec<Step> {
        vec![]
    }
    /// One picture. `colors` has a colour for every light.
    fn frame(&self, colors: &[Color]) -> Vec<Step>;
    /// Hand the lights back, if the device knows how.
    fn end(&self) -> Vec<Step> {
        vec![]
    }
    /// The least time between two pictures.
    fn gap(&self) -> Duration {
        Duration::from_millis(66)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Razer(&'static razer::Model),
    Steel(Steel),
    HyperX(HyperX),
    CorsairNode(u8),
    Aura { board: bool },
    Fusion,
    Polychrome,
    Nzxt { channels: u8, plus: bool },
    Via,
    /// The open standard, for whatever has no driver of its own.
    LampArray,
    /// HID++, which has effects of its own instead of pictures.
    Logitech,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steel {
    Rival100,
    Rival300,
    Rival3,
    Rival310,
    Rival5,
    Aerox3,
    Aerox5,
    /// The same mice without a cable: zones, and whether the report goes through the receiver.
    Aerox { zones: u8, air: bool },
    Qck,
    /// Direct command, a wake-up command, and the one that ends it.
    Apex { direct: u8, init: bool, end: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyperX {
    Haste,
    FpsPro,
    Surge,
    Origins,
    OriginsCore,
    Quadcast,
    Mat,
}

/// Which device this is. `None` for every report door that does not take lights.
pub fn claim(d: &Info) -> Option<(Family, String)> {
    let own = |f, name: &str| Some((f, name.to_string()));
    let page = |p, u| d.page == p && d.usage == u;
    match d.vendor {
        0x1532 => {
            let m = razer::MODELS.iter().find(|m| m.0 == d.product && (m.6 < 0 || m.6 == d.interface) && page(m.7, m.8))?;
            Some((Family::Razer(m), format!("Razer {}", m.1)))
        }
        0x1038 => {
            let (s, name) = steel(d)?;
            Some((Family::Steel(s), format!("SteelSeries {name}")))
        }
        0x0951 | 0x03f0 => {
            let (h, name) = hyperx(d)?;
            Some((Family::HyperX(h), format!("HyperX {name}")))
        }
        0x1b1c => {
            let (channels, name) = match d.product {
                0x0c1a => (1, "Lighting Node Core"),
                0x0c0b => (2, "Lighting Node Pro"),
                0x0c10 => (2, "Commander Pro"),
                0x0c1e => (1, "LS100"),
                0x0c23 => (2, "LT100"),
                0x1d00 => (2, "Obsidian 1000D"),
                0x1d04 => (2, "Spec Omega RGB"),
                _ => return standard(d),
            };
            Some((Family::CorsairNode(channels), format!("Corsair {name}")))
        }
        0x0b05 => match d.product {
            0x1867 | 0x1872 | 0x18a3 | 0x18a5 => own(Family::Aura { board: false }, "ASUS Aura headers"),
            0x1889 => own(Family::Aura { board: false }, "ASUS ROG Aura Terminal"),
            0x18f3 | 0x1939 | 0x1aa6 | 0x1bed => own(Family::Aura { board: true }, "ASUS Aura motherboard"),
            0x19af if page(0xff72, 0xa1) => own(Family::Aura { board: true }, "ASUS Aura motherboard"),
            _ => standard(d),
        },
        0x048d if matches!(d.product, 0x8297 | 0x8950 | 0x5702 | 0x5711) && page(0xff89, 0xcc) => own(Family::Fusion, "Gigabyte motherboard"),
        0x26ce => match d.product {
            0x01a2 => own(Family::Polychrome, "ASRock motherboard"),
            0x01a6 => own(Family::Polychrome, "ASRock DeskMini LED strip"),
            _ => standard(d),
        },
        0x1e71 => {
            let (channels, plus, name) = match d.product {
                0x2001 => (4, false, "Hue 2"),
                0x2002 => (2, false, "Hue 2 Ambient"),
                0x2005 | 0x200b => (2, false, "motherboard"),
                0x2006 | 0x200d | 0x200f => (2, false, "Smart Device V2"),
                0x2007 | 0x2014 => (3, false, "Kraken X3"),
                0x3012 => (2, false, "Kraken Elite 2024"),
                0x3014 => (1, true, "Kraken Plus 2024"),
                0x2009 | 0x2010 | 0x200e => (2, false, "RGB & Fan Controller"),
                0x2011 | 0x2019 | 0x2020 | 0x201f | 0x2022 => (6, false, "RGB & Fan Controller"),
                0x201b => (6, false, "B650E motherboard"),
                0x2012 | 0x2021 => (3, false, "RGB Controller"),
                _ => return standard(d),
            };
            Some((Family::Nzxt { channels, plus }, format!("NZXT {name}")))
        }
        0x046d => {
            // The headset, the G502 and the Yeti Orb have pages of their own.
            let door = page(0xff00, 2) || (d.page == 0xff43 && d.usage & 0xff == 2);
            let headset = d.name.to_lowercase().contains("headset");
            (door && !headset && !matches!(d.product, 0x0ad5 | 0x0ab5 | 0x0afe)).then(|| (Family::Logitech, d.name.clone()))
        }
        _ => standard(d),
    }
}

fn standard(d: &Info) -> Option<(Family, String)> {
    // The QK61 has a page of its own.
    if (d.vendor, d.product) == (0x2e3c, 0xc368) {
        return None;
    }
    let name = |fallback: &str| if d.name.is_empty() { fallback.to_string() } else { d.name.clone() };
    match (d.page, d.usage) {
        (0x59, 1) => Some((Family::LampArray, name("Lights"))),
        (0xff60, 0x61) => Some((Family::Via, name("Keyboard"))),
        _ => None,
    }
}

fn steel(d: &Info) -> Option<(Steel, &'static str)> {
    use Steel::*;
    let at = |i| d.interface == i;
    let vendor = |i| d.interface == i && d.page == 0xffc0 && d.usage == 1;
    let apex = Apex { direct: 0x3a, init: false, end: 0x3b };
    Some(match d.product {
        0x1702 | 0x170c | 0x1814 | 0x1816 | 0x1729 if at(0) => (Rival100, "Rival 100"),
        0x1710 | 0x1714 | 0x1394 | 0x1716 | 0x171a | 0x1392 | 0x1718 if at(0) => (Rival300, "Rival 300"),
        0x1824 | 0x184c if at(3) => (Rival3, "Rival 3"),
        0x1720 | 0x171e | 0x1736 if at(0) => (Rival310, "Rival 310"),
        0x1832 | 0x1834 if at(0) => (Rival310, "Sensei Ten"),
        0x1722 if at(0) => (Rival310, "Sensei 310"),
        0x183c if vendor(0) => (Rival5, "Rival 5"),
        0x1836 if vendor(3) => (Aerox3, "Aerox 3"),
        0x1850 if vendor(3) => (Aerox5, "Aerox 5"),
        0x1838 | 0x1878 | 0x1890 if vendor(3) => (Aerox { zones: 3, air: true }, "Aerox 3 Wireless"),
        0x183a | 0x187a if vendor(3) => (Aerox { zones: 3, air: false }, "Aerox 3 Wireless"),
        0x1852 | 0x185c | 0x1860 if vendor(3) => (Aerox { zones: 3, air: true }, "Aerox 5 Wireless"),
        0x1854 | 0x185e | 0x1862 if vendor(3) => (Aerox { zones: 3, air: false }, "Aerox 5 Wireless"),
        0x1858 if vendor(3) => (Aerox { zones: 3, air: true }, "Aerox 9 Wireless"),
        0x185a if vendor(3) => (Aerox { zones: 3, air: false }, "Aerox 9 Wireless"),
        0x150a | 0x150d | 0x151e | 0x1514 | 0x151c | 0x1516 | 0x1518 | 0x151a | 0x1520 if at(0) => (Qck, "QcK Prism"),
        0x161c if at(1) => (apex, "Apex 5"),
        0x1612 if at(1) => (apex, "Apex 7"),
        0x1618 if at(1) => (apex, "Apex 7 TKL"),
        0x1610 if at(1) => (apex, "Apex Pro"),
        0x1640 if at(1) => (apex, "Apex Pro Gen 3"),
        0x1628 if at(1) => (Apex { direct: 0x40, init: false, end: 0x3b }, "Apex Pro TKL 2023"),
        0x1630 | 0x1632 if vendor(3) => (Apex { direct: 0x61, init: true, end: 0x41 }, "Apex Pro TKL Wireless 2023"),
        0x1642 if at(1) => (Apex { direct: 0x40, init: true, end: 0x41 }, "Apex Pro TKL Gen 3"),
        0x1644 | 0x1646 if vendor(3) => (Apex { direct: 0x61, init: true, end: 0x41 }, "Apex Pro TKL Wireless Gen 3"),
        _ => return None,
    })
}

fn hyperx(d: &Info) -> Option<(HyperX, &'static str)> {
    use HyperX::*;
    let at = |i, page| d.interface == i && d.page == page;
    Some(match (d.vendor, d.product) {
        (0x0951, 0x1727) | (0x03f0, 0x0f8f) if at(3, 0xff90) => (Haste, "Pulsefire Haste"),
        (0x0951, 0x16d7) if at(1, 0xff01) => (FpsPro, "Pulsefire FPS Pro"),
        (0x0951, 0x16de) | (0x03f0, 0x0d8f) if at(1, 0xff01) => (FpsPro, "Pulsefire Core"),
        (0x0951, 0x16d3) | (0x03f0, 0x0490) if at(1, 0xff01) => (Surge, "Pulsefire Surge"),
        (0x0951, 0x16e5) if d.interface == 3 => (Origins, "Alloy Origins"),
        (0x03f0, 0x0591) if at(3, 0xff90) => (Origins, "Alloy Origins"),
        (0x0951, 0x16e6) | (0x03f0, 0x098f) if d.interface == 2 => (OriginsCore, "Alloy Origins Core"),
        (0x0951, 0x171f) | (0x03f0, 0x0f8b | 0x068c | 0x0294 | 0x028c | 0x048c | 0x0d8b) if d.interface == 0 => (Quadcast, "QuadCast S"),
        (0x03f0, 0x098c) if d.interface == 0 => (Quadcast, "DuoCast"),
        (0x0951, 0x1705) if d.interface == 0 => (Mat, "Fury Ultra"),
        (0x0951, 0x1741) | (0x03f0, 0x0f8d) if at(1, 0xff90) => (Mat, "Pulsefire Mat"),
        _ => return None,
    })
}

/// Ask the device what it has. Only questions, so that looking changes no light.
pub fn open(family: Family, port: &mut dyn Port) -> Result<Box<dyn Driver>> {
    Ok(match family {
        Family::Razer(m) => {
            let r = Razer(m);
            r.awake(port)?;
            Box::new(r)
        }
        Family::Steel(s) => Box::new(s),
        Family::HyperX(h) => Box::new(h),
        Family::CorsairNode(channels) => {
            ask(port, &pad(65, &[0, 2]), 200, |r| !r.is_empty())?;
            Box::new(CorsairNode { channels })
        }
        Family::Aura { board } => Box::new(Aura::read(board, port)?),
        Family::Fusion => Box::new(Fusion::read(port)?),
        Family::Polychrome => Box::new(Polychrome::read(port)?),
        Family::Nzxt { channels, plus } => Box::new(Nzxt::read(channels, plus, port)?),
        Family::Via => Box::new(Via::read(port)?),
        Family::LampArray => Box::new(LampArray::read(port)?),
        Family::Logitech => return Err("Not a picture device".into()),
    })
}

fn pad(size: usize, data: &[u8]) -> Vec<u8> {
    let mut p = data.to_vec();
    p.resize(size, 0);
    p
}

/// The first report that fits. Others may be on their way for another program.
fn ask(port: &mut dyn Port, question: &[u8], wait: u64, fits: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>> {
    // Old answers first.
    for _ in 0..16 {
        if port.read(Duration::ZERO)?.is_empty() {
            break;
        }
    }
    port.write(question)?;
    for _ in 0..8 {
        let r = port.read(Duration::from_millis(wait))?;
        if r.is_empty() {
            break;
        }
        if fits(&r) {
            return Ok(r);
        }
    }
    Err("No answer".into())
}

/// For devices with a single light.
fn one(colors: &[Color]) -> Color {
    colors.first().copied().unwrap_or_default()
}

// ---------- Razer ----------

struct Razer(&'static razer::Model);

impl Razer {
    fn report(&self, class: u8, id: u8, size: u8, args: &[u8]) -> Vec<u8> {
        let mut p = pad(91, &[0, 0, self.0.3, 0, 0, 0, size, class, id]);
        p[9..9 + args.len()].copy_from_slice(args);
        p[89] = p[3..89].iter().fold(0, |a, b| a ^ b);
        p
    }
    /// The firmware version. A receiver answers for a mouse that is off with an error.
    fn awake(&self, port: &mut dyn Port) -> Result<()> {
        port.feature(&self.report(0, 0x81, 2, &[]))?;
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(8));
            let r = port.get_feature(0, 91)?;
            if r.len() >= 9 && r[7..9] == [0, 0x81] {
                match r[1] {
                    2 => return Ok(()),
                    0 | 1 => {}
                    _ => break,
                }
            }
        }
        Err("The device is asleep or off".into())
    }
}

impl Driver for Razer {
    fn leds(&self) -> usize {
        self.0.4 as usize * self.0.5 as usize
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let cols = self.0.5;
        let mut steps = vec![];
        for (row, c) in colors.chunks(cols as usize).enumerate() {
            let rgb = c.concat();
            let (row, last, n) = (row as u8, cols - 1, rgb.len() as u8);
            let (id, class, size, head) = match self.0.2 {
                razer::Layout::Std => (0x0b, 3, n + 4, vec![0xff, row, 0, last]),
                razer::Layout::Ext => (3, 0x0f, n + 5, vec![0, 0, row, 0, last]),
                razer::Layout::Lin => (0x0c, 3, 0x32, vec![0, last]),
            };
            steps.push(Feature(self.report(class, id, size, &[head, rgb].concat())));
            steps.push(Pause(1));
        }
        steps.push(Feature(match self.0.2 {
            razer::Layout::Ext => self.report(0x0f, 2, 12, &[0, 0, 8]),
            _ => self.report(3, 0x0a, 2, &[5, 0]),
        }));
        steps
    }
    /// All colours in turn, which every model can do by itself.
    fn end(&self) -> Vec<Step> {
        vec![Feature(match self.0.2 {
            razer::Layout::Ext => self.report(0x0f, 2, 6, &[0, 0, 3]),
            _ => self.report(3, 0x0a, 1, &[4]),
        })]
    }
}

// ---------- SteelSeries ----------

/// The keys of an Apex keyboard, by their USB code.
fn apex_keys() -> impl Iterator<Item = u8> {
    (0x04..=0x30).chain(0x32..=0x52).chain([0x64]).chain(0xe0..=0xe7).chain([0xf0, 0x31]).chain(0x87..=0x8b).chain(0x53..=0x63).chain([0xfb])
}

impl Driver for Steel {
    fn leds(&self) -> usize {
        match self {
            Steel::Rival100 => 1,
            Steel::Rival300 | Steel::Rival310 | Steel::Qck => 2,
            Steel::Rival3 => 4,
            Steel::Rival5 => 10,
            Steel::Aerox3 | Steel::Aerox5 => 3,
            Steel::Aerox { zones, .. } => *zones as usize,
            Steel::Apex { .. } => apex_keys().count(),
        }
    }
    fn begin(&self) -> Vec<Step> {
        match *self {
            Steel::Rival100 => vec![Write(pad(10, &[0, 7, 0, 1]))],
            Steel::Rival300 => (1..=2).map(|z| Write(pad(10, &[0, 7, z, 1]))).collect(),
            Steel::Aerox3 | Steel::Aerox5 => vec![Feature(pad(65, &[0, 0x2d])), Write(pad(65, &[0, 0x23, 100]))],
            Steel::Aerox { air, .. } => vec![Feature(pad(64, &[0, 0x2d])), aerox(air, &[0x23, 10])],
            Steel::Rival5 => vec![Feature(pad(64, &[0, 0x23, 100]))],
            Steel::Apex { init: true, .. } => vec![Feature(pad(65, &[0, 0x4b]))],
            _ => vec![],
        }
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let zones = colors.iter().zip(0u8..);
        match *self {
            Steel::Rival100 => {
                let [r, g, b] = one(colors);
                vec![Write(pad(10, &[0, 5, 0, r, g, b]))]
            }
            Steel::Rival300 => zones.map(|(&[r, g, b], z)| Write(pad(10, &[0, 8, z + 1, r, g, b]))).collect(),
            Steel::Rival3 => zones.map(|(&[r, g, b], z)| Write(vec![0, 5, 0, z + 1, r, g, b, 100])).chain([Write(vec![0, 6, 0, 4])]).collect(),
            Steel::Rival310 => zones
                .map(|(c, z)| {
                    let mut p = pad(66, &[0, 0x5b, 0, z]);
                    (p[0x14], p[0x1c]) = (1, 1);
                    p[0x1d..0x20].copy_from_slice(c);
                    p[0x20..0x23].copy_from_slice(c);
                    Write(p)
                })
                .collect(),
            Steel::Rival5 => vec![Feature(pad(64, &[&[0, 0x21, 0xff, 3], colors.as_flattened()].concat()))],
            Steel::Aerox3 | Steel::Aerox5 => zones
                .flat_map(|(c, z)| {
                    let mut p = pad(65, &[0, 0x21, 1 << z]);
                    let at = 3 + z as usize * 3;
                    p[at..at + 3].copy_from_slice(c);
                    [Write(p), Pause(2)]
                })
                .collect(),
            Steel::Aerox { air, .. } => zones.map(|(&[r, g, b], z)| aerox(air, &[0x21, 1, z, r, g, b])).collect(),
            Steel::Qck => {
                let mut p = pad(525, &[0, 0x0e, 0, 2, 0, 0, 0, 0, 0xff, 0x32, 0xc8, 0, 0, 0, 1]);
                p[0x14..0x17].copy_from_slice(&[0xff, 0x32, 0xc8]);
                (p[0x19], p[0x1a], p[0x1c]) = (1, 1, 1);
                p[5..8].copy_from_slice(&colors[0]);
                p[0x11..0x14].copy_from_slice(&colors[1]);
                vec![Feature(p), Write(pad(65, &[0, 0x0d]))]
            }
            Steel::Apex { direct, .. } => {
                let mut p = vec![0, direct, colors.len() as u8];
                for (key, c) in apex_keys().zip(colors) {
                    p.push(key);
                    p.extend(c);
                }
                vec![Feature(pad(643, &p))]
            }
        }
    }
    fn end(&self) -> Vec<Step> {
        match *self {
            Steel::Rival3 => vec![Write(vec![0, 6, 0, 0])],
            Steel::Apex { end, .. } => vec![Write(pad(65, &[0, end]))],
            Steel::Aerox { air, .. } => vec![aerox(air, &[0x22, 0xff])],
            _ => vec![],
        }
    }
    fn gap(&self) -> Duration {
        Duration::from_millis(match self {
            Steel::Aerox { air: true, .. } | Steel::Qck => 100,
            _ => 66,
        })
    }
}

fn aerox(air: bool, data: &[u8]) -> Step {
    let mut p = pad(64, &[&[0], data].concat());
    if air {
        p[1] |= 0x40;
        return Ask(p, 40);
    }
    Write(p)
}

// ---------- HyperX ----------

impl Driver for HyperX {
    fn leds(&self) -> usize {
        match self {
            HyperX::Haste | HyperX::FpsPro => 1,
            HyperX::Surge => 33,
            HyperX::Origins => 144,
            HyperX::OriginsCore => 94,
            HyperX::Quadcast => 2,
            HyperX::Mat => 32,
        }
    }
    fn begin(&self) -> Vec<Step> {
        match self {
            HyperX::OriginsCore => vec![Write(pad(65, &[0, 0xa7, 0, 0, 1, 100]))],
            _ => vec![],
        }
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let four = |c: &[Color]| Feature(pad(65, &[vec![0], c.iter().flat_map(|c| [0x81, c[0], c[1], c[2]]).collect()].concat()));
        let start = |at: usize, n: u8| {
            let mut p = pad(65, &[0, 4, 0xf2]);
            p[at] = n;
            Feature(p)
        };
        match self {
            HyperX::Haste => {
                let [r, g, b] = one(colors);
                vec![start(8, 2), Feature(pad(65, &[0, 0x81, r, g, b, 0, 0, 0, 2]))]
            }
            HyperX::FpsPro => {
                let [r, g, b] = one(colors);
                vec![Feature(pad(264, &[7, 0x0a, r, g, b, 0, 0, 0, 0xa0]))]
            }
            HyperX::Surge => {
                let mut p = pad(264, &[7, 0x14, 0, 0xa0]);
                for (i, c) in colors[..32].iter().enumerate() {
                    for k in 0..3 {
                        p[8 + 32 * k + i] = c[k];
                    }
                }
                p[0x6c..0x6f].copy_from_slice(&colors[32]);
                vec![Feature(p)]
            }
            HyperX::Origins => [start(9, 9)].into_iter().chain(colors.chunks(16).map(four)).collect(),
            HyperX::OriginsCore => {
                // Green, red and blue apart, in blocks of twelve keys.
                let mut data = [0u8; 380];
                for (i, c) in colors.iter().enumerate() {
                    let at = i / 12 * 48 + (i / 6 & 1) * 8 + i % 6;
                    (data[at], data[at + 16], data[at + 32]) = (c[1], c[0], c[2]);
                }
                data.chunks(60).zip(0u8..).map(|(d, i)| Write(pad(65, &[&[0, 0xa2, i, 0, d.len() as u8], d].concat()))).collect()
            }
            HyperX::Quadcast => {
                let mut end = pad(65, &[0, 4, 0xf2]);
                end[9] = 1;
                vec![four(colors), Pause(15), Feature(end), Pause(15)]
            }
            HyperX::Mat => vec![start(9, 2), four(&colors[..16]), four(&colors[16..])],
        }
    }
}

// ---------- Corsair Lighting Node and Commander Pro ----------

/// Lights only. Fans, pumps and sensors of a Commander Pro are never spoken to.
struct CorsairNode {
    channels: u8,
}

/// The controller does not say how many lights hang on it. This is the most it takes.
const NODE: usize = 204;

fn node(data: &[u8]) -> Step {
    Ask(pad(65, &[&[0], data].concat()), 15)
}

impl Driver for CorsairNode {
    fn leds(&self) -> usize {
        NODE
    }
    fn begin(&self) -> Vec<Step> {
        (0..self.channels).map(|c| node(&[0x38, c, 2])).collect()
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let mut steps = vec![];
        for channel in 0..self.channels {
            for (i, part) in colors.chunks(50).enumerate() {
                for k in 0..3u8 {
                    let mut p = vec![0x32, channel, i as u8 * 50, part.len() as u8, k];
                    p.extend(part.iter().map(|c| c[k as usize]));
                    steps.push(node(&p));
                }
            }
        }
        steps.push(node(&[0x33, 0xff]));
        steps
    }
    fn end(&self) -> Vec<Step> {
        (0..self.channels).map(|c| node(&[0x38, c, 1])).chain([node(&[0x33, 0xff])]).collect()
    }
    fn gap(&self) -> Duration {
        Duration::from_millis(150)
    }
}

// ---------- ASUS Aura ----------

struct Aura {
    board: bool,
    /// Lights soldered to the board, and connectors for strips.
    fixed: u8,
    headers: u8,
    effects: Vec<u8>,
}

/// A strip does not say how long it is.
const STRIP: usize = 120;

impl Aura {
    fn read(board: bool, port: &mut dyn Port) -> Result<Aura> {
        let r = ask(port, &pad(65, &[0xec, 0xb0]), 300, |r| r.len() >= 34 && r[1] == 0x30)?;
        let at = |i: usize| r[4 + i];
        let (fixed, headers) = (if board { at(0x1b).min(100) } else { 0 }, at(2).min(8));
        if fixed == 0 && headers == 0 {
            return Err("No lights found".into());
        }
        let mut effects = vec![];
        for channel in 0..if board { 16 } else { 0 } {
            port.write(&pad(65, &[0xec, 0x31, channel]))?;
            let Ok(r) = ask(port, &pad(65, &[0xec, 0xb1]), 60, |r| r.len() > 3 && r[1..3] == [0x31, channel]) else { break };
            if r[3] == 0 {
                break;
            }
            effects.push(channel);
        }
        if effects.is_empty() && board {
            effects = (0..headers + (fixed > 0) as u8).collect();
        }
        Ok(Aura { board, fixed, headers, effects })
    }
}

fn aura(channel: u8, colors: &[Color]) -> Vec<Step> {
    let parts = colors.chunks(20).count();
    let part = |(i, c): (usize, &[Color])| {
        let last = if i + 1 == parts { 0x80 } else { 0 };
        Write(pad(65, &[&[0xec, 0x40, channel | last, i as u8 * 20, c.len() as u8], c.as_flattened()].concat()))
    };
    colors.chunks(20).enumerate().map(part).collect()
}

impl Driver for Aura {
    fn leds(&self) -> usize {
        if self.headers > 0 { STRIP } else { self.fixed as usize }
    }
    fn begin(&self) -> Vec<Step> {
        if self.board {
            let direct = |&c: &u8| Write(pad(65, &[0xec, 0x35, c, 0, 0, 0xff]));
            [Ask(pad(65, &[0xec, 0x52, 0x53, 0, 1]), 100), Pause(50)].into_iter().chain(self.effects.iter().map(direct)).collect()
        } else {
            (0..self.headers).map(|c| Write(pad(65, &[0xec, 0x3b, c, 0, 0xff]))).collect()
        }
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let fixed = if self.fixed > 0 { aura(4, &colors[..self.fixed as usize]) } else { vec![] };
        fixed.into_iter().chain((0..self.headers).flat_map(|h| aura(h, colors))).collect()
    }
    /// The rainbow the boards leave the factory with.
    fn end(&self) -> Vec<Step> {
        if self.board {
            self.effects.iter().map(|&c| Write(pad(65, &[0xec, 0x35, c, 0, 0, 5]))).collect()
        } else {
            (0..self.headers).map(|c| Write(pad(65, &[0xec, 0x3b, c, 0, 5]))).collect()
        }
    }
}

// ---------- Gigabyte RGB Fusion ----------

/// All places of the board show the same colour.
struct Fusion {
    new: bool,
    lamps: bool,
}

fn fusion(data: &[u8]) -> Step {
    Feature(pad(64, &[&[0xcc], data].concat()))
}

impl Fusion {
    fn read(port: &mut dyn Port) -> Result<Fusion> {
        port.feature(&pad(64, &[0xcc, 0x60]))?;
        let r = port.get_feature(0xcc, 64)?;
        if r.len() < 40 || r[0] != 0xcc {
            return Err("No answer".into());
        }
        Ok(Fusion { new: port.product() == 0x5711, lamps: r[11] & 2 != 0 })
    }
    fn apply(&self) -> Step {
        fusion(&[0x28, 0xff, if self.new { 7 } else { 0 }])
    }
    fn effect(&self, kind: u8, color: Color, period: u16, colors: u8) -> Step {
        let zones: u32 = if self.new { 0x7ff } else { 0xff };
        let mut p = pad(63, &[0x20]);
        p[1..5].copy_from_slice(&zones.to_le_bytes());
        (p[10], p[11]) = (kind, 255);
        let [r, g, b] = color;
        p[13..16].copy_from_slice(&[b, g, r]);
        p[21..23].copy_from_slice(&period.to_le_bytes());
        p[23..25].copy_from_slice(&period.saturating_sub(200).to_le_bytes());
        p[29] = colors;
        fusion(&p)
    }
}

impl Driver for Fusion {
    fn leds(&self) -> usize {
        1
    }
    fn begin(&self) -> Vec<Step> {
        let mut steps = if self.lamps { vec![fusion(&[0x48, 0])] } else { vec![] };
        steps.extend((0x20..=0x27).chain(if self.new { 0x90..=0x92 } else { 1..=0 }).map(|r| fusion(&[r])));
        steps.extend([self.apply(), fusion(&[0x31, 0]), fusion(&[0x32, 0]), Pause(50)]);
        steps
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        vec![self.effect(1, one(colors), 0, 0), self.apply()]
    }
    fn end(&self) -> Vec<Step> {
        vec![self.effect(4, [0; 3], 800, 7), self.apply()]
    }
    fn gap(&self) -> Duration {
        Duration::from_millis(100)
    }
}

// ---------- ASRock Polychrome ----------

/// Each place of the board, and whether its red and green are swapped.
struct Polychrome(Vec<(u8, bool)>);

impl Polychrome {
    fn read(port: &mut dyn Port) -> Result<Polychrome> {
        let mut table = |n| ask(port, &pad(65, &[0, 0x14, 0, n]), 200, |r| r.len() >= 12);
        let (sizes, swaps, present) = (table(2)?, table(3)?[4], table(1)?[4]);
        let zones: Vec<_> = (0..8u8).filter(|&z| sizes[4 + z as usize] != 0x1e && present >> z & 1 == 1).map(|z| (z, swaps >> z & 1 == 1)).collect();
        if zones.is_empty() { Err("No lights found".into()) } else { Ok(Polychrome(zones)) }
    }
    fn zone(&self, z: u8, mode: u8, first: u8, second: u8, blue: u8) -> Step {
        Ask(pad(65, &[0, 0x10, 0, z, mode, first, second, blue, 0xe0, 0xff]), 60)
    }
}

impl Driver for Polychrome {
    fn leds(&self) -> usize {
        self.0.len()
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let set = |(&(z, swap), &[r, g, b]): (&(u8, bool), &Color)| if swap { self.zone(z, 1, r, g, b) } else { self.zone(z, 1, g, r, b) };
        self.0.iter().zip(colors).map(set).collect()
    }
    fn end(&self) -> Vec<Step> {
        self.0.iter().map(|&(z, _)| self.zone(z, 0x0e, 0, 0, 0)).collect()
    }
    fn gap(&self) -> Duration {
        Duration::from_millis(150)
    }
}

// ---------- NZXT ----------

struct Nzxt {
    plus: bool,
    /// Lights on each channel.
    channels: Vec<u8>,
}

/// How many lights an accessory has, by the number it reports.
fn accessory(id: u8) -> u8 {
    match id {
        0x01 | 0x04 | 0x0a => 10,
        0x02 | 0x05 | 0x0b | 0x0c | 0x10 | 0x17..=0x19 => 8,
        0x06 => 6,
        0x08 => 14,
        0x09 => 15,
        0x11 => 1,
        0x13 | 0x14 => 18,
        0x15 | 0x16 => 20,
        0x1c => 16,
        0x1d..=0x1f | 0x2a => 24,
        _ => 0,
    }
}

impl Nzxt {
    fn read(channels: u8, plus: bool, port: &mut dyn Port) -> Result<Nzxt> {
        let r = ask(port, &pad(if plus { 512 } else { 64 }, &[0x20, 3]), 150, |r| r.len() >= 64 && r[..2] == [0x21, 3])?;
        let count = |c: usize| r.get(0x0f + 6 * c..0x15 + 6 * c).map_or(0, |ids| ids.iter().map(|&i| accessory(i)).fold(0, u8::saturating_add).min(40));
        let mut channels: Vec<u8> = (0..channels as usize).map(count).collect();
        if plus && channels == [0] {
            channels = vec![24];
        }
        if channels.iter().all(|&n| n == 0) { Err("Nothing is plugged in".into()) } else { Ok(Nzxt { plus, channels }) }
    }
}

impl Driver for Nzxt {
    fn leds(&self) -> usize {
        self.channels.iter().copied().max().unwrap_or(1) as usize
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let mut steps = vec![];
        for (c, &n) in self.channels.iter().enumerate().filter(|(_, n)| **n > 0) {
            let bit = 1u8 << c;
            let grb: Vec<u8> = colors[..n as usize].iter().flat_map(|&[r, g, b]| [g, r, b]).collect();
            if self.plus {
                steps.push(Ask(pad(512, &[&[0x26, 0x14, bit, bit], &grb[..]].concat()), 60));
                continue;
            }
            steps.extend(grb.chunks(60).zip(0u8..).map(|(d, i)| Write(pad(64, &[&[0x22, 0x10 | i, bit, 0], d].concat()))));
            steps.push(Write(pad(64, &[0x22, 0xa0, bit, 0, 1, 0, 0, 0x28, 0, 0, 0x80, 0, 0x32, 0, 0, 1])));
        }
        steps
    }
    fn gap(&self) -> Duration {
        Duration::from_millis(80)
    }
}

// ---------- VIA keyboards ----------

/// Keyboards with QMK firmware that VIA can set up. What they showed before is put back later.
struct Via {
    /// `None` before protocol 11, which knew only one kind of lights.
    channel: Option<u8>,
    before: [Vec<u8>; 3],
}

impl Via {
    fn packet(channel: Option<u8>, set: bool, what: u8, data: &[u8]) -> Vec<u8> {
        let head = match channel {
            Some(c) => vec![0, 8 - set as u8, c, what],
            // Brightness, effect and colour are 0x80, 0x81 and 0x83 there.
            None => vec![0, 8 - set as u8, 0x7f + what],
        };
        pad(33, &[head, data.to_vec()].concat())
    }
    fn read(port: &mut dyn Port) -> Result<Via> {
        let r = ask(port, &pad(33, &[0, 1]), 100, |r| r.len() >= 3 && r[0] == 1)?;
        let channels: &[Option<u8>] = match u16::from_be_bytes([r[1], r[2]]) {
            9 | 10 => &[None],
            11.. if r[1] == 0 => &[Some(3), Some(2)],
            _ => return Err("Unknown keyboard".into()),
        };
        for &channel in channels {
            let mut get = |what| {
                let q = Via::packet(channel, false, what, &[]);
                let head = if channel.is_some() { 3 } else { 2 };
                let r = ask(port, &q, 100, |r| r.len() > head + 1 && (r[0] == 0xff || r[..head] == q[1..1 + head]))?;
                // 0xff: there are no such lights.
                if r[0] == 0xff { Err(String::from("No lights found")) } else { Ok(r[head..head + 2].to_vec()) }
            };
            if let (Ok(a), Ok(b), Ok(c)) = (get(1), get(2), get(4)) {
                return Ok(Via { channel, before: [a[..1].to_vec(), b[..1].to_vec(), c] });
            }
        }
        Err("No lights found".into())
    }
    fn set(&self, what: u8, data: &[u8]) -> Step {
        Ask(Via::packet(self.channel, true, what, data), 40)
    }
}

/// Hue, saturation and value, each up to 255.
fn hsv([r, g, b]: Color) -> [u8; 3] {
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let max = r.max(g).max(b);
    let span = max - r.min(g).min(b);
    if span == 0. {
        return [0, 0, max as u8];
    }
    let h = if max == r { ((g - b) / span).rem_euclid(6.) } else if max == g { (b - r) / span + 2. } else { (r - g) / span + 4. };
    [((h * 256. / 6.).round() as u16 % 256) as u8, (span / max * 255.).round() as u8, max as u8]
}

impl Driver for Via {
    fn leds(&self) -> usize {
        1
    }
    /// One still colour is the first effect of all of them.
    fn begin(&self) -> Vec<Step> {
        vec![self.set(2, &[1])]
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let [h, s, v] = hsv(one(colors));
        vec![self.set(4, &[h, s]), self.set(1, &[v])]
    }
    fn end(&self) -> Vec<Step> {
        self.before.iter().zip([1, 2, 4]).map(|(d, what)| self.set(what, d)).collect()
    }
    fn gap(&self) -> Duration {
        Duration::from_millis(100)
    }
}

// ---------- HID LampArray ----------

/// The part of the HID standard for lights, which newer devices of many brands follow.
struct LampArray {
    count: u16,
    gap: u64,
    multi: u8,
    control: u8,
}

/// The number of the report with each usage of the lighting page.
fn lamp_reports(descriptor: &[u8]) -> Vec<(u16, u8)> {
    let (mut found, mut page, mut usage, mut open) = (vec![], 0u32, 0u32, vec![]);
    let mut i = 0;
    while i < descriptor.len() {
        let key = descriptor[i];
        if key == 0xfe {
            i += 3 + descriptor.get(i + 1).copied().unwrap_or(0) as usize;
            continue;
        }
        let size = [0, 1, 2, 4][(key & 3) as usize];
        let Some(data) = descriptor.get(i + 1..i + 1 + size) else { break };
        let value = data.iter().rev().fold(0u32, |a, &b| a << 8 | b as u32);
        match key & 0xfc {
            0x04 => page = value,
            0x08 => usage = if size == 4 { value } else { page << 16 | value },
            0xa0 => {
                open.push(usage);
                usage = 0;
            }
            0xc0 => {
                open.pop();
            }
            0x84 => {
                if let Some(u) = open.iter().rev().find(|u| **u >> 16 == 0x59) {
                    found.push((*u as u16, value as u8));
                }
            }
            _ => {}
        }
        i += 1 + size;
    }
    found
}

impl LampArray {
    fn read(port: &mut dyn Port) -> Result<LampArray> {
        let reports = lamp_reports(&port.descriptor()?);
        let id = |usage: u16| reports.iter().find(|r| r.0 == usage).map(|r| r.1).ok_or("No lights found");
        let (about, multi, control) = (id(2)?, id(0x50)?, id(0x70)?);
        let r = port.get_feature(about, 23)?;
        if r.len() < 23 {
            return Err("No answer".into());
        }
        let count = u16::from_le_bytes([r[1], r[2]]);
        let gap = u32::from_le_bytes([r[19], r[20], r[21], r[22]]) / 1000;
        if !(1..=2048).contains(&count) {
            return Err("No lights found".into());
        }
        // The device says how fast it can be, in microseconds.
        Ok(LampArray { count, gap: gap.clamp(50, 1000) as u64, multi, control })
    }
}

impl Driver for LampArray {
    fn leds(&self) -> usize {
        self.count as usize
    }
    fn begin(&self) -> Vec<Step> {
        vec![Feature(vec![self.control, 0])]
    }
    fn frame(&self, colors: &[Color]) -> Vec<Step> {
        let parts = colors.chunks(8).count();
        let part = |(i, c): (usize, &[Color])| {
            let mut p = pad(51, &[self.multi, c.len() as u8, (i + 1 == parts) as u8]);
            for (k, &[r, g, b]) in c.iter().enumerate() {
                p[3 + 2 * k..5 + 2 * k].copy_from_slice(&((i * 8 + k) as u16).to_le_bytes());
                p[19 + 4 * k..23 + 4 * k].copy_from_slice(&[r, g, b, 255]);
            }
            Feature(p)
        };
        colors.chunks(8).enumerate().map(part).collect()
    }
    fn end(&self) -> Vec<Step> {
        vec![Feature(vec![self.control, 1])]
    }
    fn gap(&self) -> Duration {
        Duration::from_millis(self.gap)
    }
}
