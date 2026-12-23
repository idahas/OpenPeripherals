//! The same 32px artwork is used for Windows and the Settings swatches.
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub id: String,
    /// 0: headset, 1: mouse, 2: keyboard.
    pub kind: u8,
    pub level: u8,
    pub tooltip: String,
    pub style: u8,
    pub color: [u8; 3],
}

/// What each kind of device has until the user chooses something else.
pub const USUAL: [[u8; 3]; 3] = [[255, 184, 59], [94, 225, 222], [196, 160, 255]];

/// The colour of a battery. One that is nearly empty is always red.
pub fn color(own: &[Option<[u8; 3]>; 3], by_charge: bool, kind: u8, level: u8) -> [u8; 3] {
    let kind = kind.min(2) as usize;
    match level {
        0..=15 => [255, 100, 103],
        16..=35 if by_charge => [255, 154, 60],
        36..=60 if by_charge => [255, 224, 77],
        _ if by_charge => [75, 224, 122],
        _ => own[kind].unwrap_or(USUAL[kind]),
    }
}

pub(super) struct Entry {
    pub battery: Battery,
    icon: TrayIcon,
}

impl Entry {
    pub fn new(battery: Battery) -> Option<Self> {
        let icon = TrayIconBuilder::new()
            .with_icon(battery.icon()?)
            .with_tooltip(&battery.tooltip)
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        Some(Self { battery, icon })
    }

    pub fn update(&mut self, next: Battery) {
        if self.battery == next {
            return;
        }
        let Some(icon) = next.icon() else { return };
        if self.icon.set_icon(Some(icon)).is_ok()
            && self.icon.set_tooltip(Some(&next.tooltip)).is_ok()
        {
            self.battery = next;
        }
    }
}

impl Battery {
    fn icon(&self) -> Option<Icon> {
        Icon::from_rgba(pixels(self.style, self.kind, self.level, self.color), 32, 32).ok()
    }
}

// 3x5 digits remain readable after Windows downsamples to 16px.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 2, 2, 2],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

/// The picture fills all it gets, since Windows shows it no larger than its place next to the clock.
pub fn pixels(style: u8, kind: u8, level: u8, [r, g, b]: [u8; 3]) -> Vec<u8> {
    let accent = [r, g, b, 255];
    let ink = [12, 39, 49, 255];
    let white = [237, 251, 255, 255];
    let digits = level.min(100).to_string();
    let mut buffer = Vec::with_capacity(4096);
    for row in 0..32 {
        for col in 0..32 {
            let x = col as f32 - 15.5;
            let y = row as f32 - 15.5;
            let d = x.hypot(y);
            let mut color = [0; 4];
            if style == 0 {
                if (x.abs() - 12.).max(0.).hypot((y.abs() - 12.).max(0.)) < 4.5 {
                    color = ink;
                    // Three digits are narrower, but just as high.
                    let wide = if digits.len() == 3 { 2.7 } else { 4. };
                    let col = (col as f32 + 0.5 - (32. - (4 * digits.len()) as f32 * wide + wide) / 2.) / wide;
                    let row = row - 1;
                    if col >= 0. && (0..25).contains(&row) {
                        let j = col as usize;
                        if let Some(&v) = digits.as_bytes().get(j / 4)
                            && j % 4 < 3
                            && DIGITS[(v - b'0') as usize][row as usize / 5] & (4 >> (j % 4)) != 0
                        {
                            color = white;
                        }
                    }
                    if row >= 26 && x.abs() < 14. {
                        color = accent;
                    }
                }
            } else {
                if style == 1 && d <= 16. {
                    color = ink;
                    if d > 12. {
                        let progress =
                            x.atan2(-y).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                        color = if progress < level as f32 / 100. {
                            accent
                        } else {
                            [69, 101, 110, 255]
                        };
                    }
                }
                let (x, y) = if style == 2 {
                    if row >= 26 {
                        color = if (col as f32) < 32. * level as f32 / 100. {
                            accent
                        } else {
                            [69, 101, 110, 255]
                        };
                    }
                    if row < 25 {
                        color = ink;
                    }
                    (x * 0.74, (y + 3.5) * 0.74)
                } else {
                    (x * 0.88, y * 0.88)
                };
                let shape = if kind == 1 {
                    x.hypot((y.abs() - 2.).max(0.)) < 6.5 && !(x.abs() < 1.6 && y < -0.5)
                } else if kind == 2 {
                    let hole = ((-3.6..-1.).contains(&y) && (x + 8.5).rem_euclid(4.) < 1.8) || ((1.2..3.4).contains(&y) && x.abs() < 4.6);
                    x.abs() < 9.4 && y.abs() < 5.6 && !hole
                } else {
                    let r = x.hypot(y);
                    (y <= 0. && (5.5..=9.).contains(&r))
                        || (y >= 0. && y < 7. && (4.0..=9.0).contains(&x.abs()))
                };
                if shape {
                    color = white;
                }
            }
            buffer.extend_from_slice(&color);
        }
    }
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours() {
        let own = [None, Some([1, 2, 3]), None];
        assert_eq!(color(&own, false, 1, 62), [1, 2, 3]);
        assert_eq!(color(&own, false, 0, 62), USUAL[0]);
        assert_eq!(color(&own, false, 1, 9), color(&own, true, 0, 9), "nearly empty is red");
        let by = |l| color(&own, true, 1, l);
        assert!(by(90) != by(50) && by(50) != by(30) && by(30) != by(10));
    }

    #[test]
    fn tray_styles_and_readings_are_distinct() {
        let pixels = |style, kind, level| pixels(style, kind, level, USUAL[kind as usize]);
        for style in 0..3 {
            let mouse = pixels(style, 1, 62);
            assert_eq!(mouse.len(), 4096);
            assert_ne!(mouse, pixels(style, 0, 62));
            assert_ne!(mouse, pixels(style, 2, 62));
            assert_ne!(pixels(style, 0, 62), pixels(style, 2, 62));
            assert_ne!(mouse, pixels(style, 1, 100));
            assert_ne!(mouse, pixels(style, 1, 0));
            // It reaches every edge.
            let seen = |x: usize, y: usize| mouse[4 * (32 * y + x) + 3] != 0;
            assert!((0..32).any(|i| seen(i, 0)) && (0..32).any(|i| seen(i, 31)) && (0..32).any(|i| seen(0, i)) && (0..32).any(|i| seen(31, i)));
        }
    }
}
