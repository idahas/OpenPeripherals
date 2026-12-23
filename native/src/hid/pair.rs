//! Lets a wireless mouse, keyboard or headset be paired with a receiver again. The receiver is only
//! told to listen for a new device, as the maker's own programs do. Nothing in it is changed
//! unless a device answers.
use hidapi::{HidApi, HidDevice};
use std::{
    ffi::CString,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};

const SECONDS: u8 = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Receiver {
    pub name: &'static str,
    pub path: CString,
    /// It keeps one device only, and forgets that for a new one.
    pub single: bool,
}

/// The receivers that listen to this command, by their USB number.
fn known(product: u16) -> Option<(&'static str, bool)> {
    match product {
        0xc52b | 0xc532 => Some(("Receiver for up to six devices", false)),
        0xc539 | 0xc53a | 0xc53d | 0xc53f | 0xc541 | 0xc545 | 0xc547 | 0xc54d => Some(("Wireless gaming receiver", true)),
        _ => None,
    }
}

pub fn list() -> Vec<Receiver> {
    let Ok(api) = HidApi::new() else { return vec![] };
    let mut all: Vec<Receiver> = vec![];
    for d in api.device_list().filter(|d| d.vendor_id() == 0x046d && d.usage_page() == 0xff00 && d.usage() == 1) {
        if let Some((name, single)) = known(d.product_id()) {
            all.push(Receiver { name, path: d.path().into(), single });
        }
    }
    all
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Said {
    /// The receiver listens, or no longer does. Then why, zero for no trouble.
    Listens(bool, u8),
    Joined,
    Refused,
}

fn understand(p: &[u8]) -> Option<Said> {
    match p {
        [0x10, 0xff, 0x4a, state, why, ..] => Some(Said::Listens(state & 1 == 1, *why)),
        // A link that is up. A device that was there before says the same when it wakes.
        [0x10 | 0x11, 1..=6, 0x41, _, info, ..] if info & 0x40 == 0 => Some(Said::Joined),
        [0x10, 0xff, 0x8f, 0x80, 0xb2, ..] => Some(Said::Refused),
        _ => None,
    }
}

fn send(h: &HidDevice, data: [u8; 7]) -> Result<(), String> {
    h.write(&data).map(|_| ()).map_err(|_| "The receiver does not answer. Plug it in again.".to_string())
}

/// Listen for half a minute. `Ok(false)`: nothing came.
pub fn run(r: &Receiver, stop: &AtomicBool) -> Result<bool, String> {
    let api = HidApi::new().map_err(|e| e.to_string())?;
    let h = api.open_path(&r.path).map_err(|_| "Another program holds the receiver. Close it and try again.".to_string())?;
    // It should tell what happens.
    send(&h, [0x10, 0xff, 0x80, 0x00, 0x00, 0x09, 0x00])?;
    send(&h, [0x10, 0xff, 0x80, 0xb2, 0x01, 0x00, SECONDS])?;
    let (mut open, mut joined) = (false, false);
    let end = Instant::now() + Duration::from_secs(u64::from(SECONDS) + 3);
    while Instant::now() < end && !stop.load(Relaxed) {
        let mut b = [0; 32];
        let n = h.read_timeout(&mut b, 200).map_err(|_| "The receiver was unplugged.".to_string())?;
        match understand(&b[..n]) {
            Some(Said::Refused) => return Err("This receiver does not take new devices this way. Use its maker's app.".into()),
            Some(Said::Listens(true, _)) => open = true,
            Some(Said::Joined) if open => joined = true,
            Some(Said::Listens(false, 0)) if open => return Ok(joined),
            Some(Said::Listens(false, 1)) => return Ok(joined),
            Some(Said::Listens(false, 2)) => return Err("This device does not fit this receiver.".into()),
            Some(Said::Listens(false, 3)) => return Err("The receiver has no free place left.".into()),
            _ => {}
        }
    }
    // Stop listening before the time is up.
    let _ = send(&h, [0x10, 0xff, 0x80, 0xb2, 0x02, 0x00, 0x00]);
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_receiver_is_understood() {
        assert_eq!(understand(&[0x10, 0xff, 0x4a, 1, 0, 0, 0]), Some(Said::Listens(true, 0)));
        assert_eq!(understand(&[0x10, 0xff, 0x4a, 0, 1, 0, 0]), Some(Said::Listens(false, 1)));
        assert_eq!(understand(&[0x10, 0x01, 0x41, 0x0c, 0x32, 0x7f, 0x40]), Some(Said::Joined));
        assert_eq!(understand(&[0x10, 0x01, 0x41, 0x0c, 0x72, 0x7f, 0x40]), None, "that one is out of reach");
        assert_eq!(understand(&[0x10, 0xff, 0x8f, 0x80, 0xb2, 0x03, 0]), Some(Said::Refused));
        assert_eq!(understand(&[]), None);
    }
}
