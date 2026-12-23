//! HID++ long reports. Each Windows top-level collection has its own handle.
use hidapi::{DeviceInfo, HidDevice};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
pub type Result<T> = std::result::Result<T, String>;
pub struct Link {
    hid: HidDevice,
    slot: u8,
    tag: u8,
    features: HashMap<u16, u8>,
    notify: Option<(u8, bool)>,
    held: u16,
    pressed: u16,
    /// The buttons whose own action is off.
    silent: Vec<u8>,
    /// Nobody waits for an answer any more.
    stop: Arc<AtomicBool>,
    /// Only the last request, which gives the buttons back, is still made.
    closing: bool,
}
impl Link {
    fn new(hid: HidDevice, slot: u8, stop: Arc<AtomicBool>) -> Self {
        Self {
            hid,
            slot,
            stop,
            closing: false,
            tag: 0,
            features: HashMap::new(),
            notify: None,
            held: 0,
            pressed: 0,
            silent: vec![],
        }
    }
    fn request(&mut self, index: u8, function: u8, data: &[u8]) -> Result<[u8; 16]> {
        let stopped = |l: &Self| !l.closing && l.stop.load(Ordering::Relaxed);
        if stopped(self) {
            return Err("Stopped".into());
        }
        // The lights of the same device count from 8 on.
        self.tag = self.tag % 7 + 1;
        let tag = function << 4 | self.tag;
        let mut msg = [0u8; 20];
        msg[..4].copy_from_slice(&[0x11, self.slot, index, tag]);
        msg[4..4 + data.len()].copy_from_slice(data);
        self.hid.write(&msg).map_err(|e| e.to_string())?;
        let limit = Instant::now() + Duration::from_millis(if self.closing { 250 } else { 650 });
        while Instant::now() < limit && !stopped(self) {
            let mut r = [0; 64];
            let n = self
                .hid
                .read_timeout(&mut r, 80)
                .map_err(|e| e.to_string())?;
            if n < 6 || r[0] != 0x11 || r[1] != self.slot {
                continue;
            }
            self.event(&r[..n]);
            if r[2] == 0xff && r[3] == index && r[4] == tag {
                return Err(format!("HID++ error {}", r[5]));
            }
            if n >= 20 && r[2] == index && r[3] == tag {
                return Ok(r[4..20].try_into().unwrap());
            }
        }
        Err("No response from the device".into())
    }
    fn event(&mut self, r: &[u8]) {
        if let Some((index, headset)) = self.notify {
            if let Some(mask) = buttons(r, self.slot, index, headset) {
                self.pressed |= mask & !self.held;
                self.held = mask;
            }
        }
    }
    fn feature(&mut self, id: u16) -> Result<u8> {
        if let Some(&v) = self.features.get(&id) {
            return Ok(v);
        }
        let index = self.request(0, 0, &id.to_be_bytes())?[0];
        self.features.insert(id, index);
        Ok(index)
    }
    fn call(&mut self, id: u16, f: u8, p: &[u8]) -> Result<[u8; 16]> {
        let i = self.feature(id)?;
        if i == 0 {
            return Err("Unsupported feature".into());
        }
        self.request(i, f, p)
    }
    /// Every feature the firmware has, with its version. Reads only.
    pub fn list(&mut self) -> Result<Vec<(u16, u8)>> {
        let count = self.call(1, 0, &[])?[0];
        (0..=count).map(|i| self.call(1, 1, &[i]).map(|r| (be(&r), r[3]))).collect()
    }
    /// One question to a feature, for the diagnostic example.
    pub fn ask(&mut self, id: u16, f: u8, p: &[u8]) -> Result<[u8; 16]> {
        self.call(id, f, p)
    }
    pub fn name(&mut self) -> Result<String> {
        let len = self.call(5, 0, &[])?[0] as usize;
        let mut bytes = Vec::new();
        while bytes.len() < len.min(96) {
            bytes.extend_from_slice(&self.call(5, 1, &[bytes.len() as u8])?);
        }
        bytes.truncate(len);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}
fn candidates(d: &DeviceInfo) -> bool {
    d.vendor_id() == 0x046d
        && ((d.usage_page() == 0xff00 && d.usage() == 2)
            || (d.usage_page() == 0xff43 && super::logitech::G733.contains(&d.product_id())))
}

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

const DPI: u16 = 0x2201;
const EXT_DPI: u16 = 0x2202;
const RATE: u16 = 0x8060;
const EXT_RATE: u16 = 0x8061;
const GKEY: u16 = 0x8010;
const BUTTONS: u16 = 0x8110;
const MEMORY: u16 = 0x8100;
pub const HEADSET: &str = "logitech-g733";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub name: String,
    pub dpi: u16,
    pub steps: Vec<u16>,
    pub hz: u16,
    pub rates: Vec<u16>,
    pub battery: String,
    pub percent: Option<u8>,
    pub count: u8,
    /// Up and down apart from left and right, if the mouse can do that.
    pub y: Option<u16>,
    /// From how high it still sees the desk: 0 low, 1 medium, 2 high.
    pub lift: Option<u8>,
    /// It has a memory this app can write.
    pub memory: bool,
    /// The version of its firmware.
    pub firmware: String,
}

