//! A pretend headset for looking at the window without a real one. Only in debug builds, with
//! `OPENPERIPHERALS_DEMO=g733` (everything) or `OPENPERIPHERALS_DEMO=hyperx` (no lighting).
use super::{Caps, Headset, Result, Sidetone, Status, registry::Finder};
use crate::model::{DeviceSettings, EqState, Light, Output};

pub struct Demo;

struct Pretend {
    logitech: bool,
}

impl Headset for Pretend {
    fn name(&self) -> &str {
        if self.logitech { "Logitech G733" } else { "HyperX Cloud II Wireless" }
    }
    fn key(&self) -> &str {
        if self.logitech { "demo-g733" } else { "demo-hyperx" }
    }
    fn path(&self) -> &str {
        "demo"
    }
    fn caps(&self) -> Caps {
        let l = self.logitech;
        let sidetone = if l { Sidetone::Levels } else { Sidetone::OnOff };
        Caps { battery: true, sidetone, auto_off: !l, eq: l, light: l }
    }
    fn poll(&mut self) -> Result<Status> {
        // A file named "off" beside the settings switches it off.
        let off = std::env::var_os("OPENPERIPHERALS_DIR").is_some_and(|d| std::path::Path::new(&d).join("off").exists());
        Ok(Status { online: !off, battery: Some(72), charging: false })
    }
    fn read_current(&mut self) -> DeviceSettings {
        let eq = EqState { output: Output::Headset, ..EqState::default() };
        DeviceSettings { eq: self.logitech.then_some(eq), ..DeviceSettings::default() }
    }
    fn set_sidetone(&mut self, _: u8) -> Result<()> {
        Ok(())
    }
    fn set_auto_off(&mut self, _: u16) -> Result<()> {
        Ok(())
    }
    fn set_eq(&mut self, _: &EqState) -> Result<()> {
        Ok(())
    }
    fn set_light(&mut self, _: &Light) -> Result<()> {
        Ok(())
    }
}

impl Finder for Demo {
    fn find(&mut self, skip: Option<&str>) -> Option<(Box<dyn Headset>, Status)> {
        if skip.is_some() {
            return None;
        }
        let mut h = Pretend { logitech: std::env::var("OPENPERIPHERALS_DEMO").is_ok_and(|v| v == "g733") };
        let s = h.poll().ok()?;
        Some((Box::new(h), s))
    }
    fn present(&mut self, _: &str) -> bool {
        true
    }
}
