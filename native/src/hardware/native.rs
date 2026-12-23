//! Native USB lighting. Restrict each report to a known model, interface and instance.
//! Protocol references are listed in native/README.md.
use super::Device;
use hidapi::{DeviceInfo, HidApi, HidDevice};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Driver {
    Razer,
    Steel,
    Corsair,
}
fn driver(d: &DeviceInfo) -> Option<(Driver, &'static str)> {
    match (d.vendor_id(), d.product_id()) {
        (0x1038, 0x1824 | 0x184c) if d.interface_number() == 3 => {
            Some((Driver::Steel, "SteelSeries Rival 3"))
        }
        (0x1532, 0x0084 | 0x008a) if d.usage_page() >= 0xff00 => Some((
            Driver::Razer,
            if d.product_id() == 0x84 {
                "Razer DeathAdder V2"
            } else {
                "Razer Viper Mini"
            },
        )),
        (0x1b1c, 0x0c10 | 0x0c0b) => Some((
            Driver::Corsair,
            if d.product_id() == 0x0c10 {
                "Corsair Commander Pro"
            } else {
                "Corsair Lighting Node Pro"
            },
        )),
        _ => None,
    }
}
fn id(d: &DeviceInfo) -> String {
    format!("native:{}", d.path().to_string_lossy())
}
pub fn list() -> Vec<Device> {
    let Ok(api) = HidApi::new() else {
        return vec![];
    };
    api.device_list()
        .filter_map(|d| {
            let (_, model) = driver(d)?;
            Some(super::device(id(d), "RGB", format!("{model} · USB")))
        })
        .collect()
}
fn razer(zone: u8, c: [u8; 3], cycle: bool) -> [u8; 91] {
    let mut p = [0u8; 91];
    p[2] = 0x3f;
    p[6..12].copy_from_slice(&[
        if cycle { 6 } else { 9 },
        15,
        2,
        1,
        zone,
        if cycle { 3 } else { 1 },
    ]);
    if !cycle {
        p[14] = 1;
        p[15..18].copy_from_slice(&c)
    }
    p[89] = p[3..89].iter().fold(0, |a, b| a ^ b);
    p
}
fn send(h: &HidDevice, p: &[u8]) -> Result<(), String> {
    if h.write(p).map_err(|e| e.to_string())? < p.len() {
        return Err("Incomplete USB lighting report.".into());
    }
    Ok(())
}
fn corsair(h: &HidDevice, cmd: &[u8]) -> Result<(), String> {
    let mut data = [0; 65];
    data[1..=cmd.len()].copy_from_slice(cmd);
    send(h, &data)?;
    let mut reply = [0; 17];
    if h.read_timeout(&mut reply, 450).unwrap_or_default() == 0 {
        return Err("Lighting controller did not reply.".into());
    }
    Ok(())
}
pub fn set(key: &str, color: [u8; 3], cycle: bool, level: u8) -> Result<(), String> {
    let api = HidApi::new().map_err(|e| e.to_string())?;
    let d = api
        .device_list()
        .find(|d| id(d) == key)
        .ok_or("Device disconnected.")?;
    let (driver, _) = driver(d).ok_or("Unsupported lighting interface.")?;
    let h = d
        .open_device(&api)
        .map_err(|_| "USB lighting unavailable. Close competing RGB apps.")?;
    let [r, g, b] = super::scale(color, level);
    match driver {
        Driver::Steel => {
            if !cycle {
                for zone in 1..=4 {
                    send(&h, &[0, 5, 0, zone, r, g, b, 100])?;
                }
            }
            send(&h, &[0, 6, 0, if cycle { 0 } else { 4 }])?;
        }
        Driver::Razer => {
            for zone in [4, if d.product_id() == 0x84 { 1 } else { 5 }] {
                let p = razer(zone, [r, g, b], cycle);
                h.send_feature_report(&p).map_err(|e| e.to_string())?;
                std::thread::sleep(std::time::Duration::from_millis(12));
                let mut ack = [0; 91];
                if h.get_feature_report(&mut ack).unwrap_or(0) < 9
                    || ack[1] != 2
                    || ack[7..9] != p[7..9]
                {
                    return Err("Razer did not confirm the lighting command.".into());
                }
            }
        }
        Driver::Corsair => {
            // Only LED commands. Never issue fan, pump or temperature commands.
            for port in 0..=1 {
                corsair(&h, &[0x37, port])?;
                corsair(&h, &[0x34, port])?;
                corsair(&h, &[0x38, port, 1])?;
            }
            for port in 0..=1 {
                corsair(
                    &h,
                    &[
                        0x35,
                        port,
                        0,
                        204,
                        if cycle { 0 } else { 4 },
                        1,
                        1,
                        0,
                        255,
                        r,
                        g,
                        b,
                    ],
                )?;
            }
            corsair(&h, &[0x33, 255])?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lighting_report() {
        let p = razer(4, [12, 25, 100], false);
        assert_eq!(&p[14..18], &[1, 12, 25, 100]);
        assert_eq!(p[3..90].iter().fold(0, |a, b| a ^ b), 0);
        assert_eq!(razer(1, [0; 3], true)[11], 3);
    }
}
