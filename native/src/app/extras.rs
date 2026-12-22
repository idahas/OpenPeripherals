use super::{State, post, win};
use std::sync::mpsc::Sender;
use crate::Extras;
use slint::{ComponentHandle, Global};
use windows::{
    Devices::{Enumeration::DeviceInformation, Lights::LampArray},
    Win32::System::WinRT::*,
};
mod qk;
const HELP: &str =
    "Lighting unavailable. Enable Dynamic Lighting in Windows and check app priority or G HUB.";
fn find(kind: i32) -> windows::core::Result<Option<LampArray>> {
    let devices =
        DeviceInformation::FindAllAsyncAqsFilter(&LampArray::GetDeviceSelector()?)?.join()?;
    let mut found = None;
    for i in 0..devices.Size()? {
        let d = devices.GetAt(i)?;
        let name = d.Name()?.to_string().to_uppercase();
        if !(match kind {
            1 => name.contains("G502"),
            2 => name.contains("YETI ORB"),
            _ => false,
        }) {
            continue;
        }
        let lamp = LampArray::FromIdAsync(&d.Id()?)?.join()?;
        if lamp.HardwareVendorId()? != 0x046d
            || (kind == 2 && lamp.HardwareProductId()? != 0x0ad5)
            || !lamp.IsConnected()?
        {
            continue;
        }
        if found.is_some() {
            return Ok(None);
        }
        found = Some(lamp);
    }
    Ok(found)
}
fn lighting(
    slot: &mut Option<LampArray>,
    kind: i32,
    op: &str,
    level: i32,
    rgb: [u8; 3],
) -> Result<String, &'static str> {
    if op == "release" {
        *slot = None;
        return Ok("Released to Windows.".into());
    }
    if slot
        .as_ref()
        .is_some_and(|l| !l.IsConnected().unwrap_or(false) || !l.IsAvailable().unwrap_or(false))
    {
        *slot = None;
    }
    let lamp = match slot.as_ref() {
        Some(l) => l.clone(),
        None => find(kind).map_err(|_| HELP)?.ok_or(HELP)?,
    };
    if !lamp.IsAvailable().unwrap_or(false) {
        return Err(HELP);
    }
    if op == "inspect" {
        return Ok(format!(
            "{} lighting zones available.",
            lamp.LampCount().unwrap_or(1)
        ));
    }
    let [r, g, b] = rgb.map(|v| (v as i32 * level.clamp(0, 100) / 100) as u8);
    lamp.SetColor(windows::UI::Color {
        A: 255,
        R: r,
        G: g,
        B: b,
    })
    .map_err(|_| HELP)?;
    *slot = Some(lamp);
    Ok("Applied to all zones.".into())
}
/// Device, what to do, three numbers and a colour.
pub(super) type Job = (i32, String, i32, i32, i32, [u8; 3]);
/// The same colour for every light, or back to Windows. Nobody waits for the answer.
pub(super) const PAINT: &str = "paint";
pub(super) const UNPAINT: &str = "unpaint";
/// Which of the remembered settings an operation is about: the mouse, the microphone, and the
/// keyboard's lights and keys.
fn place(kind: i32, op: &str, a: i32) -> usize {
    match (kind, op) {
        (1, _) => 0,
        (2, _) => 1,
        (_, "keys" | "pair") => 3,
        (_, "inspect") if a == 1 => 3,
        _ => 2,
    }
}
impl State {
    pub(super) fn connect_extras(&self) -> Sender<Job> {
        let panel = Extras::get(&self.ui);
        panel.on_link(|keyboard| {
            win::open(if keyboard {
                "https://he.qwertykey.eu/"
            } else {
                "ms-settings:personalization-lighting"
            })
        });
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let painter = tx.clone();
        std::thread::spawn(move || {
            let initialized = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
            let mut lamps = [None, None];
            // Windows does not tell the colour of a mouse or microphone, and a keyboard can fail to
            // answer. The panel then shows what was last read or applied.
            let mut known: [qk::Settings; 4] = Default::default();
            while let Ok((kind, op, a, b, c, rgb)) = rx.recv() {
                if op == PAINT || op == UNPAINT {
                    let _ = match kind {
                        3 if op == PAINT => qk::run("light", 0, b, 0, rgb),
                        1 | 2 if initialized => {
                            let op = if op == PAINT { "light" } else { "release" };
                            lighting(&mut lamps[kind as usize - 1], kind, op, b, rgb)
                        }
                        _ => continue,
                    };
                    continue;
                }
                let known = &mut known[place(kind, &op, a)];
                let result = match kind {
                    3 if op == "inspect" => qk::inspect(a == 1).map(|mut s| {
                        let status = std::mem::take(&mut s.status);
                        *known = s;
                        status
                    }),
                    3 => qk::run(&op, a, b, c, rgb),
                    1 | 2 if initialized => {
                        lighting(&mut lamps[kind as usize - 1], kind, &op, b, rgb)
                    }
                    _ => Err(HELP),
                };
                if result.is_ok() {
                    known.applied(&op, a, b, c, rgb);
                }
                let settings = known.clone();
                post(move |s| {
                    let panel = Extras::get(&s.ui);
                    if op == "inspect" {
                        panel.set_mode(settings.mode);
                        panel.set_pair(settings.pair);
                        panel.set_travel(settings.travel);
                        panel.set_sensitivity(settings.reset);
                        panel.set_level(settings.level);
                        let [r, g, b] = settings.rgb;
                        panel.set_tint(slint::Color::from_rgb_u8(r, g, b));
                    }
                    panel.set_busy(false);
                    panel.set_status(result.unwrap_or_else(String::from).into());
                });
            }
            drop(lamps);
            if initialized {
                unsafe { RoUninitialize() }
            }
        });
        let weak = self.ui.as_weak();
        panel.on_run(move |op, a, b, c, tint| {
            let Some(ui) = weak.upgrade() else { return };
            let panel = Extras::get(&ui);
            if panel.get_busy() {
                return;
            }
            panel.set_busy(true);
            panel.set_status(
                if op == "inspect" {
                    "Checking device…"
                } else {
                    "Working…"
                }
                .into(),
            );
            if tx
                .send((
                    ui.get_light_kind(),
                    op.to_string(),
                    a,
                    b,
                    c,
                    [tint.red(), tint.green(), tint.blue()],
                ))
                .is_err()
            {
                panel.set_busy(false);
                panel.set_status("Restart OpenPeripherals to reconnect.".into());
            }
        });
        painter
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_panel_keeps_its_own_settings() {
        let mut known: [qk::Settings; 4] = Default::default();
        for (kind, op, a, b, c, rgb) in [
            (1, "light", 0, 40, 0, [255, 0, 0]),
            (2, "light", 0, 90, 0, [0, 0, 255]),
            (2, "off", 0, 0, 0, [9, 9, 9]),
            (3, "keys", 1, 12, 5, [0; 3]),
        ] {
            known[place(kind, op, a)].applied(op, a, b, c, rgb);
        }
        let shown = |kind, a| &known[place(kind, "inspect", a)];
        assert_eq!((shown(1, 0).level, shown(1, 0).rgb), (40, [255, 0, 0]));
        // Lights off keeps the colour to come back to.
        assert_eq!((shown(2, 0).level, shown(2, 0).rgb), (90, [0, 0, 255]));
        assert_eq!(*shown(3, 0), qk::Settings::default());
        assert_eq!((shown(3, 1).mode, shown(3, 1).travel, shown(3, 1).reset), (1, 12, 5));
    }
}
