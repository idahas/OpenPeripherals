//! Sets the lights of a G502 and a Yeti Orb directly: `set_lights ff8800 [solid|breathing|rainbow|off|release]`.
use openperipherals::{hid::lamps::{Lamp, Model}, model::{Effect, Light}};
use std::time::Instant;
fn main() {
    let arg = |i| std::env::args().nth(i);
    let hex = u32::from_str_radix(&arg(1).unwrap_or_default(), 16).unwrap_or(0x0078d4).to_be_bytes();
    let what = arg(2).unwrap_or_default();
    let effect = match what.as_str() { "breathing" => Effect::Breathing, "rainbow" => Effect::Cycle, "off" => Effect::Off, _ => Effect::Solid };
    let light = Light { color: [hex[1], hex[2], hex[3]], effect, brightness: 100, period_ms: 4000 };
    for model in [Model::G502, Model::YetiOrb] {
        let t = Instant::now();
        let done = Lamp::open(model).and_then(|mut l| {
            let opened = t.elapsed();
            let r = if what == "release" { l.release().map(|r| format!("released {r}")) } else { l.set(&light, false).map(|_| "set".into()) };
            let set = t.elapsed();
            std::thread::sleep(std::time::Duration::from_secs(4));
            Ok(format!("{:?}, open {opened:?}, all {set:?}, touched since: {:?}", r?, l.touched()))
        });
        println!("{model:?}: {done:?}");
    }
}
