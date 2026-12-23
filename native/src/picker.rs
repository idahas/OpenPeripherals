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
#[allow(dead_code)]
pub fn update(ui: &MainWindow, devices: &[Device]) {
    update_targets(ui, devices, &Default::default())
}
pub fn update_targets(
    ui: &MainWindow,
    devices: &[Device],
    targets: &std::collections::BTreeMap<String, String>,
) {
    let selected = ui.get_selected_id();
    let mut index = 0;
    let mut rows = vec![Peripheral {
        kind: "Headset".into(),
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
            hardware: targets.get(&d.id).map_or("", String::as_str).into(),
            id: d.id.as_str().into(),
            kind: d.kind.into(),
            icon: d.kind.to_ascii_lowercase().into(),
            model: d.name.as_str().into(),
            receiver: d.receiver,
            first: first.into(),
            second: second.into(),
        });
    }
    ui.invoke_refresh_devices(rows.as_slice().into(), index);
}