fn be(r: &[u8]) -> u16 {
    u16::from_be_bytes([r[0], r[1]])
}

fn steps(bytes: &[u8]) -> Vec<u16> {
    let mut list = Vec::new();
    let mut step = 0;
    for pair in bytes.chunks_exact(2) {
        let n = be(pair);
        if n == 0 {
            break;
        }
        if n >= 0xe000 {
            step = n & 0x1fff;
            if step == 0 || list.is_empty() {
                return vec![];
            }
        } else {
            if let Some(&last) = list.last() {
                if n <= last {
                    return vec![];
                }
                if step != 0 {
                    list.extend((last + 1..n).filter(|v| (v - last) % step == 0));
                }
            }
            list.push(n);
            step = 0;
        }
    }
    if step == 0 { list } else { vec![] }
}

fn rates(ext: bool, mask: u16) -> Vec<u16> {
    [125, 250, 500, 1000, 2000, 4000, 8000]
        .into_iter()
        .enumerate()
        .filter_map(|(i, hz)| {
            if !ext && hz > 1000 {
                return None;
            }
            let bit = if ext { i } else { 1000 / hz as usize - 1 };
            (mask & (1 << bit) != 0).then_some(hz)
        })
        .collect()
}
fn buttons(r: &[u8], slot: u8, index: u8, headset: bool) -> Option<u16> {
    if r.len() < 6 || r[..4] != [0x11, slot, index, 0] {
        return None;
    }
    Some(if headset {
        r[4] as u16 & 3
    } else {
        be(&r[4..]) & 0x7fc
    })
}
// Approximate discharge curve for mice reporting only millivolts (0x1001).
// Reference: Solaar hidpp20.py, estimate_battery_level_percentage.
fn estimate(mv: u16) -> u16 {
    const POINTS: [(u16, u16); 11] = [
        (3500, 0),
        (3671, 10),
        (3717, 20),
        (3751, 30),
        (3778, 40),
        (3811, 50),
        (3859, 60),
        (3922, 70),
        (3989, 80),
        (4067, 90),
        (4186, 100),
    ];
    for pair in POINTS.windows(2) {
        let [(a, p), (b, q)] = [pair[0], pair[1]];
        if mv <= b {
            return p + mv.saturating_sub(a) * (q - p) / (b - a);
        }
    }
    100
}

fn report_hz(ext: bool, code: u8) -> u16 {
    if ext {
        if code > 6 { 0 } else { 125 << code }
    } else {
        1000u16.checked_div(code as u16).unwrap_or(0)
    }
}

