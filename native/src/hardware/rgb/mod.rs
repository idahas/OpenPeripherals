//! The lights of keyboards, mice, motherboards, fans and more, set directly over USB. No other
//! program is needed. A device is only written to once a light was chosen for it or for the desk.
pub mod drivers;
pub mod razer;

use crate::{
    hid::lamps::Lamp,
    model::{Effect, Light},
};
use drivers::{Driver, Family};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::{
    collections::BTreeMap,
    ffi::CString,
    time::{Duration, Instant},
};

pub type Result<T> = std::result::Result<T, String>;
pub type Color = [u8; 3];

/// What Windows says about one report door of a device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub vendor: u16,
    pub product: u16,
    pub interface: i32,
    pub page: u16,
    pub usage: u16,
    pub name: String,
    pub path: CString,
}

impl From<&DeviceInfo> for Info {
    fn from(d: &DeviceInfo) -> Self {
        Info {
            vendor: d.vendor_id(),
            product: d.product_id(),
            interface: d.interface_number(),
            page: d.usage_page(),
            usage: d.usage(),
            name: d.product_string().unwrap_or_default().trim().to_string(),
            path: d.path().to_owned(),
        }
    }
}

/// One thing to do for a device. Byte 0 is always the number of the report.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Write(Vec<u8>),
    Feature(Vec<u8>),
    /// Written, and the answer waited for this many milliseconds. It only sets the pace.
    Ask(Vec<u8>, u64),
    Pause(u64),
}

pub trait Port: Send {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    fn feature(&mut self, data: &[u8]) -> Result<()>;
    /// The next report, or nothing.
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>>;
    fn get_feature(&mut self, report: u8, size: usize) -> Result<Vec<u8>>;
    fn descriptor(&mut self) -> Result<Vec<u8>>;
    fn product(&self) -> u16;
}

struct Usb(HidDevice, u16);

fn text(e: hidapi::HidError) -> String {
    e.to_string()
}

impl Port for Usb {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.0.write(data).map(|_| ()).map_err(text)
    }
    fn feature(&mut self, data: &[u8]) -> Result<()> {
        self.0.send_feature_report(data).map_err(text)
    }
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>> {
        let mut r = vec![0u8; 1024];
        let n = self.0.read_timeout(&mut r, wait.as_millis() as i32).map_err(text)?;
        r.truncate(n);
        Ok(r)
    }
    fn get_feature(&mut self, report: u8, size: usize) -> Result<Vec<u8>> {
        let mut r = vec![0u8; size];
        r[0] = report;
        let n = self.0.get_feature_report(&mut r).map_err(text)?;
        r.truncate(n);
        Ok(r)
    }
    fn descriptor(&mut self) -> Result<Vec<u8>> {
        let mut r = vec![0u8; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
        let n = self.0.get_report_descriptor(&mut r).map_err(text)?;
        r.truncate(n);
        Ok(r)
    }
    fn product(&self) -> u16 {
        self.1
    }
}

fn run(port: &mut dyn Port, steps: &[Step]) -> Result<()> {
    for s in steps {
        match s {
            Step::Write(d) => port.write(d)?,
            Step::Feature(d) => port.feature(d)?,
            Step::Ask(d, wait) => {
                port.write(d)?;
                port.read(Duration::from_millis(*wait))?;
            }
            Step::Pause(ms) => std::thread::sleep(Duration::from_millis(*ms)),
        }
    }
    Ok(())
}

// ---------- Pictures ----------

fn scale(c: Color, level: f32) -> Color {
    c.map(|v| (v as f32 * level.clamp(0., 1.)).round() as u8)
}

/// A place on the colour wheel, from 0 to 1.
fn wheel(at: f32) -> Color {
    let h = at.rem_euclid(1.) * 6.;
    let up = ((h % 1.) * 255.).round() as u8;
    match h as u8 {
        0 => [255, up, 0],
        1 => [255 - up, 255, 0],
        2 => [0, 255, up],
        3 => [0, 255 - up, 255],
        4 => [up, 0, 255],
        _ => [255, 0, 255 - up],
    }
}

