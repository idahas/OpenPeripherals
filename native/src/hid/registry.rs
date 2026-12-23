//! Finding a headset among the connected USB devices.
use super::{Caps, Headset, HidError, Result, Status, Transport, hyperx, logitech};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::time::Duration;

struct Usb(HidDevice);

fn lost(e: hidapi::HidError) -> HidError {
    HidError::Lost(e.to_string())
}

impl Transport for Usb {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.0.write(data).map(|_| ()).map_err(lost)
    }
    fn read(&mut self, timeout: Duration) -> Result<Vec<u8>> {
        let mut buf = [0u8; 256];
        let n = self.0.read_timeout(&mut buf, timeout.as_millis() as i32).map_err(lost)?;
        Ok(buf[..n].to_vec())
    }
    fn send_feature(&mut self, data: &[u8]) -> Result<()> {
        self.0.send_feature_report(data).map_err(lost)
    }
    fn get_input(&mut self, report: u8, len: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; len];
        buf[0] = report;
        let n = self.0.get_input_report(&mut buf).map_err(lost)?;
        buf.truncate(n);
        Ok(buf)
    }
}

/// A HyperX headset we recognise but have no commands for.
struct Plain {
    name: String,
    key: String,
    path: String,
}

impl Headset for Plain {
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
        Caps::default()
    }
    fn poll(&mut self) -> Result<Status> {
        Ok(Status { online: true, ..Status::default() })
    }
}

/// HyperX also makes keyboards, mice and microphones; only accept headset names.
fn is_hyperx_headset(vendor: u16, name: &str) -> bool {
    let n = name.to_lowercase();
    matches!(vendor, 0x03f0 | 0x0951) && n.contains("hyperx") && ["cloud", "headset", "stinger"].iter().any(|w| n.contains(w))
}

pub trait Finder: Send {
    /// The best connected headset. One that is switched on wins over one that is off.
    /// `skip` is a headset already in use, which is not touched.
    fn find(&mut self, skip: Option<&str>) -> Option<(Box<dyn Headset>, Status)>;
    fn present(&mut self, path: &str) -> bool;
}

pub struct UsbFinder {
    api: HidApi,
}

/// Whether a report descriptor declares this report ID (item 0x85).
fn declares(descriptor: &[u8], report: u8) -> bool {
    descriptor.windows(2).any(|w| w == [0x85, report])
}

impl UsbFinder {
    pub fn new() -> std::result::Result<Self, String> {
        HidApi::new().map(|api| UsbFinder { api }).map_err(|e| e.to_string())
    }
}

impl Finder for UsbFinder {
    fn find(&mut self, skip: Option<&str>) -> Option<(Box<dyn Headset>, Status)> {
        self.api.refresh_devices().ok()?;
        let list: Vec<DeviceInfo> = self.api.device_list().cloned().collect();
        let mut off: Option<(Box<dyn Headset>, Status)> = None;
        // The same receiver shows up once per interface.
        let busy = skip.and_then(|s| list.iter().find(|d| d.path().to_string_lossy() == s));
        let busy = busy.map(|d| (d.vendor_id(), d.product_id()));
        let free = |d: &&DeviceInfo| busy != Some((d.vendor_id(), d.product_id()));
        // A HyperX receiver that is off may have been opened on the wrong interface, so its others
        // are tried again.
        let other = |d: &&DeviceInfo| skip.is_none_or(|s| d.path().to_string_lossy() != s);

        for d in list.iter().filter(free) {
            if d.vendor_id() != logitech::VENDOR || d.usage_page() != logitech::USAGE_PAGE || d.product_id() == super::lamps::ORB {
                // A microphone answers too, and each question would hold up its lights.
                continue;
            }
            let Ok(t) = self.api.open_path(d.path()) else { continue };
            let path = d.path().to_string_lossy();
            let mut h = logitech::Logitech::new(Box::new(Usb(t)), d.product_id(), d.product_string().unwrap_or("Logitech headset"), &path);
            let Ok(status) = h.poll() else { continue };
            if !h.is_headset() {
                continue;
            }
            if status.online {
                return Some((Box::new(h), status));
            }
            off.get_or_insert((Box::new(h), status));
        }

        for d in list.iter().filter(other) {
            let Some(m) = hyperx::find(d.vendor_id(), d.product_id()) else { continue };
            if m.usage_page.is_some_and(|u| u != d.usage_page()) {
                continue;
            }
            let Ok(t) = self.api.open_path(d.path()) else { continue };
            let mut descriptor = [0u8; 4096];
            if let Ok(n) = t.get_report_descriptor(&mut descriptor)
                && n > 0
                && !declares(&descriptor[..n], m.family.report())
                && m.usage_page.is_none()
            {
                continue;
            }
            let mut h = hyperx::HyperX::new(Box::new(Usb(t)), m, &d.path().to_string_lossy());
            let Ok(status) = h.poll() else { continue };
            if status.online {
                return Some((Box::new(h), status));
            }
            off.get_or_insert((Box::new(h), status));
        }

        if off.is_some() || skip.is_some() {
            return off;
        }
        let d = list.iter().find(|d| {
            hyperx::find(d.vendor_id(), d.product_id()).is_none()
                && is_hyperx_headset(d.vendor_id(), d.product_string().unwrap_or(""))
        })?;
        let name = d.product_string()?.to_string();
        let key = format!("hyperx-{:04x}", d.product_id());
        let h = Plain { name, key, path: d.path().to_string_lossy().into() };
        Some((Box::new(h), Status { online: true, ..Status::default() }))
    }

    fn present(&mut self, path: &str) -> bool {
        let _ = self.api.refresh_devices();
        self.api.device_list().any(|d| d.path().to_string_lossy() == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_headsets_are_accepted_by_name() {
        assert!(is_hyperx_headset(0x03f0, "HyperX Cloud Mix 2"));
        assert!(is_hyperx_headset(0x0951, "HyperX Virtual Surround Headset"));
        assert!(!is_hyperx_headset(0x0951, "HyperX Alloy FPS RGB"));
        assert!(!is_hyperx_headset(0x03f0, "HP Cloud Printer"));
    }

    #[test]
    fn the_control_interface_is_known_by_its_report() {
        let d = [0x06, 0x13, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x20, 0x95, 0x3d, 0xb1, 0x02, 0xc0];
        assert!(declares(&d, 0x20));
        assert!(!declares(&d, 0x06));
    }

    #[test]
    fn searching_this_computer_does_not_fail() {
        let mut f = UsbFinder::new().unwrap();
        assert!(!f.present("nowhere"));
    }
}
