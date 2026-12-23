use super::Device;
use windows_sys::Win32::UI::Input::XboxController::*;
pub fn list() -> Vec<Device> {
    (0..4)
        .filter(|i| state(*i).is_some())
        .map(|i| {
            super::device(
                format!("pad:{i}"),
                "Controller",
                format!("XInput controller {}", i + 1),
            )
        })
        .collect()
}
fn state(i: u32) -> Option<XINPUT_STATE> {
    let mut s = XINPUT_STATE::default();
    (i < 4 && unsafe { XInputGetState(i, &mut s) } == 0).then_some(s)
}
/// Someone presses a button of a controller or moves a stick. A worn stick rests a little beside
/// the middle.
pub fn held() -> bool {
    (0..4).filter_map(state).any(|s| {
        let g = s.Gamepad;
        g.wButtons != 0
            || g.bLeftTrigger.max(g.bRightTrigger) > 40
            || [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY].iter().any(|v| v.unsigned_abs() > 10_000)
    })
}
fn axis(x: i16) -> f32 {
    if x < 0 {
        x as f32 / 32768.
    } else {
        x as f32 / 32767.
    }
}
pub fn read(i: u32) -> Option<([f32; 6], String)> {
    let g = state(i)?.Gamepad;
    let mut battery = XINPUT_BATTERY_INFORMATION::default();
    let power =
        if unsafe { XInputGetBatteryInformation(i, BATTERY_DEVTYPE_GAMEPAD, &mut battery) } != 0 {
            "Battery unknown"
        } else {
            match battery.BatteryType {
                BATTERY_TYPE_WIRED => "Wired",
                BATTERY_TYPE_NIMH | BATTERY_TYPE_ALKALINE => match battery.BatteryLevel {
                    0 => "Battery empty",
                    1 => "Battery low",
                    2 => "Battery medium",
                    _ => "Battery full",
                },
                _ => "Battery unknown",
            }
        };
    let keys = [
        "↑", "↓", "←", "→", "Start", "Back", "LS", "RS", "LB", "RB", "", "", "A", "B", "X", "Y",
    ]
    .into_iter()
    .enumerate()
    .filter(|(bit, t)| !t.is_empty() && g.wButtons & (1 << bit) != 0)
    .map(|(_, t)| t)
    .collect::<Vec<_>>()
    .join(" ");
    Some((
        [
            axis(g.sThumbLX),
            axis(g.sThumbLY),
            axis(g.sThumbRX),
            axis(g.sThumbRY),
            g.bLeftTrigger as f32 / 255.,
            g.bRightTrigger as f32 / 255.,
        ],
        format!(
            "{power}  ·  {}",
            if keys.is_empty() {
                "Press a button"
            } else {
                &keys
            }
        ),
    ))
}
pub fn rumble(i: u32) -> Result<(), String> {
    if state(i).is_none() {
        return Err("Controller disconnected.".into());
    }
    let v = XINPUT_VIBRATION {
        wLeftMotorSpeed: 22000,
        wRightMotorSpeed: 15000,
    };
    if unsafe { XInputSetState(i, &v) } != 0 {
        return Err("Vibration unavailable.".into());
    }
    std::thread::sleep(std::time::Duration::from_millis(320));
    unsafe {
        XInputSetState(i, &XINPUT_VIBRATION::default());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn axes_reach_both_ends() {
        assert_eq!([axis(i16::MIN), axis(0), axis(i16::MAX)], [-1., 0., 1.]);
    }
}