/// What `n` lights show after `t` seconds.
pub fn picture(light: &Light, t: f32, n: usize) -> Vec<Color> {
    let level = light.brightness.min(100) as f32 / 100.;
    let turn = t / (light.period_ms.max(200) as f32 / 1000.);
    match light.effect {
        Effect::Solid => vec![scale(light.color, level); n],
        Effect::Breathing => vec![scale(light.color, level * (0.5 - 0.5 * (turn * std::f32::consts::TAU).cos())); n],
        // All colours at once run through a device with several lights.
        Effect::Cycle => (0..n).map(|i| scale(wheel(turn + if n > 3 { i as f32 / n as f32 } else { 0. }), level)).collect(),
        Effect::Off => vec![[0; 3]; n],
    }
}

fn moves(light: &Light) -> bool {
    matches!(light.effect, Effect::Breathing | Effect::Cycle)
}

// ---------- One device ----------

/// Some devices fall back to their own light when they hear nothing for a while.
const REMIND: Duration = Duration::from_secs(4);
/// How often to hear whether a wireless device is back.
const LISTEN: Duration = Duration::from_secs(2);
/// How long to leave a device alone that did not answer.
const REST: Duration = Duration::from_secs(20);

enum Hand {
    Canvas(Box<dyn Port>, Box<dyn Driver>),
    Lamp(Lamp),
}

struct Unit {
    name: String,
    info: Info,
    hand: Hand,
    own: Option<Light>,
    painted: Option<Light>,
    begun: bool,
    since: Instant,
    next: Instant,
    /// The light on the device.
    shown: Option<Light>,
    /// The device gave no answer and is looked for again.
    lost: bool,
    /// The lights rest for now.
    dark: bool,
}

impl Unit {
    fn new(name: String, info: Info, hand: Hand) -> Unit {
        let now = Instant::now();
        Unit { name, info, hand, own: None, painted: None, begun: false, since: now, next: now, shown: None, lost: false, dark: false }
    }
    fn wish(&self) -> Option<Light> {
        // What the app never touched stays as it is.
        self.painted.or(self.own).map(|l| if self.dark { Light::DARK } else { l })
    }
    /// Shows a light of the app, or still has to give it back.
    fn active(&self) -> bool {
        !self.lost && (self.begun || self.wish().is_some())
    }
    fn step(&mut self, now: Instant) -> Result<()> {
        let wish = self.wish();
        let fresh = wish != self.shown;
        match (&mut self.hand, wish) {
            (Hand::Lamp(l), Some(light)) => {
                let back = l.returned()?;
                if back || !self.begun {
                    l.take(true);
                }
                if back {
                    // The older ones are asked again by themselves.
                    l.release()?;
                }
                if fresh || back || !self.begun {
                    // Nothing is stored, the app is there to repeat it.
                    l.set(&light, true)?;
                }
                self.next = now + LISTEN;
            }
            (Hand::Lamp(l), None) => {
                l.take(false);
                l.release()?;
            }
            (Hand::Canvas(port, driver), Some(light)) => {
                if !self.begun {
                    run(port.as_mut(), &driver.begin())?;
                }
                if fresh && !self.shown.is_some_and(|s| s.effect == light.effect) {
                    self.since = now;
                }
                let colors = picture(&light, (now - self.since).as_secs_f32(), driver.leds().max(1));
                run(port.as_mut(), &driver.frame(&colors))?;
                self.next = Instant::now() + if moves(&light) { driver.gap() } else { REMIND };
            }
            (Hand::Canvas(port, driver), None) => run(port.as_mut(), &driver.end())?,
        }
        self.begun = wish.is_some();
        self.shown = wish;
        Ok(())
    }
    /// A changed light waits until the device can take the next picture.
    fn hurry(&mut self, now: Instant) {
        let gap = match &self.hand {
            Hand::Canvas(_, d) => d.gap(),
            Hand::Lamp(_) => Duration::from_millis(60),
        };
        self.next = self.next.min(now + if self.begun { gap / 2 } else { Duration::ZERO });
    }
}

// ---------- All of them ----------

/// A door that was looked at and has no lights, or none that answer now.
struct Shut {
    path: CString,
    again: Option<Instant>,
}

