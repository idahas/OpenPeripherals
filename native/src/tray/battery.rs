//! The same 32px artwork is used for Windows and the Settings swatches.
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub id: String,
    pub mouse: bool,
    pub level: u8,
    pub tooltip: String,
    pub style: u8,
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
        Icon::from_rgba(pixels(self.style, self.mouse, self.level), 32, 32).ok()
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

pub fn pixels(style: u8, mouse: bool, level: u8) -> Vec<u8> {
    let accent = if level <= 15 {
        [255, 100, 103, 255]
    } else if mouse {
        [94, 225, 222, 255]
    } else {
        [255, 184, 59, 255]
    };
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
                if (x.abs() - 10.).max(0.).hypot((y.abs() - 10.).max(0.)) < 6. {
                    color = ink;
                    let scale = if digits.len() == 3 { 2 } else { 4 };
                    let col = col - (32 - (4 * digits.len() as i32 - 1) * scale) / 2;
                    let row = row - 5;
                    if col >= 0 && (0..20).contains(&row) {
                        let j = (col / scale) as usize;
                        if let Some(&v) = digits.as_bytes().get(j / 4)
                            && j % 4 < 3
                            && DIGITS[(v - b'0') as usize][row as usize / 4] & (4 >> (j % 4)) != 0
                        {
                            color = white;
                        }
                    }
                    if row >= 22 && x.abs() < 11. {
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
                    if x.abs() < 15. && row >= 25 && row < 31 {
                        color = if col as f32 - 1. < 30. * level as f32 / 100. {
                            accent
                        } else {
                            [69, 101, 110, 255]
                        };
                    }
                    if x.abs() < 14. && row < 24 {
                        color = ink;
                    }
                    (x * 0.78, (y + 4.) * 0.78)
                } else {
                    (x, y)
                };
                let shape = if mouse {
                    x.hypot((y.abs() - 2.).max(0.)) < 6.5 && !(x.abs() < 1.6 && y < -0.5)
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
    fn tray_styles_and_readings_are_distinct() {
        for style in 0..3 {
            let mouse = pixels(style, true, 62);
            assert_eq!(mouse.len(), 4096);
            assert_ne!(mouse, pixels(style, false, 62));
            assert_ne!(mouse, pixels(style, true, 100));
            assert_ne!(mouse, pixels(style, true, 0));
        }
    }
}