impl Link {
    fn battery(&mut self) -> Result<(Option<u8>, String)> {
        for id in [0x1004, 0x1000, 0x1001] {
            if self.feature(id)? == 0 {
                continue;
            }
            let r = self.call(id, if id == 0x1004 { 1 } else { 0 }, &[])?;
            if id == 0x1001 {
                let mv = be(&r);
                if !(2700..=4600).contains(&mv) {
                    continue;
                }
                let state = if r[2] & 0x80 != 0 {
                    "Charging"
                } else {
                    "Wireless"
                };
                return Ok((
                    Some(estimate(mv) as u8),
                    format!(
                        "≈{}%  ·  {state}  ·  {:.2} V",
                        estimate(mv),
                        mv as f32 / 1000.
                    ),
                ));
            }
            if r[0] <= 100 {
                let state = match r[2] {
                    1 | 2 => "Charging",
                    3 => "Full",
                    _ => "Battery",
                };
                return Ok((Some(r[0]), format!("{}%  ·  {state}", r[0])));
            }
        }
        Ok((None, "Battery unavailable".into()))
    }
    fn levels(&mut self) -> Result<Vec<u16>> {
        if self.feature(EXT_DPI)? == 0 {
            return Ok(steps(&self.call(DPI, 1, &[0])?[1..]));
        }
        let mut data = Vec::new();
        for page in 0..12 {
            let r = self.call(EXT_DPI, 2, &[0, 0, page])?;
            if r[..3] != [0, 0, page] {
                return Err("Unexpected DPI page".into());
            }
            data.extend_from_slice(&r[3..]);
            if data.chunks_exact(2).any(|p| be(p) == 0) {
                return Ok(steps(&data));
            }
        }
        Err("Incomplete DPI list".into())
    }
    fn dpi(&mut self) -> Result<u16> {
        let r = if self.feature(EXT_DPI)? != 0 {
            self.call(EXT_DPI, 5, &[0])?
        } else {
            self.call(DPI, 2, &[0])?
        };
        Ok(if be(&r[1..]) == 0 {
            be(&r[3..])
        } else {
            be(&r[1..])
        })
    }
    /// Up and down, and the height, of a mouse that knows them.
    fn axes(&mut self) -> Result<(Option<u16>, Option<u8>)> {
        if self.feature(EXT_DPI)? == 0 {
            return Ok((None, None));
        }
        let can = self.call(EXT_DPI, 1, &[0])?[2];
        let r = self.call(EXT_DPI, 5, &[0])?;
        let y = if be(&r[5..]) == 0 { be(&r[7..]) } else { be(&r[5..]) };
        Ok(((can & 1 != 0).then_some(y), (can & 2 != 0 && r[9] < 3).then_some(r[9])))
    }
    fn set_axes(&mut self, x: u16, y: u16, lift: Option<u8>) -> Result<()> {
        let old = self.call(EXT_DPI, 5, &[0])?;
        let ([a, b], [c, d]) = (x.to_be_bytes(), y.to_be_bytes());
        self.call(EXT_DPI, 6, &[0, a, b, c, d, lift.unwrap_or(old[9])])?;
        let now = self.axes()?;
        if self.dpi()? != x || now.0.is_some_and(|n| n != y) || lift.is_some() && now.1 != lift {
            return Err("Mouse did not retain the change.".into());
        }
        Ok(())
    }
    fn firmware(&mut self) -> String {
        // The entry that is running has type 0 and four letters before its number.
        let count = self.call(3, 0, &[]).map_or(0, |r| r[0].min(8));
        for i in 0..count {
            let Ok(r) = self.call(3, 1, &[i]) else { break };
            if r[0] & 15 == 0 {
                let prefix = String::from_utf8_lossy(&r[1..4]).trim_matches('\0').to_string();
                return format!("{prefix}{:02X}.{:02X}_B{:02X}{:02X}", r[4], r[5], r[6], r[7]);
            }
        }
        String::new()
    }
    /// Give the buttons back or take the own action of some of them away. The app still hears them.
    fn silence(&mut self, on: bool) -> Result<()> {
        let count = self.call(BUTTONS, 0, &[])?[0].min(16);
        let mut map = [0u8; 16];
        for b in 1..=count {
            if !on || !self.silent.contains(&b) || b < 3 {
                map[b as usize - 1] = b;
            }
        }
        self.call(BUTTONS, 4, &map)?;
        Ok(())
    }
    // ---------- The memory of the mouse ----------

