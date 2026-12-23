//! DirectShow camera properties. Enumeration binds only the property bag.
//! The camera filter is opened on demand, without building a capture graph.
use super::{Control, Device};
use windows::{
    Win32::{
        Media::{
            DirectShow::*,
            MediaFoundation::{CLSID_SystemDeviceEnum, CLSID_VideoInputDeviceCategory},
        },
        System::{
            Com::{StructuredStorage::IPropertyBag, *},
            Variant::*,
        },
    },
    core::{Interface, w},
};

unsafe fn string(p: windows::core::PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}
fn enumerate() -> windows::core::Result<Vec<(Device, IMoniker)>> {
    unsafe {
        let ctx = CreateBindCtx(0)?;
        let dev: ICreateDevEnum =
            CoCreateInstance(&CLSID_SystemDeviceEnum, None, CLSCTX_INPROC_SERVER)?;
        let mut iter = None;
        dev.CreateClassEnumerator(&CLSID_VideoInputDeviceCategory, &mut iter, 0)?;
        let mut result = vec![];
        if let Some(iter) = iter {
            let mut item = [None];
            while iter.Next(&mut item, None).is_ok() {
                let Some(m) = item[0].take() else { break };
                let Ok(path) = m.GetDisplayName(&ctx, None) else {
                    continue;
                };
                let path = string(path);
                if path.is_empty() {
                    continue;
                }
                let mut name = String::new();
                if let Ok(bag) = m.BindToStorage::<_, _, IPropertyBag>(&ctx, None) {
                    let mut v = VARIANT::default();
                    if bag.Read(w!("FriendlyName"), &mut v, None).is_ok()
                        && let Ok(p) = VariantToStringAlloc(&v)
                    {
                        name = string(p);
                    }
                    let _ = VariantClear(&mut v);
                }
                if name.is_empty() {
                    name = "Webcam".into()
                }
                result.push((super::device(format!("cam:{path}"), "Camera", name), m));
            }
        }
        Ok(result)
    }
}
pub fn list() -> Vec<Device> {
    enumerate()
        .unwrap_or_default()
        .into_iter()
        .map(|(d, _)| d)
        .collect()
}
pub fn controls(id: &str, write: Option<(i32, i32, bool)>) -> Result<Vec<Control>, String> {
    let (_, m) = enumerate()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|(d, _)| d.id == id)
        .ok_or("Camera disconnected.")?;
    let filter: IBaseFilter = unsafe {
        let ctx = CreateBindCtx(0).map_err(|e| e.to_string())?;
        m.BindToObject(&ctx, None)
            .map_err(|_| "Camera busy or unavailable. Check camera privacy settings.")?
    };
    let mut rows = vec![];
    let mut sent = false;
    macro_rules! read {
        ($api:ty,$items:expr) => {
            if let Ok(api) = filter.cast::<$api>() {
                for (key, prop, title) in $items {
                    let (mut lo, mut hi, mut step, mut default, mut caps, mut value, mut flags) =
                        (0, 0, 0, 0, 0, 0, 0);
                    unsafe {
                        if api
                            .GetRange(prop, &mut lo, &mut hi, &mut step, &mut default, &mut caps)
                            .is_err()
                            || hi <= lo
                            || api.Get(prop, &mut value, &mut flags).is_err()
                        {
                            continue;
                        }
                        if let Some((k, v, auto)) = write
                            && k == key
                        {
                            let flag = if auto { 1 } else { 2 };
                            if caps & flag == 0 || !(lo..=hi).contains(&v) {
                                return Err("Unsupported camera value.".into());
                            }
                            api.Set(prop, v, flag)
                                .map_err(|_| "Camera declined the change.")?;
                            sent = true;
                            api.Get(prop, &mut value, &mut flags)
                                .map_err(|_| "Cannot confirm the change.")?;
                        }
                        let mut row = Control::new(key, title, lo, hi, value);
                        row.step = step.max(1);
                        row.auto = flags & 1 != 0;
                        row.switchable = caps & 3 == 3;
                        rows.push(row);
                    }
                }
            }
        };
    }
    read!(
        IAMCameraControl,
        [
            (1, CameraControl_Exposure.0, "Exposure"),
            (2, CameraControl_Focus.0, "Focus"),
            (3, CameraControl_Zoom.0, "Zoom")
        ]
    );
    read!(
        IAMVideoProcAmp,
        [
            (4, VideoProcAmp_Brightness.0, "Brightness"),
            (5, VideoProcAmp_Contrast.0, "Contrast"),
            (6, VideoProcAmp_Saturation.0, "Saturation"),
            (7, VideoProcAmp_WhiteBalance.0, "White balance")
        ]
    );
    if write.is_some() && !sent {
        return Err("That setting is no longer available.".into());
    }
    if rows.is_empty() {
        return Err("This camera reports no adjustable controls.".into());
    }
    Ok(rows)
}
