//! Inventory and read monitor capabilities only. No setting writes or camera activation.
use openperipherals::hardware::{camera, display, native, openrgb, pad};
use windows::Win32::System::Com::*;
fn main() {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() }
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
    for d in camera::list()
        .into_iter()
        .chain(native::list())
        .chain(openrgb::list())
        .chain(pad::list())
    {
        println!("{} {}", d.kind, d.name)
    }
    unsafe { CoUninitialize() }
}
