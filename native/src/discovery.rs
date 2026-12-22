//! Read-only Windows discovery. Never open input devices or issue HID reports.
use crate::sound::{Kind, Sound};
use std::collections::BTreeMap;
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, Properties::*},
    Foundation::DEVPROPKEY,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Device {
    pub id: String,
    pub kind: &'static str,
    pub name: String,
    pub receiver: bool,
}

fn property(node: u32, key: &DEVPROPKEY) -> String {
    let mut buffer = [0u16; 512];
    let mut size = size_of_val(&buffer) as u32;
    let mut ty = 0;
    // SAFETY: the aligned output buffer has size bytes and is zero initialized.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(node, key, &mut ty, buffer.as_mut_ptr().cast(), &mut size, 0)
    };
    if result != CR_SUCCESS || ty != DEVPROP_TYPE_STRING {
        return String::new();
    }
    String::from_utf16_lossy(&buffer)
        .trim_end_matches('\0')
        .trim()
        .into()
}

// Composite devices expose several HID collections. Walk up to the physical
// USB device, skipping interface nodes, so each receiver gets just one entry.
fn usb_parent(mut node: u32) -> Option<(String, u32)> {
    for _ in 0..6 {
        let mut parent = 0;
        let mut id = [0u16; 256];
        // SAFETY: parent and id are writable, length is in UTF-16 code units.
        unsafe {
            if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS
                || CM_Get_Device_IDW(parent, id.as_mut_ptr(), id.len() as u32, 0) != CR_SUCCESS
            {
                return None;
            }
        }
        let id = String::from_utf16_lossy(&id)
            .trim_end_matches('\0')
            .to_ascii_uppercase();
        if id.starts_with("USB\\VID_") && !id.contains("&MI_") {
            return Some((id, parent));
        }
        node = parent;
    }
    None
}

/// Match a HID collection path to the exact USB instance used in the picker.
pub fn parent_id(path: &str) -> Option<String> {
    let path = path.strip_prefix(r"\\?\")?.split("#{").next()?.replace('#', "\\");
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut node = 0;
    // SAFETY: NUL-terminated instance ID and writable output.
    if unsafe { CM_Locate_DevNodeW(&mut node, wide.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
        return None;
    }
    usb_parent(node).map(|p| p.0)
}

#[derive(Default)]
struct Input {
    mouse: bool,
    keyboard: bool,
    friendly: String,
    bus: String,
}

impl Input {
    fn device(self, id: String) -> Option<Device> {
        let receiver = self.bus.to_ascii_lowercase().contains("receiver");
        let name = if self.friendly.is_empty() || self.friendly == "USB Composite Device" {
            self.bus
        } else {
            self.friendly
        };
        let hint = name.to_ascii_lowercase();
        let kind = match (self.mouse, self.keyboard) {
            (true, false) => "Mouse",
            (false, true) => "Keyboard",
            (true, true) if hint.contains("g502") || hint.contains("mouse") => "Mouse",
            (true, true)
                if ["g915", "qk61", "keyboard"]
                    .iter()
                    .any(|k| hint.contains(k)) =>
            {
                "Keyboard"
            }
            // Unknown composite receivers may serve both roles. Don't invent a pairing.
            _ => return None,
        };
        let name = if name.is_empty() {
            format!("USB {kind}")
        } else {
            name
        };
        Some(Device {
            id,
            kind,
            name,
            receiver,
        })
    }
}

/// A failed enumeration is distinct from a successful empty scan.
pub fn inputs() -> Option<Vec<Device>> {
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let filter = windows_sys::core::w!("HID");
    let mut len = 0;
    // SAFETY: filter is NUL terminated. The second call receives the allocated
    // length, and a hotplug race resulting in a short buffer is retried next scan.
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, filter, flags) } != CR_SUCCESS {
        return None;
    }
    let mut ids = vec![0u16; len as usize];
    if unsafe { CM_Get_Device_ID_ListW(filter, ids.as_mut_ptr(), len, flags) } != CR_SUCCESS {
        return None;
    }
    let mut groups = BTreeMap::new();
    for id in ids.split_inclusive(|v| *v == 0).filter(|id| id.len() > 1) {
        let mut node = 0;
        // SAFETY: each list element includes its terminating NUL.
        if unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) }
            != CR_SUCCESS
        {
            continue;
        }
        let class = property(node, &DEVPKEY_Device_Class);
        if !matches!(class.as_str(), "Mouse" | "Keyboard") {
            continue;
        }
        let Some((id, parent)) = usb_parent(node) else {
            continue;
        };
        let input = groups.entry(id).or_insert_with(|| Input {
            friendly: property(parent, &DEVPKEY_Device_FriendlyName),
            bus: property(parent, &DEVPKEY_Device_BusReportedDeviceDesc),
            ..Default::default()
        });
        input.mouse |= class == "Mouse";
        input.keyboard |= class == "Keyboard";
    }
    Some(
        groups
            .into_iter()
            .filter_map(|(id, input)| input.device(id))
            .collect(),
    )
}

pub fn inventory(usb: &[Device], audio: Option<&Sound>) -> Vec<Device> {
    let mut devices = usb.to_vec();
    if let Some(audio) = audio {
        for endpoint in audio.inputs.iter().chain(&audio.outputs) {
            let kind = match endpoint.kind {
                Kind::Microphone => "Microphone",
                Kind::Speakers => "Speakers",
                _ => continue,
            };
            let name = if endpoint.maker.is_empty() {
                &endpoint.name
            } else {
                &endpoint.maker
            };
            devices.push(Device {
                id: endpoint.id.clone(),
                kind,
                name: name.clone(),
                receiver: false,
            });
        }
    }
    devices.sort_by_key(|d| {
        (
            match d.kind {
                "Mouse" => 0,
                "Keyboard" => 1,
                "Microphone" => 2,
                _ => 3,
            },
            d.name.clone(),
            d.id.clone(),
        )
    });
    devices
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn composite_devices_are_not_double_counted() {
        for (bus, friendly, expected) in [
            ("QK61HE-AL", "USB Composite Device", Some("Keyboard")),
            ("USB Receiver", "G502 LIGHTSPEED", Some("Mouse")),
            ("USB Receiver", "G915 TKL", Some("Keyboard")),
            ("USB Receiver", "", None),
        ] {
            let input = Input {
                mouse: true,
                keyboard: true,
                friendly: friendly.into(),
                bus: bus.into(),
            };
            let found = input.device("id".into());
            assert_eq!(found.as_ref().map(|d| d.kind), expected);
            if let Some(d) = found {
                assert_eq!(d.receiver, bus == "USB Receiver");
                assert_eq!(d.name, if d.receiver { friendly } else { bus });
            }
        }
    }
    #[test]
    fn audio_does_not_duplicate_headsets_or_displays() {
        let endpoint = |kind, name: &str| crate::sound::Device {
            kind,
            id: name.into(),
            maker: name.into(),
            name: String::new(),
            equalizer: false,
        };
        let audio = Sound {
            inputs: vec![
                endpoint(Kind::Headset, "G733"),
                endpoint(Kind::Microphone, "Yeti Orb"),
            ],
            outputs: vec![
                endpoint(Kind::Screen, "Display"),
                endpoint(Kind::Speakers, "Pebble V3"),
                endpoint(Kind::Virtual, "Cable"),
            ],
            ..Default::default()
        };
        let found = inventory(&[], Some(&audio));
        assert_eq!(
            found.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["Yeti Orb", "Pebble V3"]
        );
        assert!(inventory(&[], Some(&Sound::default())).is_empty());
    }
}
