//! Keys that rest while a game is in front, and macros: recording and playing keys.
use crate::model::{GameMode, Stroke};
use std::{
    ptr::null_mut,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Which of `GameMode::keys` rest right now, one bit each.
static RESTING: AtomicU8 = AtomicU8::new(0);
/// Keys whose press was swallowed, so that their release is as well.
static SWALLOWED: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
static THREAD: Mutex<Option<u32>> = Mutex::new(None);

fn rests(key: u16, alt: bool, resting: u8) -> bool {
    let bit = match key {
        VK_LWIN | VK_RWIN => 0,
        VK_TAB | VK_ESCAPE if alt => 1,
        VK_F4 if alt => 2,
        VK_APPS => 3,
        VK_CAPITAL => 4,
        _ => return false,
    };
    resting & 1 << bit != 0
}

unsafe extern "system" fn look(code: i32, what: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: Windows passes this structure to a hook of this kind.
        let k = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        let slot = &SWALLOWED[k.vkCode as usize & 255];
        if k.flags & LLKHF_INJECTED == 0 {
            if k.flags & LLKHF_UP != 0 {
                if slot.swap(false, Relaxed) {
                    return 1;
                }
            } else if rests(k.vkCode as u16, k.flags & LLKHF_ALTDOWN != 0, RESTING.load(Relaxed)) {
                slot.store(true, Relaxed);
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, what, data) }
}

/// Let these keys rest, or none. Windows is only listened to while there are some.
pub fn rest(mode: Option<&GameMode>) {
    let bits = mode.filter(|m| m.on).map_or(0, |m| m.keys.iter().enumerate().map(|(i, on)| (*on as u8) << i).sum());
    if RESTING.swap(bits, Relaxed) == bits {
        return;
    }
    let Ok(mut running) = THREAD.lock() else { return };
    match (*running, bits) {
        (Some(id), 0) => {
            unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
            *running = None;
        }
        (None, 1..) => {
            let (tx, rx) = std::sync::mpsc::channel();
            thread::spawn(move || unsafe {
                let mut m: MSG = std::mem::zeroed();
                // Makes the queue, so that the message to end is not lost.
                PeekMessageW(&mut m, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(look), null_mut(), 0);
                let _ = tx.send(GetCurrentThreadId());
                while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {}
                if !hook.is_null() {
                    UnhookWindowsHookEx(hook);
                }
                SWALLOWED.iter().for_each(|s| s.store(false, Relaxed));
            });
            *running = rx.recv_timeout(Duration::from_secs(1)).ok();
        }
        _ => {}
    }
}

// ---------- Macros ----------

/// The longest pause that is kept.
const PAUSE: u128 = 10_000;
/// A macro that repeats does so at most this often.
const AGAIN: Duration = Duration::from_millis(20);

/// Everything pressed until `stop`, except the left button, which presses the buttons of the window.
pub fn record(stop: &AtomicBool) -> Vec<Stroke> {
    let down = |k: u16| unsafe { GetAsyncKeyState(k.into()) } < 0;
    // Ctrl, Alt and Shift are told as left or right.
    let keys: Vec<u16> = (2..255).filter(|k| !matches!(*k, 3 | VK_SHIFT..=VK_MENU)).collect();
    // What is still down from before does not count until it was let go.
    let mut before: Vec<Option<bool>> = keys.iter().map(|k| (!down(*k)).then_some(false)).collect();
    let (mut all, mut last) = (vec![], Instant::now());
    while !stop.load(Relaxed) && all.len() < 500 {
        for (k, was) in keys.iter().zip(&mut before) {
            let is = down(*k);
            match was {
                None if !is => *was = Some(false),
                Some(w) if *w != is => {
                    *w = is;
                    let after = if all.is_empty() { 0 } else { last.elapsed().as_millis().min(PAUSE) as u16 };
                    last = Instant::now();
                    all.push(Stroke { after, key: *k, up: !is });
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    close(&mut all);
    all
}

/// Every key that is pressed is let go at the end.
fn close(all: &mut Vec<Stroke>) {
    let held = held(all);
    all.extend(held.into_iter().map(|key| Stroke { after: 10, key, up: true }));
}

fn held(all: &[Stroke]) -> Vec<u16> {
    let mut held = vec![];
    for s in all {
        held.retain(|k| *k != s.key);
        if !s.up {
            held.push(s.key);
        }
    }
    held
}

/// By its place on the keyboard, which is what games read.
fn press(key: u16, up: bool) -> bool {
    let button = match key {
        VK_RBUTTON => Some((MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0)),
        VK_MBUTTON => Some((MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0)),
        VK_XBUTTON1 | VK_XBUTTON2 => Some((MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, (key - VK_XBUTTON1 + 1) as u32)),
        _ => None,
    };
    let event = if let Some((down, let_go, data)) = button {
        INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: if up { let_go } else { down }, mouseData: data, ..Default::default() } } }
    } else {
        let scan = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX) };
        let far = if scan >> 8 != 0 { KEYEVENTF_EXTENDEDKEY } else { 0 };
        let by = if scan == 0 { 0 } else { KEYEVENTF_SCANCODE };
        let flags = by | far | if up { KEYEVENTF_KEYUP } else { 0 };
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: scan as u16 & 255, dwFlags: flags, ..Default::default() } } }
    };
    unsafe { SendInput(1, &event, size_of::<INPUT>() as i32) == 1 }
}

/// Play them once, or again and again until `stop`. Nothing stays pressed.
pub fn play(strokes: &[Stroke], again: bool, stop: &AtomicBool) {
    loop {
        let begun = Instant::now();
        for (i, s) in strokes.iter().enumerate() {
            let until = Instant::now() + Duration::from_millis(s.after.into());
            while !stop.load(Relaxed) && Instant::now() < until {
                thread::sleep((until - Instant::now()).min(Duration::from_millis(20)));
            }
            if stop.load(Relaxed) || !press(s.key, s.up) {
                held(&strokes[..i]).into_iter().for_each(|k| {
                    press(k, true);
                });
                return;
            }
        }
        if !again {
            return;
        }
        thread::sleep(AGAIN.saturating_sub(begun.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_chosen_keys_rest() {
        assert!(rests(VK_LWIN, false, 1) && !rests(VK_LWIN, false, 2));
        assert!(rests(VK_TAB, true, 2) && !rests(VK_TAB, false, 31));
        assert!(rests(VK_F4, true, 4) && !rests(VK_F4, false, 31));
        assert!(!rests(0x57, true, 31));
    }

    #[test]
    fn nothing_stays_pressed() {
        let s = |key, up| Stroke { after: 0, key, up };
        let mut all = vec![s(0x41, false), s(0x42, false), s(0x41, true)];
        assert_eq!(held(&all), [0x42]);
        close(&mut all);
        assert_eq!((held(&all).len(), all.len()), (0, 4));
    }
}
