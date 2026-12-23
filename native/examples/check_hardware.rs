//! Inventory and read monitor capabilities only. No setting writes or camera activation.
//! Lighting devices are only asked what they have. No light changes.
use openperipherals::hardware::{camera, display, pad, rgb};
use windows::Win32::System::Com::*;
fn main() {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() }
    let clock = std::time::Instant::now();
    let took = |what: &str| println!("  ({what} after {} ms)", clock.elapsed().as_millis());
    for d in display::list() {
        println!(
            "{} {:?}",
            d.name,
            display::controls(&d.id, None).map(|rows| rows
                .into_iter()
                .map(|r| (r.title, r.value, r.high, r.options))
                .collect::<Vec<_>>())
        );
    }
    took("displays");
    for d in camera::list().into_iter().chain(pad::list()) {
        println!("{} {}", d.kind, d.name)
    }
    took("cameras and controllers");
    let mut rig = rgb::Rig::default();
    rig.scan();
    for (family, name, info) in rig.seen() {
        println!("Lights may be behind {:04x}:{:04x} {name} {family:?}", info.vendor, info.product);
    }
    for f in rig.list() {
        println!("Lights {} {} {:?}", f.id, f.name, f.home);
    }
    took("lights");
    unsafe { CoUninitialize() }
}
