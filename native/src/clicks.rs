//! What happens to clicks and the wheel of every mouse before programs see them: two buttons
//! together, the direction and speed of the wheel, and second clicks nobody made.
//! Windows is only listened to while one of these is in use.
use std::{
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicI32, AtomicU16, AtomicU32, Ordering::Relaxed},
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// The buttons that can be held for a combination, as `Filter` counts them: wheel, back, forward.
const HOLD: [usize; 3] = [2, 3, 4];
const LEFT: usize = 0;
const RIGHT: usize = 1;
/// One step of an ordinary wheel.
const NOTCH: i32 = 120;
/// Combinations are numbered from 1: four for each button that is held.
pub const COMBINATIONS: u8 = 12;

/// What the user wants right now. The default is nothing at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    /// A press this soon after the same button was let go is not meant. Milliseconds, 0 for never.
    pub bounce: u16,
    /// Percent. Below zero the wheel turns the other way.
    pub wheel: i32,
    /// One bit for each combination that does something.
    pub together: u16,
}

impl Default for Wish {
    fn default() -> Self {
        Wish { bounce: 0, wheel: 100, together: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    Down(usize),
    Up(usize),
    Wheel(i32),
    Move(i32, i32),
}

/// What is sent instead of something that was kept back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Send {
    Press(usize),
    Click(usize),
    Wheel(i32),
    Together(u8),
}

#[derive(Default)]
struct Filter {
    let_go: [Option<Instant>; 5],
    /// Its press was kept back, so its release is as well.
    kept: [bool; 5],
    /// Held for a combination, and programs do not know about it yet.
    held: Option<usize>,
    /// Held, whether programs know or not.
    down: Option<usize>,
    used: bool,
    from: Option<(i32, i32)>,
    /// What the wheel turned that was not enough for a step.
    rest: i32,
    turned: i32,
    stopped: u32,
}

impl Filter {
    /// The number of the combination of the held button with this one, if it does something.
    fn combination(&self, wish: Wish, with: u8) -> Option<u8> {
        let h = HOLD.iter().position(|h| Some(*h) == self.down)? as u8;
        let n = h * 4 + with;
        (wish.together & 1 << n != 0).then_some(n + 1)
    }

    /// Whether programs may see it, and what they or this app get instead.
    fn look(&mut self, wish: Wish, input: Input, now: Instant) -> (bool, Option<Send>) {
        match input {
            Input::Down(b) => {
                let soon = Duration::from_millis(wish.bounce.into());
                if self.let_go[b].is_some_and(|t| now.saturating_duration_since(t) < soon) {
                    self.kept[b] = true;
                    self.stopped += 1;
                    return (false, None);
                }
                if let Some(n) = [LEFT, RIGHT].iter().position(|x| *x == b).and_then(|i| self.combination(wish, i as u8 + 2)) {
                    self.kept[b] = true;
                    self.used = true;
                    return (false, Some(Send::Together(n)));
                }
                if let Some(h) = HOLD.iter().position(|h| *h == b) && wish.together >> (h * 4) & 15 != 0 && self.down.is_none() {
                    (self.held, self.down, self.used, self.from, self.turned) = (Some(b), Some(b), false, None, 0);
                    return (false, None);
                }
                (true, None)
            }
            Input::Up(b) => {
                self.let_go[b] = Some(now);
                if std::mem::take(&mut self.kept[b]) {
                    return (false, None);
                }
                if self.down == Some(b) {
                    self.down = None;
                }
                if self.held == Some(b) {
                    self.held = None;
                    // Nothing came with it, so it was meant as an ordinary click.
                    return (false, (!self.used).then_some(Send::Click(b)));
                }
                (true, None)
            }
            Input::Move(x, y) => {
                if let Some(b) = self.held.filter(|_| !self.used) {
                    let from = *self.from.get_or_insert((x, y));
                    // The wheel is also held to pan or scroll a page, which should begin at once.
                    let far = if b == HOLD[0] { 8 } else { 80 };
                    if (x - from.0).abs().max((y - from.1).abs()) > far {
                        self.held = None;
                        return (true, Some(Send::Press(b)));
                    }
                }
                (true, None)
            }
            Input::Wheel(d) => {
                if let Some(n) = self.combination(wish, u8::from(d < 0)) {
                    self.used = true;
                    if self.turned.signum() != d.signum() {
                        self.turned = 0;
                    }
                    self.turned += d;
                    if self.turned.abs() < NOTCH {
                        return (false, None);
                    }
                    self.turned %= NOTCH;
                    return (false, Some(Send::Together(n)));
                }
                if wish.wheel == 100 {
                    return (true, None);
                }
                let want = d * wish.wheel;
                if self.rest.signum() != want.signum() {
                    self.rest = 0;
                }
                self.rest += want;
                // Some programs only understand whole steps, so an ordinary wheel keeps to them.
                let unit = if d % NOTCH == 0 { NOTCH * 100 } else { 100 };
                let out = self.rest / unit;
                self.rest %= unit;
                let out = out * unit / 100;
                (false, (out != 0).then_some(Send::Wheel(out)))
            }
        }
    }
}

static BOUNCE: AtomicU16 = AtomicU16::new(0);
static WHEEL: AtomicI32 = AtomicI32::new(100);
static TOGETHER: AtomicU16 = AtomicU16::new(0);
static STOPPED: AtomicU32 = AtomicU32::new(0);
static THREAD: Mutex<Option<u32>> = Mutex::new(None);
static FIRED: OnceLock<Box<dyn Fn(u8) + std::marker::Send + Sync>> = OnceLock::new();

/// Second clicks that were stopped since the app started.
pub fn stopped() -> u32 {
    STOPPED.load(Relaxed)
}

/// Told the number of every combination that is made.
pub fn tell(f: impl Fn(u8) + std::marker::Send + Sync + 'static) {
    let _ = FIRED.set(Box::new(f));
}

mod windows {
    use super::*;
    use std::{cell::RefCell, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    };

