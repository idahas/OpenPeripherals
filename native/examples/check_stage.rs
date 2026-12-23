// Standalone UI smoke test. --live reads Windows inventory without starting the headset engine.
slint::include_modules!();
#[path = "../src/endpoint.rs"]
#[allow(dead_code)]
mod endpoint;
#[path = "../src/picker.rs"]
mod picker;
use openperipherals::{discovery, sound};
use slint::ComponentHandle;

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let app = ui.global::<App>();
    ui.global::<Theme>().set_still(true);
    app.set_page("device".into());
    app.set_output_name("Test output".into());
    let live = std::env::args().any(|a| a == "--live");
    let audio = if live {
        sound::read().unwrap()
    } else {
        sound::Sound::default()
    };
    let devices = if live {
        picker::audio_headset(&ui, &audio);
        discovery::inventory(&discovery::inputs().unwrap(), Some(&audio))
    } else {
        ["Mouse", "Keyboard", "Microphone", "Speakers"]
            .into_iter()
            .map(|kind| discovery::Device {
                id: kind.into(),
                kind,
                name: format!("Test {kind}"),
                receiver: false,
            })
            .collect()
    };
    picker::update(&ui, &devices);
    ui.show()?;
    let timer = slint::Timer::default();
    let step = std::cell::Cell::new(0);
    let sub = std::cell::Cell::new(0);
    let window = ui.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(350),
        move || {
            let ui = window.unwrap();
            let app = ui.global::<App>();
            let i = step.get();
            if i > 0 {
                let frame = ui.window().take_snapshot().unwrap();
                let name = format!(
                    "target/audio-{i}-{}-{}x{}.rgba",
                    sub.get(),
                    frame.width(),
                    frame.height()
                );
                std::fs::write(name, frame.as_bytes()).unwrap();
                let panel = ui.global::<Endpoint>();
                let mic = ui.get_audio_view() && devices[i as usize - 2].kind == "Microphone";
                let last = if mic {
                    5
                } else if panel.get_pebble() {
                    4
                } else {
                    2
                };
                if ui.get_audio_view() && sub.get() < last {
                    if sub.get() == 0 {
                        ui.set_effects(true);
                        endpoint::show_fx(
                            &ui,
                            openperipherals::endpoint_fx::preset(
                                devices[i as usize - 2].kind == "Microphone",
                                0,
                            )
                            .as_ref(),
                        );
                    } else if sub.get() == 1 {
                        app.set_sheet("endpoint-presets".into());
                    } else if mic {
                        // Fixture only. The smoke test never opens a capture stream.
                        app.set_sheet("find-voice".into());
                        panel.set_phase(sub.get() - 2);
                        panel.set_elapsed(7.);
                        panel.set_readings("Room −48 dBFS   ·   Speech −20 dBFS".into());
                        panel.set_recommendation(
                            "Bass −1 dB     Mids +1 dB     Treble +2 dB".into(),
                        );
                        panel.set_processing("Noise reduction on   ·   Output gain 105%".into());
                    } else if sub.get() == 2 {
                        app.set_sheet("pebble".into());
                    } else {
                        app.set_sheet("".into());
                        endpoint::show_fx(
                            &ui,
                            Some(&openperipherals::model::EndpointFx {
                                pebble_v3: true,
                                ..Default::default()
                            }),
                        );
                    }
                    sub.set(sub.get() + 1);
                    return;
                }
                sub.set(0);
                app.set_sheet("".into());
            }
            match i {
                0 => app.set_sheet("peripherals".into()),
                i if i <= devices.len() as i32 => {
                    ui.invoke_select_device(i);
                    if let Some(device) = endpoint::selected(&ui, &audio) {
                        let mut controls = endpoint::Controls::new(&device.id);
                        controls.refresh(&ui, &audio);
                        let panel = ui.global::<Endpoint>();
                        let installed = openperipherals::setup::installed();
                        let mic = device.kind == sound::Kind::Microphone;
                        panel.set_installed(
                            device.equalizer && installed.equalizer && (!mic || installed.voice),
                        );
                        let fx = openperipherals::endpoint_fx::preset(mic, 0).unwrap();
                        let settings = std::collections::BTreeMap::from([(device.id.clone(), fx)]);
                        let text =
                            openperipherals::endpoint_fx::config(&settings, "flat\r\n", None, Some(Default::default()));
                        assert!(text.contains("tolower(deviceGuid)"));
                        println!("{} effects ready {}", device.maker, panel.get_installed());
                        println!(
                            "{} volume available {} meter {}",
                            device.maker,
                            panel.get_ready(),
                            panel.get_has_meter()
                        );
                        assert_eq!(panel.get_id(), device.id.as_str());
                    } else if ui.get_audio_view() {
                        ui.global::<Endpoint>().set_id(ui.get_selected_id());
                    }
                    assert_eq!(ui.get_selected_id(), devices[i as usize - 1].id.as_str());
                    assert_eq!(app.get_page(), "preview");
                    assert!(app.get_sheet().is_empty());
                }
                i if i == devices.len() as i32 + 1 => {
                    let id = ui.get_selected_id();
                    let mut reordered = devices.clone();
                    reordered.reverse();
                    picker::update(&ui, &reordered);
                    assert_eq!(ui.get_selected_id(), id);
                    picker::update(&ui, &[]);
                    assert!(ui.get_selected_id().is_empty());
                    assert_eq!(app.get_page(), "device");
                }
                _ => slint::quit_event_loop().unwrap(),
            }
            assert_eq!(app.get_output_name(), "Test output");
            step.set(i + 1);
        },
    );
    slint::run_event_loop()
}
