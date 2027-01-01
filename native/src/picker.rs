use crate::{App, MainWindow, Peripheral};
use openperipherals::{
    discovery::Device,
    sound::{Kind, Sound},
};
use slint::Global;

// Use a playback endpoint as a label only. Hardware controls remain gated by the engine.
pub fn audio_headset(ui: &MainWindow, sound: &Sound) {
    let headset = sound
        .listening()
        .filter(|d| d.kind == Kind::Headset)
        .or_else(|| sound.outputs.iter().find(|d| d.kind == Kind::Headset));
    let label = headset.map(|d| {
        if d.maker.is_empty() {
            &d.name
        } else {
            &d.maker
        }
    });
    App::get(ui).set_audio_headset(label.map(String::as_str).unwrap_or_default().into());
}

/// Keep the current device selected across reordering. Row zero always leads
/// back to the original headset and software audio controls.
/// While no headset is here, row zero stands for the default output, so it is not listed twice.
/// One with lights or a display menu keeps its row for those.
#[allow(dead_code)]
pub fn without_default(devices: &mut Vec<Device>, targets: &std::collections::BTreeMap<String, String>, sound: Option<&Sound>) {
    if let Some(out) = sound.and_then(|s| s.output.as_ref()) {
        devices.retain(|d| d.id != *out || targets.contains_key(&d.id) || is_inzone(&d.name));
    }
}

#[allow(dead_code)]
pub fn update(ui: &MainWindow, devices: &[Device]) {
    update_targets(ui, devices, &Default::default(), &Default::default(), &Default::default())
}

/// Percent by device, and whether it charges.
pub type Levels = std::collections::BTreeMap<String, (u8, bool)>;

pub fn is_inzone(name:&str)->bool {
    name.to_ascii_lowercase().contains("inzone h9 ii - game")
}

pub fn update_targets(
    ui: &MainWindow,
    devices: &[Device],
    targets: &std::collections::BTreeMap<String, String>,
    levels: &Levels,
    left: &std::collections::BTreeMap<String, String>,
) {
    let level = |id: &str| levels.get(id).map_or((-1, false), |(l, c)| (i32::from(*l), *c));
    let target = |id: &String, light| targets.get(id).filter(|t| t.starts_with("rgb:") == light).map_or("", String::as_str).into();
    let left = |id: &str| left.get(id).map_or("", String::as_str).into();
    let selected = ui.get_selected_id();
    let mut index = 0;
    let mut rows = vec![Peripheral {
        kind: "Headset".into(),
        battery: level("").0,
        charging: level("").1,
        left: left(""),
        ..Default::default()
    }];
    for d in devices {
        let (first, second) = match d.kind {
            "Mouse" => ("Side buttons", "Wheel"),
            "Keyboard" => ("WASD", "Shortcuts"),
            "Microphone" => ("Grille", "Stand"),
            "Display" | "Camera" | "Controller" | "RGB" => ("", ""),
            "Speakers" | "Headphones" | "Screen" => ("Equalizer", "Volume"),
            _ => continue,
        };
        if selected == d.id.as_str() {
            index = rows.len() as i32;
        }
        rows.push(Peripheral {
            orb: d.kind == "Microphone" && d.name.to_ascii_lowercase().contains("yeti orb"),
            g502: d.kind == "Mouse" && d.name.to_ascii_uppercase().contains("G502"),
            hardware: target(&d.id, false),
            light: target(&d.id, true),
            id: d.id.as_str().into(),
            kind: d.kind.into(),
            icon: d.kind.to_ascii_lowercase().into(),
            model: if d.kind=="Headphones" && is_inzone(&d.name) { "INZONE H9 II".into() } else { d.name.as_str().into() },
            receiver: d.receiver,
            first: first.into(),
            second: second.into(),
            battery: level(&d.id).0,
            charging: level(&d.id).1,
            left: left(&d.id),
        });
    }
    let has = |kind| devices.iter().any(|d| d.kind == kind);
    App::get(ui).set_has_mouse(has("Mouse"));
    App::get(ui).set_has_keyboard(has("Keyboard"));
    ui.invoke_refresh_devices(rows.as_slice().into(), index);
}
