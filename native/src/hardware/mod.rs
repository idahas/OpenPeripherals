//! Additional hardware support. Only discovery runs automatically.
pub mod camera;
pub mod display;
pub mod pad;
pub mod rgb;
use crate::discovery::Device;
use std::collections::BTreeMap;
pub fn device(id: String, kind: &'static str, name: String) -> Device {
    Device {
        id,
        kind,
        name,
        receiver: false,
    }
}
pub struct Control {
    pub key: i32,
    pub title: String,
    pub low: i32,
    pub high: i32,
    pub value: i32,
    pub step: i32,
    pub auto: bool,
    pub switchable: bool,
    pub options: Vec<(i32, String)>,
}
impl Control {
    fn new(key: i32, title: &str, low: i32, high: i32, value: i32) -> Self {
        Self {
            key,
            title: title.into(),
            low,
            high,
            value,
            step: 1,
            auto: false,
            switchable: false,
            options: vec![],
        }
    }
}
/// Displays belong to a screen of the sound list, and lights to a mouse or keyboard. The map says
/// which. `homes`: the USB device of each light.
pub fn merge(
    mut list: Vec<Device>,
    extra: &[Device],
    homes: &BTreeMap<String, String>,
    hide: bool,
) -> (Vec<Device>, BTreeMap<String, String>) {
    let mut map = BTreeMap::new();
    if hide {
        list.retain(|d| d.kind != "Screen");
    }
    for d in extra {
        if d.kind == "Display" {
            if hide {
                continue;
            }
            if let Some(screen) = list
                .iter()
                .find(|x| x.kind == "Screen" && x.name.eq_ignore_ascii_case(&d.name))
                && extra
                    .iter()
                    .filter(|x| x.kind == "Display" && x.name.eq_ignore_ascii_case(&d.name))
                    .count()
                    == 1
            {
                map.insert(screen.id.clone(), d.id.clone());
                continue;
            }
        }
        if d.kind == "RGB"
            && let Some(home) = homes.get(&d.id)
            && list.iter().any(|x| x.id == *home)
            && !map.contains_key(home)
        {
            map.insert(home.clone(), d.id.clone());
            continue;
        }
        list.push(d.clone());
    }
    list.sort_by_key(|d| (d.kind, d.name.to_lowercase(), d.id.clone()));
    (list, map)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screens_are_optional_and_matched_by_name() {
        let audio = vec![device("audio".into(), "Screen", "Desk".into())];
        let extra = [
            device("ddc:1".into(), "Display", "Desk".into()),
            device("ddc:2".into(), "Display", "Spare".into()),
            device("cam:x".into(), "Camera", "Camera".into()),
        ];
        let (list, map) = merge(audio.clone(), &extra, &BTreeMap::new(), false);
        assert_eq!(list.len(), 3);
        assert_eq!(map["audio"], "ddc:1");
        let (list, map) = merge(audio, &extra, &BTreeMap::new(), true);
        assert_eq!(list.len(), 1);
        assert!(map.is_empty());
    }
    #[test]
    fn lights_join_their_mouse() {
        let mice = vec![device("usb1".into(), "Mouse", "Viper".into())];
        let lights = ["rgb:1", "rgb:2", "rgb:3"].map(|i| device(i.into(), "RGB", i.into()));
        let homes = [("rgb:1", "usb1"), ("rgb:2", "usb2")].map(|(a, b)| (a.to_string(), b.to_string())).into();
        let (list, map) = merge(mice, &lights, &homes, false);
        assert_eq!(list.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["usb1", "rgb:2", "rgb:3"]);
        assert_eq!(map["usb1"], "rgb:1");
    }
}