/// Every device with lights that has no page of its own elsewhere in the app.
#[derive(Default)]
pub struct Rig {
    api: Option<HidApi>,
    units: BTreeMap<String, Unit>,
    shut: Vec<Shut>,
    /// The light each device was given, also while it is away.
    own: BTreeMap<String, Light>,
    desk: Option<(Light, Vec<String>)>,
    /// How bright each device shows it, in percent.
    levels: BTreeMap<String, u8>,
    dark: bool,
}

/// A device that answers. `home`: the USB device it is a part of.
#[derive(Clone, Debug)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub home: Option<String>,
}

/// The same place in the computer, without the number of the door.
fn place(path: &str) -> String {
    let mut parts = path.split('#');
    let (_, _, at) = (parts.next(), parts.next(), parts.next().unwrap_or_default());
    at.rsplit_once('&').map_or(at, |p| p.0).to_lowercase()
}

/// The doors to try, one for each device. The open standard gives way to a driver for the model.
pub fn candidates(list: &[Info]) -> Vec<(Family, String, Info)> {
    let mut out: Vec<(Family, String, Info)> = vec![];
    for d in list {
        let Some((family, name)) = drivers::claim(d) else { continue };
        let twice = |o: &(Family, String, Info)| {
            (o.2.vendor, o.2.product) == (d.vendor, d.product) && o.0 == family && place(&o.2.path.to_string_lossy()) == place(&d.path.to_string_lossy())
        };
        if !out.iter().any(twice) {
            out.push((family, name, d.clone()));
        }
    }
    let model: Vec<_> = out.iter().filter(|o| o.0 != Family::LampArray).map(|o| (o.2.vendor, o.2.product)).collect();
    out.retain(|o| o.0 != Family::LampArray || !model.contains(&(o.2.vendor, o.2.product)));
    out.sort_by(|a, b| a.2.path.cmp(&b.2.path));
    out
}

impl Rig {
    /// Look for devices that came or went. True if the list has changed.
    pub fn scan(&mut self) -> bool {
        match &mut self.api {
            Some(api) => {
                if api.refresh_devices().is_err() {
                    return false;
                }
            }
            None => self.api = HidApi::new().ok(),
        }
        let Some(api) = &self.api else { return false };
        let list: Vec<Info> = api.device_list().map(Info::from).collect();
        let before: Vec<String> = self.units.keys().cloned().collect();
        self.units.retain(|_, u| !u.lost && list.iter().any(|d| d.path == u.info.path));
        let now = Instant::now();
        self.shut.retain(|s| list.iter().any(|d| d.path == s.path) && s.again.is_none_or(|t| t > now));
        for (family, name, info) in candidates(&list) {
            if self.units.values().any(|u| u.info.path == info.path) || self.shut.iter().any(|s| s.path == info.path) {
                continue;
            }
            match open(api, family, &info) {
                Ok(Some((hand, own_name))) => {
                    let id = (1..).map(|n| format!("rgb:{:04x}:{:04x}:{n}", info.vendor, info.product)).find(|id| !self.units.contains_key(id)).unwrap();
                    self.units.insert(id, Unit::new(own_name.unwrap_or(name), info, hand));
                }
                Ok(None) => self.shut.push(Shut { path: info.path, again: None }),
                Err(_) => self.shut.push(Shut { path: info.path, again: Some(now + REST) }),
            }
        }
        self.spread();
        before != self.units.keys().cloned().collect::<Vec<_>>()
    }

    pub fn list(&self) -> Vec<Found> {
        let home = |u: &Unit| crate::discovery::parent_id(&u.info.path.to_string_lossy());
        self.units.iter().filter(|(_, u)| !u.lost).map(|(id, u)| Found { id: id.clone(), name: u.name.clone(), home: home(u) }).collect()
    }

    /// Everything that could have lights, also what does not answer.
    pub fn seen(&self) -> Vec<(Family, String, Info)> {
        self.api.as_ref().map_or(vec![], |a| candidates(&a.device_list().map(Info::from).collect::<Vec<_>>()))
    }

    /// Whether a device is there that did not answer yet.
    pub fn retry(&self) -> bool {
        self.shut.iter().any(|s| s.again.is_some())
    }

