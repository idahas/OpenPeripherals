//! How many counts a mouse sends for one swipe, straight from the mouse: without the speed or the
//! acceleration of Windows. Two mice swiped over the same distance can so be set alike.
use std::{
    collections::HashMap,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::UI::{Input::*, WindowsAndMessaging::*},
    w,
};

/// It is over when nothing has moved for this long.
const STILL: Duration = Duration::from_millis(700);
/// Less than this was no swipe.
const LEAST: i64 = 200;

/// Adds up one swipe.
#[derive(Default)]
struct Swipe {
    by_mouse: HashMap<isize, (i64, i64)>,
    last: Option<Instant>,
}

impl Swipe {
    fn moved(&mut self, mouse: isize, x: i32, y: i32, at: Instant) {
        if (x, y) != (0, 0) {
            let sum = self.by_mouse.entry(mouse).or_default();
            sum.0 += i64::from(x);
            sum.1 += i64::from(y);
            self.last = Some(at);
        }
    }
    /// The counts of the mouse that moved most, once it lies still.
    fn done(&mut self, now: Instant) -> Option<u32> {
        if self.last.is_none_or(|t| now - t < STILL) {
            return None;
        }
        let far = self.by_mouse.values().map(|(x, y)| ((x * x + y * y) as f64).sqrt() as i64).max().unwrap_or(0);
        *self = Swipe::default();
        // A bump, so go on waiting.
        (far >= LEAST).then_some(far as u32)
    }
}

/// Waits for one swipe with any mouse.
pub fn wait(stop: &AtomicBool) -> Result<u32, String> {
    unsafe {
        let window = CreateWindowExW(0, w!("Message"), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null());
        if window.is_null() {
            return Err("Windows does not let this app listen to the mouse.".into());
        }
        let size = size_of::<RAWINPUTDEVICE>() as u32;
        let ask = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: window };
        let result = if RegisterRawInputDevices(&ask, 1, size) == 0 {
            Err("Windows does not let this app listen to the mouse.".into())
        } else {
            let r = listen(window, stop);
            let end = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_REMOVE, hwndTarget: null_mut() };
            RegisterRawInputDevices(&end, 1, size);
            r
        };
        DestroyWindow(window);
        result
    }
}

unsafe fn listen(window: windows_sys::Win32::Foundation::HWND, stop: &AtomicBool) -> Result<u32, String> {
    let (mut swipe, end) = (Swipe::default(), Instant::now() + Duration::from_secs(30));
    loop {
        unsafe {
            let mut m = std::mem::zeroed();
            while PeekMessageW(&mut m, window, 0, 0, PM_REMOVE) != 0 {
                if m.message == WM_INPUT {
                    let mut raw: RAWINPUT = std::mem::zeroed();
                    let mut size = size_of::<RAWINPUT>() as u32;
                    let got = GetRawInputData(m.lParam as _, RID_INPUT, (&raw mut raw).cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32);
                    // Tablets and remote control give places instead of movements.
                    if got != u32::MAX && raw.header.dwType == RIM_TYPEMOUSE && raw.data.mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0 {
                        swipe.moved(raw.header.hDevice as isize, raw.data.mouse.lLastX, raw.data.mouse.lLastY, Instant::now());
                    }
                }
                DefWindowProcW(m.hwnd, m.message, m.wParam, m.lParam);
            }
        }
        if let Some(n) = swipe.done(Instant::now()) {
            return Ok(n);
        }
        if stop.load(Relaxed) {
            return Err(String::new());
        }
        if Instant::now() > end {
            return Err("No swipe came. Try it again.".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The DPI at which this mouse sends as much as the old one did, among those it can do.
pub fn alike(dpi: u16, old: u32, new: u32, can: &[u16]) -> Option<u16> {
    let want = f64::from(dpi) * f64::from(old) / f64::from(new.max(1));
    can.iter().copied().min_by(|a, b| (f64::from(*a) - want).abs().total_cmp(&(f64::from(*b) - want).abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swipe_ends_when_the_mouse_lies_still() {
        let (mut s, t) = (Swipe::default(), Instant::now());
        for i in 0..100 {
            s.moved(1, 30, 1, t + Duration::from_millis(i));
        }
        s.moved(2, 5, 0, t);
        assert_eq!(s.done(t + Duration::from_millis(300)), None);
        assert_eq!(s.done(t + Duration::from_secs(1)), Some(3001));
        s.moved(1, 3, 0, t);
        assert_eq!(s.done(t + Duration::from_secs(1)), None, "only a bump");
    }

    #[test]
    fn the_nearest_step_is_taken() {
        let can: Vec<u16> = (1..=160).map(|i| i * 100).collect();
        assert_eq!(alike(800, 3000, 1500, &can), Some(1600));
        assert_eq!(alike(1600, 1000, 2100, &can), Some(800));
        assert_eq!(alike(800, 1, 1, &[]), None);
    }
}
