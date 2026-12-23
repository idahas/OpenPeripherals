//! Additional hardware support. Only discovery runs automatically.
pub mod camera;
pub mod display;
pub mod native;
pub mod openrgb;
pub mod pad;
use crate::discovery::Device;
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
fn scale(c: [u8; 3], level: u8) -> [u8; 3] {
    c.map(|v| (u16::from(v) * u16::from(level.min(100)) / 100) as u8)
}
pub fn merge(
    mut list: Vec<Device>,
    extra: &[Device],
    hide: bool,
) -> (Vec<Device>, std::collections::BTreeMap<String, String>) {
    let mut map = std::collections::BTreeMap::new();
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
        let (list, map) = merge(audio.clone(), &extra, false);
        assert_eq!(list.len(), 3);
        assert_eq!(map["audio"], "ddc:1");
        let (list, map) = merge(audio, &extra, true);
        assert_eq!(list.len(), 1);
        assert!(map.is_empty());
    }
}
