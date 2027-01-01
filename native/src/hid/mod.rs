//! Talking to headsets over USB HID.
#[cfg(debug_assertions)]
pub mod demo;
pub mod hyperx;
pub mod inzone;
pub mod gear;
pub mod onboard;
pub mod pair;
pub mod lamps;
pub mod logitech;
pub mod registry;

use crate::model::{DeviceSettings, EqState, Light};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum HidError {
    /// The receiver is gone or refused the transfer.
    Lost(String),
    /// Nothing answered; usually the headset is switched off.
    Timeout,
    /// The headset answered with an error code.
    Device(u8),
    Unsupported,
}

impl std::fmt::Display for HidError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Lost(e) => write!(f, "Lost contact with the receiver ({e})"),
            Self::Timeout => f.write_str("The headset did not answer"),
            Self::Device(c) => write!(f, "The headset refused the command (code {c})"),
            Self::Unsupported => f.write_str("This headset does not have that control"),
        }
    }
}

pub type Result<T> = std::result::Result<T, HidError>;

/// One opened HID interface. Byte 0 is always the report ID.
pub trait Transport: Send {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    /// The next input report, or an empty vector if none came in time.
    fn read(&mut self, timeout: Duration) -> Result<Vec<u8>>;
    fn send_feature(&mut self, data: &[u8]) -> Result<()>;
    fn get_input(&mut self, report: u8, len: usize) -> Result<Vec<u8>>;
}

/// Throw away reports that were waiting before a new request.
fn drain(t: &mut dyn Transport) -> Result<()> {
    for _ in 0..64 {
        if t.read(Duration::ZERO)?.is_empty() {
            break;
        }
    }
    Ok(())
}

/// Read until `pick` accepts a report. Reports meant for other programs are skipped.
fn wait_for<T>(
    t: &mut dyn Transport,
    timeout: Duration,
    mut pick: impl FnMut(&[u8]) -> Option<Result<T>>,
) -> Result<T> {
    let end = Instant::now() + timeout;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let report = t.read(left)?;
        if report.is_empty() {
            return Err(HidError::Timeout);
        }
        if let Some(r) = pick(&report) {
            return r;
        }
        if left.is_zero() {
            return Err(HidError::Timeout);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sidetone {
    #[default]
    None,
    OnOff,
    Levels,
}

/// The controls a headset really has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Caps {
    pub battery: bool,
    pub sidetone: Sidetone,
    pub auto_off: bool,
    pub eq: bool,
    pub light: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Status {
    /// The headset itself answers, not just its receiver.
    pub online: bool,
    pub battery: Option<u8>,
    pub charging: bool,
}

pub trait Headset: Send {
    fn name(&self) -> &str;
    /// Stable name for saving settings, the same for every unit of a model.
    fn key(&self) -> &str;
    /// Path of the HID interface, to notice when it is unplugged.
    fn path(&self) -> &str;
    fn caps(&self) -> Caps;
    fn poll(&mut self) -> Result<Status>;
    /// What the headset currently has stored, as far as it can be read.
    fn read_current(&mut self) -> DeviceSettings {
        DeviceSettings::default()
    }
    fn set_sidetone(&mut self, _percent: u8) -> Result<()> {
        Err(HidError::Unsupported)
    }
    /// Minutes until the headset turns itself off, 0 for never.
    fn set_auto_off(&mut self, _minutes: u16) -> Result<()> {
        Err(HidError::Unsupported)
    }
    fn set_eq(&mut self, _eq: &EqState) -> Result<()> {
        Err(HidError::Unsupported)
    }
    fn set_light(&mut self, _light: &Light) -> Result<()> {
        Err(HidError::Unsupported)
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::{collections::VecDeque, sync::{Arc, Mutex}};

    type Answer = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    /// A pretend headset: `answer` turns each written report into replies.
    pub struct Fake {
        pub sent: Arc<Mutex<Vec<Vec<u8>>>>,
        queue: VecDeque<Vec<u8>>,
        answer: Answer,
    }

    impl Fake {
        pub fn new(answer: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static) -> (Self, Arc<Mutex<Vec<Vec<u8>>>>) {
            let sent = Arc::new(Mutex::new(vec![]));
            (Fake { sent: sent.clone(), queue: VecDeque::new(), answer: Box::new(answer) }, sent)
        }
    }

    impl Transport for Fake {
        fn write(&mut self, d: &[u8]) -> Result<()> {
            self.sent.lock().unwrap().push(d.to_vec());
            self.queue.extend((self.answer)(d));
            Ok(())
        }
        fn read(&mut self, _: Duration) -> Result<Vec<u8>> {
            Ok(self.queue.pop_front().unwrap_or_default())
        }
        fn send_feature(&mut self, d: &[u8]) -> Result<()> {
            self.write(d)
        }
        fn get_input(&mut self, _: u8, _: usize) -> Result<Vec<u8>> {
            self.read(Duration::ZERO)
        }
    }
}