    fn sector(&mut self, sector: u16) -> Result<Vec<u8>> {
        let [hi, lo] = sector.to_be_bytes();
        let mut all = vec![];
        for at in (0..super::onboard::SIZE - 15).step_by(16) {
            all.extend(self.call(MEMORY, 5, &[hi, lo, 0, at as u8])?);
        }
        // It answers only with 16 whole bytes, so the last ones overlap.
        let rest = super::onboard::SIZE - all.len();
        let last = self.call(MEMORY, 5, &[hi, lo, 0, (super::onboard::SIZE - 16) as u8])?;
        all.extend(&last[16 - rest..]);
        if !super::onboard::valid(&all) {
            return Err("The memory of the mouse could not be read. Nothing was changed.".into());
        }
        Ok(all)
    }
    /// The profile in use, if its kind is one this app knows.
    fn profile(&mut self) -> Result<u16> {
        let r = self.call(MEMORY, 0, &[])?;
        if !(1..=3).contains(&r[1]) || be(&r[7..]) as usize != super::onboard::SIZE {
            return Err("This mouse stores its profiles in a way the app does not know.".into());
        }
        let at = be(&self.call(MEMORY, 4, &[])?);
        // Sectors from 0x100 on are fixed ones of the maker.
        Ok(if (1..0x100).contains(&at) { at } else { 1 })
    }
    fn write_sector(&mut self, sector: u16, data: &[u8]) -> Result<()> {
        let [hi, lo] = sector.to_be_bytes();
        self.call(MEMORY, 6, &[hi, lo, 0, 0, 0, data.len() as u8])?;
        for part in data.chunks(16) {
            self.call(MEMORY, 7, part)?;
        }
        self.call(MEMORY, 8, &[])?;
        if self.sector(sector)? != data {
            return Err("The mouse did not keep what was written.".into());
        }
        // Loads it again.
        self.call(MEMORY, 3, &[hi, lo])?;
        Ok(())
    }
    /// Returns what was there before.
    fn store(&mut self, wish: &super::onboard::Wish) -> Result<Vec<u8>> {
        let at = self.profile()?;
        let old = self.sector(at)?;
        let new = super::onboard::edit(&old, wish).ok_or("The memory of this mouse looks different from what the app knows. Nothing was changed.")?;
        if let Err(e) = self.write_sector(at, &new) {
            // Better the old one than half of a new one.
            return Err(match self.write_sector(at, &old) {
                Ok(()) => format!("{e} Your old profile is back."),
                Err(_) => format!("{e} Unplug the mouse, plug it in and try again."),
            });
        }
        Ok(old)
    }