    /// Marks what the test sends, which would otherwise be ignored like everything that is sent.
    pub const TEST: usize = 0x4f50_5445;

    thread_local!(static HERE: RefCell<Option<(Filter, Sender<Send>)>> = const { RefCell::new(None) });

    fn input(what: u32, m: &MSLLHOOKSTRUCT) -> Option<Input> {
        let x = || if m.mouseData >> 16 == 1 { 3 } else { 4 };
        Some(match what {
            WM_MOUSEMOVE => Input::Move(m.pt.x, m.pt.y),
            WM_LBUTTONDOWN => Input::Down(LEFT),
            WM_LBUTTONUP => Input::Up(LEFT),
            WM_RBUTTONDOWN => Input::Down(RIGHT),
            WM_RBUTTONUP => Input::Up(RIGHT),
            WM_MBUTTONDOWN => Input::Down(2),
            WM_MBUTTONUP => Input::Up(2),
            WM_XBUTTONDOWN => Input::Down(x()),
            WM_XBUTTONUP => Input::Up(x()),
            WM_MOUSEWHEEL => Input::Wheel(i32::from((m.mouseData >> 16) as i16)),
            _ => return None,
        })
    }

    unsafe extern "system" fn look(code: i32, what: WPARAM, data: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // SAFETY: Windows passes this structure to a hook of this kind.
            let m = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
            let real = m.flags & LLMHF_INJECTED == 0 || (cfg!(test) && m.dwExtraInfo == TEST);
            if real && let Some(input) = input(what as u32, m) {
                let wish = Wish { bounce: BOUNCE.load(Relaxed), wheel: WHEEL.load(Relaxed), together: TOGETHER.load(Relaxed) };
                let pass = HERE.with_borrow_mut(|h| {
                    let Some((f, out)) = h else { return true };
                    let before = f.stopped;
                    let (pass, send) = f.look(wish, input, Instant::now());
                    if f.stopped != before {
                        STOPPED.fetch_add(1, Relaxed);
                    }
                    // Sent from another thread, so that Windows never waits here.
                    if let Some(s) = send {
                        let _ = out.send(s);
                    }
                    pass
                });
                if !pass {
                    return 1;
                }
            }
        }
        unsafe { CallNextHookEx(null_mut(), code, what, data) }
    }

