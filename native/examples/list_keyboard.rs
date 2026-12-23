//! Read-only diagnostic: what the QK61HE-AL holds. Key map, Fn layer, special keys, colours.
use std::time::{Duration, Instant};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let api = hidapi::HidApi::new()?;
    let d = api
        .device_list()
        .find(|d| d.vendor_id() == 0x2e3c && d.product_id() == 0xc368 && d.usage_page() == 0xff1b && d.usage() == 0x91)
        .ok_or("No keyboard")?;
    let h = d.open_device(&api)?;
    for ask in [&[1u8][..], &[13], &[24, 128], &[24, 130], &[34, 128], &[9, 32], &[9, 128], &[9, 129], &[7, 1], &[25, 128], &[33, 0, 0, 0, 24, 4], &[38]] {
        let mut frame = [0u8; 64];
        frame[0] = 1;
        frame[1..=ask.len()].copy_from_slice(ask);
        h.write(&frame)?;
        println!("ask {ask:?}");
        let mut end = Instant::now() + Duration::from_millis(500);
        while Instant::now() < end {
            let mut r = [0u8; 64];
            if h.read_timeout(&mut r, 100)? > 0 && r[1] == ask[0] {
                let used = r.iter().rposition(|b| *b != 0).unwrap_or(0);
                println!("  {:?}", &r[1..=used.max(1)]);
                end = Instant::now() + Duration::from_millis(250);
            }
        }
    }
    Ok(())
}