    fn hz(&mut self) -> Result<u16> {

        let ext = self.feature(EXT_RATE)? != 0;
        let code = if ext {
            self.call(EXT_RATE, 2, &[])?
        } else {
            self.call(RATE, 1, &[])?
        };
        Ok(report_hz(ext, code[0]))
    }
    fn change(&mut self, cmd: Command, state: &Reading) -> Result<()> {
        match cmd {
            Command::Dpi(n) if state.steps.contains(&n) => {
                let [hi, lo] = n.to_be_bytes();
                if self.feature(EXT_DPI)? != 0 {
                    let cap = self.call(EXT_DPI, 1, &[0])?[2];
                    let old = self.call(EXT_DPI, 5, &[0])?;
                    let (y1, y2) = if cap & 1 != 0 { (hi, lo) } else { (0, 0) };
                    self.call(EXT_DPI, 6, &[0, hi, lo, y1, y2, old[9]])?;
                } else {
                    self.call(DPI, 3, &[0, hi, lo])?;
                }
                if self.dpi()? != n {
                    return Err("Mouse did not retain the DPI change.".into());
                }
            }
            Command::Axes(x, y) if state.steps.contains(&x) && state.steps.contains(&y) && state.y.is_some() => self.set_axes(x, y, None)?,
            Command::Lift(n) if n < 3 && state.lift.is_some() => self.set_axes(state.dpi, state.y.unwrap_or(state.dpi), Some(n))?,
            Command::Rate(hz) if state.rates.contains(&hz) => {
                if self.feature(EXT_RATE)? != 0 {
                    self.call(EXT_RATE, 3, &[(hz / 125).ilog2() as u8])?;
                } else {
                    self.call(RATE, 2, &[(1000 / hz) as u8])?;
                }
                if self.hz()? != hz {
                    return Err("The onboard profile kept its polling rate.".into());
                }
            }
            _ => return Err("This setting is unavailable.".into()),
        }
        Ok(())
    }
    pub fn describe(&mut self, headset: bool) -> Result<Reading> {
        if headset {
            return Ok(Reading {
                name: "G733".into(),
                count: self.call(GKEY, 0, &[])?[0].min(2),
                ..Default::default()
            });
        }
        let name = self.name()?;
        if !name.to_ascii_uppercase().contains("G502") {
            return Err("Different receiver device".into());
        }
        let levels = self.levels()?;
        let ext = self.feature(EXT_RATE)? != 0;
        let mask = if ext {
            be(&self.call(EXT_RATE, 1, &[])?)
        } else {
            self.call(RATE, 0, &[])?[0] as u16
        };
        let (y, lift) = self.axes().unwrap_or_default();
        let count = self.call(BUTTONS, 0, &[]).map_or(0, |r| r[0].min(11));
        let (percent, battery) = self
            .battery()
            .unwrap_or_else(|_| (None, "Battery unavailable".into()));
        Ok(Reading {
            name,
            steps: levels,
            dpi: self.dpi()?,
            rates: rates(ext, mask),
            hz: self.hz()?,
            percent,
            battery,
            count,
            y,
            lift,
            memory: self.profile().is_ok(),
            firmware: self.firmware(),
        })
    }
    fn listen(&mut self, headset: bool, on: bool) -> Result<()> {
        let id = if headset { GKEY } else { BUTTONS };
        let idx = self.feature(id)?;
        if on {
            self.notify = Some((idx, headset));
        }
        if headset {
            self.call(id, 2, &[on as u8])?;
        } else {
            if self.silent.iter().any(|b| *b > 2) {
                self.silence(on)?;
            }
            self.call(id, if on { 1 } else { 2 }, &[])?;
        }
        if !on {
            self.notify = None;
            self.held = 0;
            self.pressed = 0;
        }
        Ok(())
    }
    fn read_events(&mut self) -> Result<()> {
        let mut buf = [0; 64];
        for _ in 0..64 {
            let n = self
                .hid
                .read_timeout(&mut buf, 0)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            self.event(&buf[..n]);
        }
        Ok(())
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        if let Some((_, headset)) = self.notify {
            self.closing = true;
            let _ = self.listen(headset, false);
        }
    }
}

pub fn connect(key: &str) -> Result<(Link, Reading)> {
    connect_until(key, &Arc::default())
}

