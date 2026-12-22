//! Render shortcut panels using sample mappings, without registering hotkeys or sending input.
slint::include_modules!();
#[allow(dead_code)]
#[path = "../src/app/shortcuts/keys.rs"]
mod keys;
#[allow(dead_code)]
#[path = "../src/picker.rs"]
mod picker;
use slint::{ComponentHandle, ModelRc, SharedString};

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    picker::update(
        &ui,
        &[openperipherals::discovery::Device {
            id: "test".into(),
            name: "QK61 HE".into(),
            kind: "Keyboard",
            receiver: false,
        }],
    );
    ui.global::<Theme>().set_still(true);
    ui.invoke_select_device(1);
    let g = ui.global::<Gear>();
    let names: Vec<SharedString> = keys::choices().into_iter().map(|(_, n)| n.into()).collect();
    g.set_labels(ModelRc::from(names.as_slice()));
    g.set_selected(1);
    g.set_keyboard(true);
    let mut triggers = vec![SharedString::default(); 7];
    triggers[1] = "Ctrl + Alt + M".into();
    g.set_triggers(ModelRc::from(triggers.as_slice()));
    g.set_active(ModelRc::from(
        [false, true, false, false, false, false, false].as_slice(),
    ));
    g.set_actions(ModelRc::from(
        [0i32, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].as_slice(),
    ));
    g.set_mic("Yeti Orb".into());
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
            let i = step.get();
            let frame = ui.window().take_snapshot().unwrap();
            std::fs::write(format!("target/shortcut-{i}.rgba"), frame.as_bytes()).unwrap();
            match i {
                0 => ui.global::<App>().set_sheet("buttons".into()),
                1 => g.set_editing(2),
                2 => {
                    g.set_keyboard(false);
                    g.set_editing(0);
                    g.set_keys(11);
                    g.set_selected(4);
                    g.set_name("G502 LIGHTSPEED".into());
                    g.set_listening(true);
                }
                _ => slint::quit_event_loop().unwrap(),
            }
            step.set(i + 1);
        },
    );
    slint::run_event_loop()
}
