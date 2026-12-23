//! Shared Windows settings. A hardware DPI or switch setting never goes through SPI.
use crate::{InputPrefs, MainWindow};
use slint::Global;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
struct Setting {
    get: u32,
    set: u32,
    min: i32,
    max: i32,
}

const OPTIONS: [Setting; 4] = [
    Setting {
        get: SPI_GETMOUSESPEED,
        set: SPI_SETMOUSESPEED,
        min: 1,
        max: 20,
    },
    Setting {
        get: SPI_GETWHEELSCROLLLINES,
        set: SPI_SETWHEELSCROLLLINES,
        min: 0,
        max: 100,
    },
    Setting {
        get: SPI_GETKEYBOARDSPEED,
        set: SPI_SETKEYBOARDSPEED,
        min: 0,
        max: 31,
    },
    Setting {
        get: SPI_GETKEYBOARDDELAY,
        set: SPI_SETKEYBOARDDELAY,
        min: 0,
        max: 3,
    },
];

impl Setting {
    fn read(self) -> Option<i32> {
        let mut value = 0u32;
        // All four GET actions take a pointer to a 32-bit value.
        let ok = unsafe { SystemParametersInfoW(self.get, 0, (&mut value as *mut u32).cast(), 0) };
        if ok == 0 {
            return None;
        }
        if self.get == SPI_GETWHEELSCROLLLINES && value == u32::MAX {
            return Some(101);
        }
        i32::try_from(value).ok()
    }
    fn args(self, n: i32) -> Option<(u32, usize)> {
        if self.set == SPI_SETWHEELSCROLLLINES && n == 101 {
            return Some((u32::MAX, 0));
        }
        if !(self.min..=self.max).contains(&n) {
            return None;
        }
        // SETMOUSESPEED passes the speed itself in pvParam, not its address.
        Some(if self.set == SPI_SETMOUSESPEED {
            (0, n as usize)
        } else {
            (n as u32, 0)
        })
    }
    fn apply(self, old: i32, n: i32) -> i32 {
        let Some((param, value)) = self.args(n) else {
            return -1;
        };
        if self.read() != Some(old) {
            return -2;
        }
        let ok = unsafe {
            SystemParametersInfoW(
                self.set,
                param,
                value as *mut _,
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
        if ok != 0 && self.read() == Some(n) {
            n
        } else {
            -1
        }
    }
}
/// The thresholds of the pointer and whether it accelerates at all.
fn mouse() -> Option<[i32; 3]> {
    let mut v = [0i32; 3];
    let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSE, 0, v.as_mut_ptr().cast(), 0) };
    (ok != 0).then_some(v)
}

fn accelerate(old: i32, on: bool) -> i32 {
    if mouse().map(|v| i32::from(v[2] != 0)) != Some(old) {
        return -2;
    }
    // What Windows itself writes for "Enhance pointer precision".
    let mut v = if on { [6, 10, 1] } else { [0; 3] };
    unsafe { SystemParametersInfoW(SPI_SETMOUSE, 0, v.as_mut_ptr().cast(), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
    if mouse() == Some(v) { i32::from(on) } else { -1 }
}

const ACCELERATION: i32 = 4;

pub(super) fn connect(ui: &MainWindow) {
    let panel = InputPrefs::get(ui);
    panel.on_read(|id| {
        if id == ACCELERATION {
            return mouse().map_or(-1, |v| i32::from(v[2] != 0));
        }
        OPTIONS
            .get(id as usize)
            .and_then(|s| s.read())
            .unwrap_or(-1)
    });
    panel.on_apply(|id, old, n| {
        if openperipherals::engine::demo() {
            return -1;
        }
        if id == ACCELERATION {
            return accelerate(old, n == 1);
        }
        OPTIONS.get(id as usize).map_or(-1, |s| s.apply(old, n))
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_limits_and_parameter_positions() {
        for setting in OPTIONS {
            assert!(setting.args(setting.min - 1).is_none());
            assert!(setting.args(setting.max + 2).is_none());
            assert!(setting.args(setting.min).is_some());
            assert!(setting.args(setting.max).is_some());
        }
        assert_eq!(OPTIONS[0].args(10), Some((0, 10)));
        assert_eq!(OPTIONS[1].args(101), Some((u32::MAX, 0)));
        assert_eq!(OPTIONS[2].args(31), Some((31, 0)));
        assert_eq!(OPTIONS[3].args(3), Some((3, 0)));
    }
}
