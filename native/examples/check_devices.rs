//! Read-only diagnostic for supported lighting and keyboard devices.
#[allow(dead_code)]
#[path = "../src/app/extras/qk.rs"]
mod qk;
use windows::{
    Devices::{Enumeration::DeviceInformation, Lights::LampArray},
    Win32::System::WinRT::*,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    println!("Keyboard: {:?}", qk::inspect(qk::View::Triggers));
    println!("RGB: {:?}", qk::inspect(qk::View::Light));
    println!("Device: {:?}", qk::inspect(qk::View::Device));
    let devices =
        DeviceInformation::FindAllAsyncAqsFilter(&LampArray::GetDeviceSelector()?)?.join()?;
    for i in 0..devices.Size()? {
        let d = devices.GetAt(i)?;
        println!(
            "{} {}",
            d.Name()?,
            d.Id()?.to_string().chars().take(35).collect::<String>()
        );
        if let Ok(a) = LampArray::FromIdAsync(&d.Id()?)?.join() {
            println!(
                "{:04x}:{:04x} connected {:?} available {:?} count {:?}",
                a.HardwareVendorId()?,
                a.HardwareProductId()?,
                a.IsConnected(),
                a.IsAvailable(),
                a.LampCount()
            );
        }
    }
    Ok(())
}
