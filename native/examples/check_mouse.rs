//! Render the mouse settings and mapping dialogs without subscribing or writing settings.
slint::include_modules!();
#[path = "../src/mouse.rs"]
mod mouse;
#[path = "../src/picker.rs"]
mod picker;
use openperipherals::{discovery, hid::gear, sound};
use slint::{ComponentHandle, ModelRc};
fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let devices = discovery::inputs().unwrap();
    let i = devices
        .iter()
        .position(|d| d.kind == "Mouse" && d.name.to_ascii_uppercase().contains("G502"))
        .unwrap();
    let id = &devices[i].id;
    let (_, state) = gear::connect(id).or_else(|_| gear::connect(id)).unwrap();
    let audio = sound::read().unwrap();
    picker::audio_headset(&ui, &audio);
    picker::update(&ui, &devices);
    ui.global::<Theme>().set_still(true);
    ui.global::<App>().set_output_name("Test output".into());
    ui.invoke_select_device(i as i32 + 1);
    assert!(ui.get_mouse_view());
    mouse::show(&ui, id, &state, "");
    let g = ui.global::<Gear>();
    g.set_keys(state.count.into());
    g.set_selected(4);
    g.set_actions(ModelRc::from([0i32; 12].as_slice()));
    g.set_mic(audio.speaking().unwrap().label().into());
    ui.show()?;
    let timer = slint::Timer::default();
    let step = std::cell::Cell::new(0);
    let weak = ui.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(450),
        move || {
            let ui = weak.unwrap();
            let g = ui.global::<Gear>();
            let app = ui.global::<App>();
            let i = step.get();
            let frame = ui.window().take_snapshot().unwrap();
            std::fs::write(format!("target/gear-{i}.rgba"), frame.as_bytes()).unwrap();
            match i {
                0 => app.set_sheet("buttons".into()),
                1 => {
                    ui.invoke_select_device(0);
                    app.set_page("device".into());
                    app.set_connected(true);
                    app.set_headset("Logitech G733".into());
                    app.set_online(true);
                    app.set_has_battery(true);
                    app.set_battery("80%".into());
                    app.set_has_eq(true);
                    app.set_has_sidetone(true);
                    g.set_g733(true);
                    g.set_headset_keys(2);
                }
                2 => {
                    g.set_keys(2);
                    g.set_selected(1);
                    g.set_actions(ModelRc::from([0i32, 1, 0].as_slice()));
                    g.set_headset(true);
                    g.set_listening(true);
                    app.set_sheet("buttons".into());
                }
                _ => slint::quit_event_loop().unwrap(),
            }
            step.set(i + 1);
        },
    );
    slint::run_event_loop()
}