fn connect_until(key: &str, stop: &Arc<AtomicBool>) -> Result<(Link, Reading)> {
    let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
    let headset = key == HEADSET;
    let devices: Vec<_> = api
        .device_list()
        .filter(|d| {
            candidates(d)
                && if headset {
                    d.usage_page() == 0xff43
                } else {
                    d.usage_page() == 0xff00
                        && crate::discovery::parent_id(&d.path().to_string_lossy()).as_deref()
                            == Some(key)
                }
        })
        .collect();
    if devices.len() != 1 {
        return Err("Waiting for one matching receiver".into());
    }
    let d = devices[0];
    let slots: &[u8] = if headset {
        &[255]
    } else if d
        .product_string()
        .unwrap_or_default()
        .to_lowercase()
        .contains("receiver")
    {
        &[1, 2]
    } else {
        &[255, 1]
    };
    for &slot in slots {
        let Ok(h) = api.open_path(d.path()) else {
            continue;
        };
        let mut link = Link::new(h, slot, stop.clone());
        if let Ok(state) = link.describe(headset) {
            return Ok((link, state));
        }
    }
    Err("Wake the device to connect".into())
}

pub enum Command {
    Dpi(u16),
    Rate(u16),
    /// Left and right, up and down.
    Axes(u16, u16),
    Lift(u8),
    /// These buttons no longer do what they do by themselves, as long as the app listens.
    Silence(Vec<u8>),
    /// Write into the memory of the mouse.
    Store(super::onboard::Wish),
    /// Put back what was there before.
    Restore(Vec<u8>),
    Listen(bool),
    Quit,
}
pub enum Event {
    Update(Reading),
    Offline(String),
    Pressed(u8),
    Released(u8),
    Error(String),
    Listening(bool),
    /// It is in the mouse. The old one, or None if that was put back.
    Stored(Option<Vec<u8>>),
}
pub struct Worker {
    tx: Sender<Command>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}
