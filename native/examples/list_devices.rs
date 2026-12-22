//! Read-only diagnostic. Keep instance IDs and serial numbers out of the output.
use openperipherals::{discovery, sound};

fn main() {
    let usb = discovery::inputs().expect("Windows HID enumeration failed");
    let audio = sound::read().expect("Windows audio enumeration failed");
    for device in discovery::inventory(&usb, Some(&audio)) {
        let suffix = if device.receiver { " (receiver)" } else { "" };
        println!("{}  {}{}", device.kind, device.name, suffix);
    }
}