    pub fn mouse(flags: u32, data: u32, mark: usize) {
        let e = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, mouseData: data, dwExtraInfo: mark, ..Default::default() } } };
        unsafe { SendInput(1, &e, size_of::<INPUT>() as i32) };
    }

    fn send(s: Send) {
        let button = |b: usize, up: bool| match b {
            2 => mouse(if up { MOUSEEVENTF_MIDDLEUP } else { MOUSEEVENTF_MIDDLEDOWN }, 0, 0),
            _ => mouse(if up { MOUSEEVENTF_XUP } else { MOUSEEVENTF_XDOWN }, b as u32 - 2, 0),
        };
        match s {
            Send::Press(b) => button(b, false),
            Send::Click(b) => {
                button(b, false);
                button(b, true);
            }
            Send::Wheel(d) => mouse(MOUSEEVENTF_WHEEL, d as u32, 0),
            Send::Together(n) => {
                if let Some(f) = FIRED.get() {
                    f(n);
                }
            }
        }
    }

    /// Listens until it is told to end, and says its number first.
    pub fn listen(ready: Sender<u32>) {
        let (out, sent) = channel();
        thread::spawn(move || sent.iter().for_each(send));
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let mut m: MSG = std::mem::zeroed();
            // Makes the queue, so that the message to end is not lost.
            PeekMessageW(&mut m, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
            HERE.set(Some((Filter::default(), out)));
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(look), null_mut(), 0);
            let _ = ready.send(if hook.is_null() { 0 } else { GetCurrentThreadId() });
            if hook.is_null() {
                return;
            }
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(hook);
            // A button that is still held reaches programs after all. Its release comes by itself.
            if let Some((f, out)) = HERE.take() && let Some(b) = f.held.filter(|_| !f.used) {
                let _ = out.send(Send::Press(b));
            }
        }
    }

    pub fn end(id: u32) {
        unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
    }
}

