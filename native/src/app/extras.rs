use super::{State, post, win};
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
impl State {
    pub(super) fn connect_extras(&self) {
        let panel = Extras::get(&self.ui);
        panel.on_link(|keyboard| {
            win::open(if keyboard {
                "https://he.qwertykey.eu/"
            } else {
                "ms-settings:personalization-lighting"
            })
        });
        let (tx, rx) = std::sync::mpsc::channel::<(i32, String, i32, i32, i32, [u8; 3])>();
        std::thread::spawn(move || {
            let initialized = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
            let mut lamps = [None, None];
            while let Ok((kind, op, a, b, c, rgb)) = rx.recv() {
                let mut settings = qk::Settings::default();
                let result = match kind {
                    3 if op == "inspect" => qk::inspect(a == 1).map(|s| {
                        settings = s;
                        std::mem::take(&mut settings.status)
                    }),
                    3 => qk::run(&op, a, b, c, rgb),
                    1 | 2 if initialized => {
                        lighting(&mut lamps[kind as usize - 1], kind, &op, b, rgb)
                    }
                    _ => Err(HELP),
                };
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
    }
}
