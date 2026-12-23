//! The colour of what is on the main screen. Only a tiny picture is taken, and only its one
//! colour is kept.
use std::ptr::null_mut;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN},
};

const W: i32 = 48;
const H: i32 = 27;

pub struct Eye {
    screen: HDC,
    memory: HDC,
    picture: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u8,
    now: [f32; 3],
}

impl Eye {
    pub fn open() -> Option<Self> {
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return None;
            }
            let memory = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (W, H);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let mut bits = null_mut();
            let picture = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if picture.is_null() || bits.is_null() {
                DeleteDC(memory);
                ReleaseDC(null_mut(), screen);
                return None;
            }
            let before = SelectObject(memory, picture);
            SetStretchBltMode(memory, COLORONCOLOR);
            Some(Eye { screen, memory, picture, before, bits: bits.cast(), now: [0.; 3] })
        }
    }

    /// Glides to the colour of this moment. Nothing if Windows shows no picture, as while locked.
    pub fn look(&mut self) -> Option<[u8; 3]> {
        let all = unsafe {
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            if StretchBlt(self.memory, 0, 0, W, H, self.screen, 0, 0, w, h, SRCCOPY) == 0 {
                return None;
            }
            GdiFlush();
            std::slice::from_raw_parts(self.bits, (W * H * 4) as usize)
        };
        let to = colour(all);
        for (n, t) in self.now.iter_mut().zip(to) {
            *n += (t - *n) * 0.35;
        }
        Some(self.now.map(|v| v.round() as u8))
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memory, self.before);
            DeleteObject(self.picture);
            DeleteDC(self.memory);
            ReleaseDC(null_mut(), self.screen);
        }
    }
}

/// Vivid parts count more than grey ones, and a lamp shows the colour stronger than a screen.
fn colour(bgra: &[u8]) -> [f32; 3] {
    let (mut sum, mut weights) = ([0f32; 3], 0f32);
    for p in bgra.chunks_exact(4) {
        let c = [p[2], p[1], p[0]].map(f32::from);
        let (high, low) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let weight = 0.1 + (high - low) / 255.;
        (0..3).for_each(|i| sum[i] += c[i] * weight);
        weights += weight;
    }
    let mean = sum.map(|s| s / weights.max(0.001));
    let grey = mean.iter().sum::<f32>() / 3.;
    mean.map(|v| (grey + (v - grey) * 1.6).clamp(0., 255.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vivid_parts_win() {
        // Grey with a quarter of red.
        let picture: Vec<u8> = (0..400).flat_map(|i| if i % 4 == 0 { [0, 0, 255, 0] } else { [60, 60, 60, 0] }).collect();
        let [r, g, b] = colour(&picture);
        assert!(r > 180. && g < 40. && b < 40., "{r} {g} {b}");
        assert_eq!(colour(&[0; 16]), [0.; 3]);
        assert_eq!(colour(&[90; 16]).map(f32::round), [90.; 3]);
    }

    #[test]
    fn a_look_does_not_take_long() {
        let Some(mut e) = Eye::open() else { return };
        let start = std::time::Instant::now();
        (0..5).for_each(|_| { e.look(); });
        assert!(start.elapsed().as_millis() < 1500, "{:?}", start.elapsed());
    }
}