impl Worker {
    /// `before` is the retired worker of the same device: two at once would undo each other's work.
    pub fn start(
        key: String,
        on: bool,
        before: Option<thread::JoinHandle<()>>,
        emit: impl Fn(Event) + Send + 'static,
    ) -> Self {
        Self::spawn(before, move |rx, stop| run(&key, on, rx, stop, emit))
    }
    /// A device for trying the window without a real one.
    #[cfg(debug_assertions)]
    pub fn pretend(headset: bool, emit: impl Fn(Event) + Send + 'static) -> Self {
        Self::spawn(None, move |rx, _| {
            let mut state = if headset {
                Reading { name: "G733".into(), count: 2, ..Default::default() }
            } else {
                Reading {
                    name: "G502 LIGHTSPEED Wireless Gaming Mouse".into(),
                    dpi: 800,
                    steps: (1..=32).map(|i| i * 100).collect(),
                    hz: 1000,
                    rates: vec![125, 250, 500, 1000],
                    battery: "72%  ·  Battery".into(),
                    percent: Some(72),
                    count: 11,
                    y: Some(800),
                    lift: Some(1),
                    memory: true,
                    firmware: "BOT92.00_B0008".into(),
                }
            };
            loop {
                emit(Event::Update(state.clone()));
                match rx.recv_timeout(Duration::from_secs(5)) {
                    Ok(Command::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Ok(Command::Listen(on)) => emit(Event::Listening(on)),
                    Ok(Command::Dpi(v)) => (state.dpi, state.y) = (v, state.y.map(|_| v)),
                    Ok(Command::Axes(x, y)) => (state.dpi, state.y) = (x, Some(y)),
                    Ok(Command::Lift(n)) => state.lift = Some(n),
                    Ok(Command::Rate(v)) => state.hz = v,
                    _ => {}
                }
            }
        })
    }
    fn spawn(
        before: Option<thread::JoinHandle<()>>,
        work: impl FnOnce(Receiver<Command>, &Arc<AtomicBool>) + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::<AtomicBool>::default();
        let stopped = stop.clone();
        let handle = thread::spawn(move || {
            if let Some(before) = before {
                let _ = before.join();
            }
            if !stopped.load(Ordering::Relaxed) {
                work(rx, &stopped);
            }
        });
        Self {
            tx,
            stop,
            handle: Some(handle),
        }
    }
    fn quit(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.send(Command::Quit);
    }
    /// End it without waiting. It still gives the buttons back to the device.
    pub fn retire(mut self) -> Option<thread::JoinHandle<()>> {
        self.quit();
        self.handle.take()
    }
    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.quit();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Wait for retired workers, but not for long: one of them may talk to a device that is asleep.
pub fn finish(workers: Vec<thread::JoinHandle<()>>, limit: Duration) {
    let end = Instant::now() + limit;
    while workers.iter().any(|w| !w.is_finished()) && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
    }
}

const ASLEEP: &str = "Asleep. Move it to wake it up.";

fn run(key: &str, mut on: bool, rx: Receiver<Command>, stop: &Arc<AtomicBool>, emit: impl Fn(Event)) {
    let headset = key == HEADSET;
    let mut silent: Vec<u8> = vec![];
    loop {
        let result = connect_until(key, stop);
        if let Ok((mut link, mut state)) = result {
            emit(Event::Update(state.clone()));
            link.silent = silent.clone();
            let mut next = Instant::now() + Duration::from_secs(5);
            let mut last = Instant::now();
            let mut active = false;
            let mut down = 0u16;
            let mut armed = Instant::now();
            // A mouse that is not moved goes to sleep within seconds and answers nothing. It is
            // still there, so the line to it stays open: its next button press is not missed.
            let mut asleep: Option<Instant> = None;
            loop {
                if active != on {
                    if let Err(e) = link.listen(headset, on) {
                        emit(Event::Error(e));
                        break;
                    }
                    active = on;
                    // Some firmware sends held state when a subscription opens.
                    // Track it, but never turn an initial state into a mute toggle.
                    armed = Instant::now() + Duration::from_millis(400);
                    emit(Event::Listening(on));
                }
                let wait = Duration::from_millis(if active { 12 } else { 250 });
                match rx.recv_timeout(wait) {
                    Err(mpsc::RecvTimeoutError::Disconnected) | Ok(Command::Quit) => return,
                    Ok(Command::Listen(v)) => {
                        on = v;
                        continue;
                    }
                    Ok(Command::Silence(v)) => {
                        if silent != v {
                            silent = v;
                            // One that was silent and no longer is gets its action back as well.
                            link.silent = silent.clone();
                            if active && !headset {
                                let _ = link.silence(true);
                            }
                        }
                        continue;
                    }
                    Ok(Command::Store(wish)) => {
                        emit(match link.store(&wish) {
                            Ok(old) => Event::Stored(Some(old)),
                            Err(e) => Event::Error(e),
                        });
                        next = Instant::now();
                    }
                    Ok(Command::Restore(old)) => {
                        let done = if super::onboard::valid(&old) { link.profile().and_then(|at| link.write_sector(at, &old)) } else { Err("The saved copy is damaged.".into()) };
                        emit(match done {
                            Ok(()) => Event::Stored(None),
                            Err(e) => Event::Error(e),
                        });
                        next = Instant::now();
                    }
                    Ok(cmd) => {
                        if let Err(e) = link.change(cmd, &state) {
                            emit(Event::Error(e))
                        }
                        next = Instant::now();
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if active && link.read_events().is_err() {
                    break;
                }
                for bit in 0..11 {
                    if Instant::now() >= armed && link.pressed & (1 << bit) != 0 {
                        emit(Event::Pressed(bit + 1));
                        down |= 1 << bit;
                    }
                    if down & (1 << bit) != 0 && link.held & (1 << bit) == 0 {
                        emit(Event::Released(bit + 1));
                        down &= !(1 << bit);
                    }
                }
                if asleep.is_some() && link.pressed != 0 {
                    next = Instant::now();
                }
                link.pressed = 0;
                if Instant::now() >= next {
                    next = Instant::now() + Duration::from_secs(5);
                    if headset {
                        if link.call(GKEY, 0, &[]).is_err() {
                            break;
                        }
                    } else {
                        let (Ok(dpi), Ok(hz)) = (link.dpi(), link.hz()) else {
                            let since = *asleep.get_or_insert_with(|| {
                                emit(Event::Offline(ASLEEP.into()));
                                Instant::now()
                            });
                            if since.elapsed() > Duration::from_secs(60) {
                                break;
                            }
                            next = Instant::now() + Duration::from_millis(1200);
                            continue;
                        };
                        if asleep.take().is_some() {
                            // It may have forgotten who listens.
                            active = false;
                        }
                        state.dpi = dpi;
                        if state.y.is_some() || state.lift.is_some() {
                            (state.y, state.lift) = link.axes().unwrap_or((state.y, state.lift));
                        }
                        state.hz = hz;
                        if last.elapsed() >= Duration::from_secs(30) {
                            (state.percent, state.battery) = link
                                .battery()
                                .unwrap_or_else(|_| (None, "Battery unavailable".into()));
                            last = Instant::now();
                        }
                        emit(Event::Update(state.clone()));
                    }
                }
            }
            emit(Event::Offline(if headset { "Connection lost. Retrying…" } else { ASLEEP }.into()));
        } else if let Err(e) = result {
            emit(Event::Offline(e))
        }
        match rx.recv_timeout(Duration::from_secs(if headset { 4 } else { 2 })) {
            Ok(Command::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(Command::Listen(v)) => on = v,
            Ok(Command::Silence(v)) => silent = v,
            Ok(_) => emit(Event::Error("Device is offline".into())),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retiring_does_not_wait_and_the_next_worker_does() {
        let (say, heard) = mpsc::channel();
        let old = say.clone();
        // Slow to end, like a device that no longer answers.
        let slow = Worker::spawn(None, move |rx, _| {
            while !matches!(rx.recv(), Ok(Command::Quit) | Err(_)) {}
            thread::sleep(Duration::from_millis(300));
            old.send("old ended").unwrap();
        });
        thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        let handle = slow.retire();
        assert!(started.elapsed() < Duration::from_millis(100));
        let next = Worker::spawn(handle, move |_, _| say.send("new began").unwrap());
        assert_eq!(heard.recv().unwrap(), "old ended");
        assert_eq!(heard.recv().unwrap(), "new began");
        drop(next);
    }
    #[test]
    fn finishing_has_a_limit() {
        let stuck = Worker::spawn(None, |_, _| thread::sleep(Duration::from_secs(2)));
        thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        finish(stuck.retire().into_iter().collect(), Duration::from_millis(100));
        assert!(started.elapsed() < Duration::from_secs(1));
    }
    #[test]
    fn receiver_data() {
        assert_eq!(
            [estimate(3300), estimate(3887), estimate(4200)],
            [0, 64, 100]
        );
        let list = steps(&[0, 100, 0xe0, 50, 0x64, 0, 0, 0]);
        assert_eq!((list[0], list[8], list.last()), (100, 500, Some(&25600)));
        assert_eq!(rates(false, 0x8b), [125, 250, 500, 1000]);
        assert_eq!(rates(true, 15), rates(false, 0x8b));
        assert_eq!(report_hz(true, 3), 1000);
        assert_eq!(report_hz(false, 4), 250);
    }
    #[test]
    fn extended_steps() {
        let s = steps(&[0, 100, 0xe0, 1, 0, 200, 0xe0, 2, 1, 244, 0, 0]);
        assert!(s.contains(&199) && s.contains(&202) && !s.contains(&201));
    }
    #[test]
    fn masks() {
        assert_eq!(buttons(&[17, 255, 5, 0, 1, 0], 255, 5, true), Some(1));
        assert_eq!(buttons(&[17, 1, 10, 0, 1, 8], 1, 10, false), Some(264));
        assert_eq!(buttons(&[17, 1, 10, 1, 0, 8], 1, 10, false), None);
    }
}
