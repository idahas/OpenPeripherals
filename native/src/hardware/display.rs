//! Match the active Windows display path to one physical DDC/CI target.
//! A cloned output or an ambiguous handle never receives a write.
use super::{Control, Device};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{Devices::Display::*, Foundation::*, Graphics::Gdi::*};

fn name(buf: &[u16]) -> String {
    String::from_utf16_lossy(buf.split(|&v| v == 0).next().unwrap_or_default())
        .trim()
        .to_owned()
}
fn paths() -> Vec<(String, String, String)> {
    let (mut n, mut m) = (0, 0);
    // SAFETY: all buffers are sized from Windows and used only on success.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut m) != 0 {
            return vec![];
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut n,
            paths.as_mut_ptr(),
            &mut m,
            modes.as_mut_ptr(),
            null_mut(),
        ) != 0
        {
            return vec![];
        }
        paths
            .into_iter()
            .take(n as usize)
            .filter_map(|p| {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                source.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of_val(&source) as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                };
                target.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of_val(&target) as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                };
                if DisplayConfigGetDeviceInfo(&mut source.header) != 0
                    || DisplayConfigGetDeviceInfo(&mut target.header) != 0
                {
                    return None;
                }
                let path = name(&target.monitorDevicePath);
                let model = name(&target.monitorFriendlyDeviceName);
                (!path.is_empty()).then(|| {
                    (
                        format!("ddc:{path}"),
                        if model.is_empty() {
                            "Display".into()
                        } else {
                            model
                        },
                        name(&source.viewGdiDeviceName),
                    )
                })
            })
            .collect()
    }
}
pub fn list() -> Vec<Device> {
    paths()
        .into_iter()
        .map(|(id, model, _)| super::device(id, "Display", model))
        .collect()
}
unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of_val(&info) as u32;
    // SAFETY: the caller passes a live Vec to synchronous EnumDisplayMonitors.
    unsafe {
        if GetMonitorInfoW(h, &mut info.monitorInfo) != 0 {
            (*(data as *mut Vec<(HMONITOR, String)>)).push((h, name(&info.szDevice)));
        }
    }
    1
}
struct Monitor(HANDLE);
impl Drop for Monitor {
    fn drop(&mut self) {
        unsafe {
            DestroyPhysicalMonitor(self.0);
        }
    }
}
impl Monitor {
    fn open(id: &str) -> Option<Self> {
        let all = paths();
        let (_, _, gdi) = all.iter().find(|p| p.0 == id)?;
        if all.iter().filter(|p| &p.2 == gdi).count() != 1 {
            return None;
        }
        let mut list = Vec::<(HMONITOR, String)>::new();
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(collect),
                (&mut list as *mut _) as isize,
            );
            let (h, _) = list.into_iter().find(|p| &p.1 == gdi)?;
            let mut n = 0;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n) == 0 || n != 1 {
                return None;
            }
            let mut monitor = PHYSICAL_MONITOR::default();
            if GetPhysicalMonitorsFromHMONITOR(h, 1, &mut monitor) == 0 {
                return None;
            }
            Some(Self(monitor.hPhysicalMonitor))
        }
    }
    fn get(&self, code: u8) -> Option<(u32, u32)> {
        let (mut v, mut max) = (0, 0);
        (unsafe { GetVCPFeatureAndVCPFeatureReply(self.0, code, null_mut(), &mut v, &mut max) }
            != 0)
            .then_some((v, max))
    }
    fn inputs(&self) -> Vec<u32> {
        let mut n = 0;
        unsafe {
            if GetCapabilitiesStringLength(self.0, &mut n) == 0 || !(1..=16384).contains(&n) {
                return vec![];
            }
            let mut data = vec![0; n as usize];
            if CapabilitiesRequestAndCapabilitiesReply(self.0, data.as_mut_ptr(), n) == 0 {
                return vec![];
            }
            inputs(&String::from_utf8_lossy(&data))
        }
    }
}
fn inputs(s: &str) -> Vec<u32> {
    let lower = s.to_ascii_lowercase();
    let Some((_, body)) = lower.split_once("vcp(") else {
        return vec![];
    };
    let mut depth = 0;
    for (i, c) in body.char_indices() {
        if depth == 0
            && (i == 0 || !body.as_bytes()[i - 1].is_ascii_hexdigit())
            && body[i..].starts_with("60(")
        {
            let Some((codes, _)) = body[i + 3..].split_once(')') else {
                return vec![];
            };
            return codes
                .split_whitespace()
                .filter_map(|s| u32::from_str_radix(s, 16).ok())
                .filter(|v| matches!(v,1..=4|15..=18))
                .take(8)
                .collect();
        }
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => break,
            ')' => depth -= 1,
            _ => {}
        }
    }
    vec![]
}
fn label(v: u32) -> &'static str {
    match v {
        1 => "VGA 1",
        2 => "VGA 2",
        3 => "DVI 1",
        4 => "DVI 2",
        15 => "DP 1",
        16 => "DP 2",
        17 => "HDMI 1",
        _ => "HDMI 2",
    }
}
pub fn controls(id: &str, write: Option<(i32, i32)>) -> Result<Vec<Control>, String> {
    let m = Monitor::open(id)
        .ok_or("No unique physical screen. Check the connection or extend the desktop.")?;
    if let Some((code, v)) = write {
        let allowed = match code {
            16 | 18 => m
                .get(code as u8)
                .is_some_and(|(_, max)| max > 0 && max <= 65535 && (0..=max as i32).contains(&v)),
            96 => m.inputs().contains(&(v as u32)),
            _ => false,
        };
        if !allowed || unsafe { SetVCPFeature(m.0, code as u8, v as u32) } == 0 {
            return Err("Display declined the change. Check DDC/CI and picture mode.".into());
        }
        if code == 96 {
            return Ok(vec![]);
        }
    }
    let mut rows = vec![];
    for (code, title) in [(16, "Brightness"), (18, "Contrast")] {
        if let Some((v, max)) = m.get(code)
            && max > 0
            && max <= 65535
            && v <= max
        {
            rows.push(Control::new(code as i32, title, 0, max as i32, v as i32));
        }
    }
    if let Some((v, _)) = m.get(96) {
        let mut row = Control::new(96, "Input source", 0, 255, v as i32);
        row.options = m
            .inputs()
            .into_iter()
            .map(|x| (x as i32, label(x).into()))
            .collect();
        if !row.options.is_empty() {
            rows.push(row)
        }
    }
    if let Some((code, v)) = write
        && !rows.iter().any(|r| r.key == code && r.value == v)
    {
        return Err("The monitor did not confirm the value. Refresh to check picture mode.".into());
    }
    if rows.is_empty() {
        return Err("No controls reported. Enable DDC/CI in your monitor menu and refresh.".into());
    }
    Ok(rows)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sources_only_from_vcp() {
        assert_eq!(
            inputs("(vcp(10 12 14(60 01) 60(0F 11 12 FF) 62))"),
            [15, 17, 18]
        );
        assert!(inputs("vcp(160(11))").is_empty());
    }
}
