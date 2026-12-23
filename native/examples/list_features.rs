//! Read-only diagnostic: which HID++ features a mouse or headset has, and its stored profile.
use openperipherals::{discovery, hid::gear};
use std::time::{Duration, Instant};
fn main() {
    let wait = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5);
    let end = Instant::now() + Duration::from_secs(wait);
    let mut ids: Vec<String> = discovery::inputs().unwrap_or_default().into_iter().filter(|d| d.kind == "Mouse").map(|d| d.id).collect();
    ids.push(gear::HEADSET.into());
    while !ids.is_empty() && Instant::now() < end {
        ids.retain(|id| {
            let Ok((mut link, r)) = gear::connect(id) else { return true };
            println!("{} · {} DPI · {} Hz · {}", r.name, r.dpi, r.hz, r.battery);
            for (f, v) in link.list().unwrap_or_default() {
                print!("{f:04x}v{v} ");
            }
            println!();
            for sector in [0u8, 1, 2] {
                let mut all: Vec<u8> = vec![];
                for at in (0..240u8).step_by(16).chain([239]) {
                    if let Ok(b) = link.ask(0x8100, 5, &[0, sector, 0, at]) {
                        all.extend(&b[if at == 239 { 1 } else { 0 }..]);
                    }
                }
                println!("sector {sector}: {} bytes", all.len());
                for line in all.chunks(16) {
                    println!("  {}", line.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
                }
            }
            false
        });
        std::thread::sleep(Duration::from_millis(400));
    }
}
