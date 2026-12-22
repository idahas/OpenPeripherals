//! A short note over everything else. A plain Windows window rather than one of the app's own,
//! because it must never take the keyboard away from a game.
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::DwmSetWindowAttribute,
        Gdi::{
            BeginPaint, CreateFontW, CreateSolidBrush, DT_CALCRECT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_END_ELLIPSIS, DeleteObject,
            DrawTextW, EndPaint, FillRect, GetDC, InvalidateRect, PAINTSTRUCT, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
    },
    UI::{HiDpi::GetDpiForSystem, WindowsAndMessaging::*},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub text: String,
    pub back: [u8; 3],
    pub ink: [u8; 3],
    pub mark: [u8; 3],
}

thread_local! {
    static LOOK: RefCell<Look> = RefCell::default();
}

fn colour([r, g, b]: [u8; 3]) -> u32 {
    u32::from_le_bytes([r, g, b, 0])
}

fn scaled(v: i32) -> i32 {
    v * unsafe { GetDpiForSystem() }.max(96) as i32 / 96
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

unsafe fn font() -> *mut core::ffi::c_void {
    unsafe { CreateFontW(-scaled(17), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()) }
}

unsafe extern "system" fn handle(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_PAINT => {
                let look = LOOK.with_borrow(Look::clone);
                let mut p: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(h, &mut p);
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(h, &mut r);
                let fill = |area: RECT, c| {
                    let brush = CreateSolidBrush(colour(c));
                    FillRect(dc, &area, brush);
                    DeleteObject(brush);
                };
                fill(r, look.back);
                fill(RECT { left: scaled(18), top: r.bottom / 2 - scaled(9), right: scaled(22), bottom: r.bottom / 2 + scaled(9) }, look.mark);
                let font = font();
                let old = SelectObject(dc, font);
                SetBkMode(dc, TRANSPARENT as _);
                SetTextColor(dc, colour(look.ink));
                r.left = scaled(36);
                r.right -= scaled(20);
                DrawTextW(dc, wide(&look.text).as_ptr(), -1, &mut r, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(dc, old);
                DeleteObject(font);
                EndPaint(h, &p);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            _ => DefWindowProcW(h, message, w, l),
        }
    }
}

/// For the window's thread only.
#[derive(Default)]
pub struct Popup {
    window: usize,
    until: Option<Instant>,
}

impl Popup {
    pub fn show(&mut self, look: Look, long: bool) {
        unsafe {
            if self.window == 0 {
                let name = wide("OpenPeripheralsPopup");
                let mut class: WNDCLASSW = std::mem::zeroed();
                class.lpfnWndProc = Some(handle);
                class.lpszClassName = name.as_ptr();
                RegisterClassW(&class);
                let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
                let h = CreateWindowExW(style, name.as_ptr(), name.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), null_mut(), null());
                if h.is_null() {
                    return;
                }
                SetLayeredWindowAttributes(h, 0, 242, LWA_ALPHA);
                // Round corners on Windows 11; Windows 10 leaves them square.
                let round = 2u32;
                DwmSetWindowAttribute(h, 33, (&raw const round).cast(), 4);
                self.window = h as usize;
            }
            let h = self.window as HWND;
            let mut size: RECT = std::mem::zeroed();
            let dc = GetDC(h);
            let font = font();
            let old = SelectObject(dc, font);
            DrawTextW(dc, wide(&look.text).as_ptr(), -1, &mut size, DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
            SelectObject(dc, old);
            DeleteObject(font);
            ReleaseDC(h, dc);
            LOOK.set(look);
            let mut area: RECT = std::mem::zeroed();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0);
            let width = (size.right + scaled(58)).min(area.right - area.left - scaled(40));
            let height = scaled(50);
            let (x, y) = ((area.left + area.right - width) / 2, area.bottom - height - scaled(36));
            SetWindowPos(h, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            InvalidateRect(h, null(), 1);
        }
        self.until = Some(Instant::now() + Duration::from_millis(if long { 6000 } else { 2200 }));
    }

    pub fn tick(&mut self) {
        if self.until.take_if(|t| *t <= Instant::now()).is_some() {
            unsafe { ShowWindow(self.window as HWND, SW_HIDE) };
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        if self.window != 0 {
            unsafe { DestroyWindow(self.window as HWND) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_takes_the_keyboard() {
        let mut p = Popup::default();
        let before = unsafe { GetForegroundWindow() };
        p.show(Look { text: "Test".into(), ..Look::default() }, false);
        let h = p.window as HWND;
        unsafe {
            assert!(!h.is_null() && IsWindowVisible(h) != 0);
            assert_ne!(GetForegroundWindow(), h);
            assert_eq!(GetForegroundWindow().is_null(), before.is_null());
            let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            assert_eq!(style & (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT), WS_EX_NOACTIVATE | WS_EX_TRANSPARENT);
        }
        p.until = Some(Instant::now());
        p.tick();
        assert_eq!(unsafe { IsWindowVisible(h) }, 0);
    }
}