/// From now on. Costs nothing while it stays the same.
pub fn want(w: Wish) {
    let old = (BOUNCE.swap(w.bounce, Relaxed), WHEEL.swap(w.wheel, Relaxed), TOGETHER.swap(w.together, Relaxed));
    if old == (w.bounce, w.wheel, w.together) {
        return;
    }
    let Ok(mut running) = THREAD.lock() else { return };
    match (*running, w == Wish::default()) {
        (Some(id), true) => {
            windows::end(id);
            *running = None;
        }
        (None, false) => {
            let (tx, rx) = channel();
            thread::spawn(move || windows::listen(tx));
            *running = rx.recv_timeout(Duration::from_secs(1)).ok().filter(|id| *id != 0);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Hand(Filter, Wish, Instant);
    impl Hand {
        fn new(wish: Wish) -> Self {
            Hand(Filter::default(), wish, Instant::now())
        }
        /// After so many milliseconds.
        fn does(&mut self, after: u64, i: Input) -> (bool, Option<Send>) {
            self.2 += Duration::from_millis(after);
            self.0.look(self.1, i, self.2)
        }
    }
    const PASS: (bool, Option<Send>) = (true, None);
    const KEEP: (bool, Option<Send>) = (false, None);

    #[test]
    fn nothing_wished_changes_nothing() {
        let mut h = Hand::new(Wish::default());
        for i in [Input::Down(0), Input::Up(0), Input::Down(0), Input::Up(0), Input::Down(3), Input::Wheel(120), Input::Up(3), Input::Wheel(-37), Input::Move(4, 5)] {
            assert_eq!(h.does(1, i), PASS);
        }
    }

    #[test]
    fn a_worn_switch_does_not_click_twice() {
        let mut h = Hand::new(Wish { bounce: 40, ..Wish::default() });
        assert_eq!((h.does(0, Input::Down(0)), h.does(80, Input::Up(0))), (PASS, PASS));
        assert_eq!((h.does(12, Input::Down(0)), h.does(9, Input::Up(0))), (KEEP, KEEP));
        // Again at once, and another button at the same time.
        assert_eq!((h.does(10, Input::Down(0)), h.does(1, Input::Down(1)), h.does(5, Input::Up(0))), (KEEP, PASS, KEEP));
        // A real double click is slower.
        assert_eq!((h.does(90, Input::Down(0)), h.does(60, Input::Up(0)), h.does(70, Input::Down(0))), (PASS, PASS, PASS));
        assert_eq!(h.0.stopped, 2);
    }

    #[test]
    fn a_held_button_and_the_wheel_make_a_combination() {
        // Back with wheel up, and back with a right click.
        let mut h = Hand::new(Wish { together: 1 << 4 | 1 << 7, ..Wish::default() });
        assert_eq!(h.does(0, Input::Down(3)), KEEP);
        assert_eq!(h.does(50, Input::Wheel(120)), (false, Some(Send::Together(5))));
        // A fine wheel tells its steps in parts.
        assert_eq!((h.does(1, Input::Wheel(60)), h.does(1, Input::Wheel(60))), (KEEP, (false, Some(Send::Together(5)))));
        // The other direction does nothing special.
        assert_eq!(h.does(1, Input::Wheel(-120)), PASS);
        assert_eq!((h.does(1, Input::Down(1)), h.does(1, Input::Up(1))), ((false, Some(Send::Together(8))), KEEP));
        assert_eq!(h.does(1, Input::Up(3)), KEEP, "it was used, so it does not go back");
        assert_eq!((h.does(1, Input::Wheel(120)), h.does(1, Input::Down(4))), (PASS, PASS));
    }

    #[test]
    fn a_button_alone_still_does_what_it_did() {
        let mut h = Hand::new(Wish { together: 1 | 1 << 4, ..Wish::default() });
        assert_eq!((h.does(0, Input::Down(3)), h.does(90, Input::Up(3))), (KEEP, (false, Some(Send::Click(3)))));
        // Held to pan: it is pressed as soon as the mouse moves, and let go by the hand.
        assert_eq!((h.does(500, Input::Down(2)), h.does(9, Input::Move(100, 100)), h.does(9, Input::Move(103, 100))), (KEEP, PASS, PASS));
        assert_eq!((h.does(9, Input::Move(100, 120)), h.does(9, Input::Up(2))), ((true, Some(Send::Press(2))), PASS));
        assert_eq!(h.does(9, Input::Wheel(120)), PASS);
    }

    #[test]
    fn the_wheel_turns_as_wished() {
        let turn = |wheel, all: &[i32]| {
            let mut h = Hand::new(Wish { wheel, ..Wish::default() });
            all.iter().map(|d| match h.does(5, Input::Wheel(*d)) {
                (false, Some(Send::Wheel(d))) => d,
                (false, None) => 0,
                other => panic!("{other:?}"),
            }).collect::<Vec<_>>()
        };
        assert_eq!(turn(-100, &[120, -120, 30]), [-120, 120, -30]);
        assert_eq!(turn(200, &[120, -240]), [240, -480]);
        assert_eq!(turn(50, &[120, 120, 120, -120, -120]), [0, 120, 0, 0, -120]);
        assert_eq!(turn(150, &[120, 120]), [120, 240]);
        assert_eq!(turn(-50, &[30, 30, 1, 1]), [-15, -15, 0, -1]);
    }

    /// With the real Windows. Everything sent is kept back, so no program notices.
    #[test]
    #[ignore = "sends side button events to Windows"]
    fn windows_lets_it_listen() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        tell(move |n| tx.lock().unwrap().send(n).unwrap());
        want(Wish { bounce: 200, wheel: 100, together: 1 << 4 });
        assert!(THREAD.lock().unwrap().is_some());
        let go = |flags, data| windows::mouse(flags, data, windows::TEST);
        go(MOUSEEVENTF_XDOWN, 1);
        go(MOUSEEVENTF_WHEEL, 120);
        go(MOUSEEVENTF_XUP, 1);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(5));
        go(MOUSEEVENTF_XDOWN, 1);
        go(MOUSEEVENTF_XUP, 1);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(stopped(), 1);
        want(Wish::default());
        assert!(THREAD.lock().unwrap().is_none());
    }
}