    /// The devices may have forgotten what the app told them.
    pub fn renew(&mut self) {
        for u in self.units.values_mut() {
            (u.begun, u.next) = (false, Instant::now());
        }
    }

    /// The light of one device, or its own again.
    pub fn choose(&mut self, id: &str, light: Option<Light>) {
        match light {
            Some(l) => self.own.insert(id.into(), l),
            None => self.own.remove(id),
        };
        if let Some((_, not)) = self.desk.as_mut().filter(|d| !d.1.iter().any(|n| n == id)) {
            not.push(id.into());
        }
        self.spread();
    }

    /// One light for all but some.
    pub fn paint(&mut self, light: Option<Light>, not: Vec<String>) {
        self.desk = light.map(|l| (l, not));
        self.spread();
    }

    /// A colour for this moment, for all but some.
    pub fn pulse(&mut self, color: Color, not: Vec<String>) {
        self.desk = Some((Light { color, effect: Effect::Solid, brightness: 100, ..Light::default() }, not));
        self.spread();
    }

    pub fn dim(&mut self, levels: BTreeMap<String, u8>) {
        self.levels = levels;
        self.spread();
    }

    /// Every light of the app off, or as it was again.
    pub fn dark(&mut self, on: bool) {
        self.dark = on;
        self.spread();
    }

    fn spread(&mut self) {
        let now = Instant::now();
        for (id, u) in &mut self.units {
            let before = u.wish();
            u.dark = self.dark;
            u.own = self.own.get(id).copied();
            u.painted = self.desk.as_ref().filter(|(_, not)| !not.contains(id)).map(|d| {
                let level = self.levels.get(id).copied().unwrap_or(100).min(100) as u16;
                Light { brightness: (d.0.brightness as u16 * level / 100) as u8, ..d.0 }
            });
            if u.wish() != before {
                u.hurry(now);
            }
        }
    }

    /// Show every picture that is due. Says how long nothing is to be done, and whether a device
    /// did not answer.
    pub fn step(&mut self) -> (Duration, bool) {
        let mut lost = false;
        for u in self.units.values_mut() {
            let now = Instant::now();
            if u.active() && u.next <= now && u.step(now).is_err() {
                (u.lost, lost) = (true, true);
            }
        }
        let now = Instant::now();
        let rest = self.units.values().filter(|u| u.active()).map(|u| u.next.saturating_duration_since(now)).min();
        (rest.unwrap_or(Duration::from_secs(3600)), lost)
    }

    /// The app ends. A still colour stays, but nobody moves the others any more.
    pub fn rest(&mut self) {
        for u in self.units.values_mut().filter(|u| u.begun && !u.lost && u.shown.is_some_and(|l| moves(&l))) {
            if matches!(u.hand, Hand::Canvas(..)) {
                (u.own, u.painted) = (None, None);
                let _ = u.step(Instant::now());
            }
        }
    }

    #[cfg(debug_assertions)]
    pub fn pretend() -> Vec<Found> {
        [("rgb:1532:0241:1", "Razer BlackWidow 2019"), ("rgb:0b05:18f3:1", "ASUS Aura motherboard")].map(|(id, name)| Found { id: id.into(), name: name.into(), home: None }).into()
    }
}

/// `None`: these lights belong to another page of the app.
fn open(api: &HidApi, family: Family, info: &Info) -> Result<Option<(Hand, Option<String>)>> {
    if family == Family::Logitech {
        let twin = |d: &Info| {
            (d.vendor, d.product, d.page, d.usage) == (info.vendor, info.product, info.page, info.usage - 1)
                && place(&d.path.to_string_lossy()) == place(&info.path.to_string_lossy())
        };
        let short = api.device_list().map(Info::from).find(twin).map(|d| d.path);
        return Ok(Lamp::open_any(api, &info.path, short.as_deref(), info.name.to_lowercase().contains("receiver"))?.map(|(l, name)| (Hand::Lamp(l), Some(name))));
    }
    let mut port: Box<dyn Port> = Box::new(Usb(api.open_path(&info.path).map_err(text)?, info.product));
    let driver = drivers::open(family, port.as_mut())?;
    Ok(Some((Hand::Canvas(port, driver), None)))
}

#[cfg(test)]
mod tests;
