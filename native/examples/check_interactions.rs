//! Exercise Slint hit targets without injecting OS input or touching devices.
slint::include_modules!();
#[allow(dead_code)]
#[path = "../src/picker.rs"]
mod picker;
use openperipherals::{discovery::Device, tray::battery};
use slint::{
    ComponentHandle, ModelRc, SharedString,
    platform::{PointerEventButton, WindowEvent},
};
use std::{cell::RefCell, rc::Rc};

fn click(ui: &MainWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
}
thread_local!(static UNDONE: std::cell::Cell<i32> = const { std::cell::Cell::new(0) });

/// Ctrl and a key.
fn control(ui: &MainWindow, key: &str) {
    use slint::platform::Key;
    let ctrl: SharedString = Key::Control.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: ctrl });
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let devices = [
        ("Mouse", "G502 LIGHTSPEED"),
        ("Keyboard", "QK61HE-AL"),
        ("Microphone", "Yeti Orb"),
        ("Speakers", "Pebble V3"),
        ("Mouse", "Wireless Mouse"),
        ("Keyboard", "Bluetooth Keyboard"),
        ("Headphones", "Studio Headphones"),
        ("Screen", "HDMI Display"),
        ("Camera", "Studio Webcam"),
        ("Controller", "XInput controller 1"),
        ("RGB", "Case lighting"),
    ]
    .map(|(kind, name)| Device {
        id: name.into(),
        kind,
        name: name.into(),
        receiver: kind == "Mouse",
    });
    picker::update_targets(
        &ui,
        &devices,
        &[("HDMI Display", "ddc:1"), ("Bluetooth Keyboard", "rgb:1")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .into(),
        &[("Bluetooth Keyboard".to_string(), (64, false))].into(),
        &[("Bluetooth Keyboard".to_string(), "about 9 h left".to_string())].into(),
    );
    let hub = ui.global::<Hub>();
    hub.set_axes([0.3f32, 0.2, -0.5, -0.6, 0.35, 0.7].as_slice().into());
    hub.set_pad_note("Battery full · A B".into());
    ui.global::<Theme>().set_still(true);
    let a = ui.global::<App>();
    a.set_headset_here(true);
    a.set_connected(true);
    ui.global::<InputPrefs>()
        .on_read(|id| [10, 3, 23, 1, 1][id as usize]);
    let writes = Rc::new(RefCell::new(Vec::new()));
    let changes = writes.clone();
    ui.global::<InputPrefs>().on_apply(move |id, old, value| {
        changes.borrow_mut().push((id, old, value));
        value
    });
    a.set_online(true);
    a.set_headset("Logitech G733".into());
    a.set_battery("84%".into());
    a.set_short_battery("84%".into());
    a.set_has_battery(true);
    a.set_has_eq(true);
    a.set_output_kind("speakers".into());
    a.set_output_name("Speakers (Pebble V3)".into());
    a.set_show_headset(true);
    a.set_show_mouse(true);
    a.set_show_keyboard(true);
    let images: Vec<_> = (0..9)
        .map(|i| {
            let p = battery::pixels(i / 3, i % 3, [84, 62, 47][i as usize % 3], battery::USUAL[i as usize % 3]);
            slint::Image::from_rgba8(
                slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&p, 32, 32),
            )
        })
        .collect();
    a.set_samples(ModelRc::from(images.as_slice()));
    let g = ui.global::<Gear>();
    g.set_g733(true);
    g.set_headset_keys(2);
    g.set_mouse_id("G502 LIGHTSPEED".into());
    g.set_count(11);
    g.set_name("G502 LIGHTSPEED".into());
    g.set_battery("≈62%  ·  Wireless".into());
    g.set_dpi(800);
    g.set_steps([400, 800, 1200].as_slice().into());
    g.set_rate(1000);
    g.set_rates([125, 250, 500, 1000].as_slice().into());
    let pressed = Rc::new(RefCell::new(Vec::<String>::new()));
    let keys = pressed.clone();
    g.on_open_keyboard(move |k: SharedString| keys.borrow_mut().push(k.to_string()));
    let buttons = pressed.clone();
    g.on_open_buttons(move |headset, b| buttons.borrow_mut().push(format!("{headset}-{b}")));
    let e = ui.global::<Endpoint>();
    e.set_ready(true);
    e.set_installed(true);
    e.set_mode(2);
    e.set_character(3);
    let weak = ui.as_weak();
    e.on_presets(move || {
        weak.unwrap()
            .global::<App>()
            .set_sheet("endpoint-presets".into())
    });
    // W half way, A down and D just touched.
    let mut keys = vec![KeyNow::default(); 61];
    keys[16] = KeyNow { depth: 0.5, down: true };
    keys[29] = KeyNow { depth: 1., down: true };
    keys[31] = KeyNow { depth: 0.25, down: false };
    let x = ui.global::<Extras>();
    x.set_presses(keys.as_slice().into());
    x.set_live(true);
    x.set_deepest(3.4);
    x.set_deepest_key("A".into());
    x.set_deepest_down(true);
    let mut down = [false; 12];
    down[1] = true;
    down[7] = true;
    g.set_down(down.as_slice().into());
    ui.invoke_select_device(2);
    ui.show()?;
    let timer = slint::Timer::default();
    let step = std::cell::Cell::new(0);
    let weak = ui.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(450),
        move || {
            let ui = weak.unwrap();
            let a = ui.global::<App>();
            let e = ui.global::<Endpoint>();
            let i = step.get();
            let frame = ui.window().take_snapshot().unwrap();
            std::fs::write(format!("target/interactive-{i}.rgba"), frame.as_bytes()).unwrap();
            match i {
                0 => {
                    click(&ui, 330., 220.);
                    ui.invoke_select_device(1);
                }
                1 => {
                    for (x, y) in [
                        (309., 212.),
                        (190., 366.),
                        (190., 325.),
                        (183., 280.),
                        (226., 243.),
                        (226., 204.),
                        (309., 314.),
                        (348., 215.),
                        (270., 215.),
                    ] {
                        click(&ui, x, y);
                    }
                    ui.invoke_select_device(0);
                    a.set_page("device".into());
                }
                2 => {
                    click(&ui, 96., 346.);
                    click(&ui, 96., 400.);
                    a.set_page("settings".into());
                }
                3 => {
                    ui.invoke_select_device(3);
                    e.set_id("Yeti Orb".into());
                    click(&ui, 140., 30.);
                }
                4 => {
                    assert_eq!(a.get_sheet(), "peripherals");
                    a.set_sheet("".into());
                    click(&ui, 295., 255.);
                }
                5 => {
                    assert!(ui.get_effects());
                    ui.invoke_select_device(4);
                    assert!(ui.get_speaker_eq());
                    click(&ui, 598., 639.);
                    assert!(!ui.get_speaker_eq());
                    e.set_id("Pebble V3".into());
                    e.set_voicing(4);
                    click(&ui, 165., 295.);
                }
                6 => {
                    assert_eq!(a.get_sheet(), "endpoint-presets");
                    a.set_sheet("".into());
                    let fx = openperipherals::endpoint_fx::speaker_preset(4).unwrap();
                    let eq = openperipherals::endpoint_fx::speaker_eq(&fx);
                    let mut scene = openperipherals::stage::Scene::default();
                    let target = openperipherals::stage::Target {
                        eq: &eq,
                        light: None,
                        voice: None,
                        still: true,
                    };
                    scene.step(1, &target);
                    let (line, area) = scene.paths(&target);
                    a.set_line(line.into());
                    a.set_area(area.into());
                    let nodes: Vec<_> = openperipherals::model::FREQS
                        .iter()
                        .enumerate()
                        .map(|(i, f)| {
                            let (x, y) = scene.speaker_node(i);
                            Node {
                                x,
                                y,
                                freq: format!("{f}").into(),
                                gain: format!("{:+.1}", (330. - y) / 14.).into(),
                                on: true,
                                active: false,
                            }
                        })
                        .collect();
                    a.set_nodes(nodes.as_slice().into());
                }
                7 => {
                    assert!(ui.get_speaker_eq());
                    assert_eq!(
                        pressed.borrow().as_slice(),
                        [
                            "W", "false-3", "false-4", "false-5", "false-6", "false-7", "false-8",
                            "false-9", "false-10", "false-11", "true-1", "true-2"
                        ]
                    );
                    let drag = Rc::new(std::cell::Cell::new(-1));
                    let result = drag.clone();
                    e.on_band(move |i, _| result.set(i));
                    let button = PointerEventButton::Left;
                    let position = slint::LogicalPosition::new(590., 330.);
                    ui.window()
                        .dispatch_event(WindowEvent::PointerPressed { position, button });
                    let position = slint::LogicalPosition::new(590., 280.);
                    ui.window()
                        .dispatch_event(WindowEvent::PointerMoved { position });
                    ui.window()
                        .dispatch_event(WindowEvent::PointerReleased { position, button });
                    assert_eq!(drag.get(), 5);
                    println!(
                        "Clicked {:?}, speaker EQ {}",
                        pressed.borrow(),
                        ui.get_speaker_eq()
                    );
                    ui.invoke_select_device(2);
                    assert_eq!(ui.get_light_kind(), 3);
                    ui.global::<Theme>().set_daylight(true);
                    ui.global::<Theme>().set_palette(1);
                    click(&ui, 652., 639.);
                    assert_eq!(ui.get_menu_at(), 3);
                }
                8 => {
                    click(&ui, 764., 639.);
                    assert_eq!(ui.get_menu_at(), 4);
                    ui.global::<Theme>().set_palette(2);
                }
                9 => {
                    a.set_sheet("".into());
                    a.set_page("settings".into());
                }
                10 => {
                    ui.invoke_select_device(3);
                    assert_eq!(ui.get_light_kind(), 2);
                    // The voice changer lives here now.
                    click(&ui, 481., 639.);
                    assert_eq!((a.get_page().as_str(), ui.get_menu_at()), ("voice", 1));
                    click(&ui, 717., 639.);
                    assert_eq!((a.get_page().as_str(), ui.get_menu_at()), ("preview", 3));
                }
                11 => {
                    ui.invoke_select_device(5);
                    assert_eq!(ui.get_light_kind(), 0);
                }
                12 => {
                    // A keyboard with lights has them in a menu of its own.
                    ui.invoke_select_device(6);
                    assert_eq!((ui.get_light_kind(), ui.get_light_id().as_str()), (4, "rgb:1"));
                    click(&ui, 596., 639.);
                    assert_eq!(ui.get_menu_at(), 2);
                    click(&ui, 708., 639.);
                    assert_eq!(ui.get_menu_at(), 3);
                }
                13 => {
                    ui.invoke_select_device(7);
                    e.set_id("Studio Headphones".into());
                    assert!(ui.get_speaker_eq());
                    click(&ui, 596., 639.);
                    assert_eq!(ui.get_menu_at(), 1);
                }
                14 => {
                    ui.invoke_select_device(8);
                    e.set_id("HDMI Display".into());
                    assert!(ui.get_speaker_eq());
                    click(&ui, 596., 639.);
                }
                15 => {
                    ui.invoke_select_device(1);
                    click(&ui, 658., 639.);
                    assert_eq!(ui.get_menu_at(), 3, "wheel");
                    click(&ui, 540., 639.);
                    assert_eq!(ui.get_menu_at(), 2, "aim");
                }
                16 => {
                    click(&ui, 776., 639.);
                    assert_eq!(ui.get_menu_at(), 4);
                    assert_eq!(a.get_sheet(), "");
                }
                17 => {
                    assert!(writes.borrow().is_empty());
                    ui.invoke_select_device(5);
                }
                18 => {
                    // The pointer speed is used once the slider rests, and can be put back.
                    click(&ui, 845., 227.);
                }
                19 => {
                    assert_eq!(&*writes.borrow(), &[(0, 10, 19)]);
                    click(&ui, 966., 227.);
                }
                20 => {
                    assert_eq!(&*writes.borrow(), &[(0, 10, 19), (0, 19, 10)]);
                }
                21 => {
                    ui.invoke_select_device(8);
                    click(&ui, 652., 639.);
                    assert_eq!(ui.get_hardware_id(), "ddc:1");
                    assert!(!ui.get_speaker_eq());
                    let options: Vec<_> = ["HDMI 1", "HDMI 2", "DP 1"]
                        .iter()
                        .enumerate()
                        .map(|(i, name)| Port {
                            value: 17 + i as i32,
                            label: (*name).into(),
                        })
                        .collect();
                    let settings: Vec<_> = ["Brightness", "Contrast", "Input source"]
                        .iter()
                        .enumerate()
                        .map(|(i, n)| HardwareRow {
                            key: [16, 18, 96][i],
                            low: 0,
                            high: 50,
                            step: 1,
                            value: [40, 45, 17][i],
                            title: (*n).into(),
                            ports: if i == 2 {
                                options.as_slice().into()
                            } else {
                                Default::default()
                            },
                            ..Default::default()
                        })
                        .collect();
                    ui.global::<Hub>().set_rows(settings.as_slice().into());
                }
                22 => {
                    ui.invoke_select_device(9);
                    let looks = ["Stream", "Evening light"].map(slint::SharedString::from);
                    ui.global::<Hub>().set_looks(looks.as_slice().into());
                    let settings: Vec<_> = ["Exposure", "Focus", "Zoom", "Brightness"]
                        .iter()
                        .enumerate()
                        .map(|(i, n)| HardwareRow {
                            key: i as i32 + 1,
                            low: 0,
                            high: 100,
                            step: 1,
                            value: 35,
                            title: (*n).into(),
                            automatic: i == 0,
                            switchable: i < 2,
                            ..Default::default()
                        })
                        .collect();
                    ui.global::<Hub>().set_rows(settings.as_slice().into());
                }
                23 => {
                    ui.invoke_select_device(10);
                    ui.global::<Theme>().set_daylight(false);
                    ui.global::<Theme>().set_palette(1);
                }
                24 => {
                    ui.invoke_select_device(11);
                }
                25 => {
                    ui.invoke_select_device(2);
                    click(&ui, 764., 639.);
                    ui.global::<Extras>().set_mode(2);
                    ui.global::<Extras>().set_rainbow(true);
                }
                26 => {
                    a.set_page("settings".into());
                }
                27 => {
                    // Without a headset row zero is the default output, with its own volume.
                    ui.invoke_select_device(0);
                    a.set_headset_here(false);
                    assert_eq!(a.get_headset_label(), "Default sound");
                    a.set_page("eq".into());
                }
                28 => {
                    assert!(!ui.get_default_view());
                    click(&ui, 599., 639.);
                    assert_eq!(a.get_page(), "volume");
                    assert!(ui.get_default_view() && !ui.get_audio_view());
                }
                29 => {
                    ui.invoke_select_device(4);
                    assert!(!ui.get_default_view());
                    ui.invoke_select_device(0);
                    assert_eq!(a.get_page(), "volume", "it opens where it was left");
                }
                30 => {
                    // The corner: sound devices above the volume of the apps. A second click closes.
                    click(&ui, 1040., 584.);
                    assert_eq!(a.get_sheet(), "sound");
                }
                31 => {
                    click(&ui, 1040., 634.);
                    assert_eq!(a.get_sheet(), "mixer");
                }
                32 => {
                    click(&ui, 1040., 634.);
                    assert_eq!(a.get_sheet(), "");
                }
                33 => {
                    click(&ui, 1040., 534.);
                    assert_eq!(a.get_sheet(), "board");
                }
                34 => {
                    // The other corner, also while a sheet is open.
                    click(&ui, 40., 634.);
                    assert_eq!(a.get_sheet(), "profiles");
                }
                35 => {
                    a.set_sheet("".into());
                    a.set_page("settings".into());
                }
                36 => {
                    // Neither the tabs nor the corners are there.
                    for (x, y) in [(422., 639.), (40., 634.), (1040., 534.), (1040., 634.)] {
                        click(&ui, x, y);
                    }
                    assert_eq!((a.get_page().as_str(), a.get_sheet().as_str()), ("settings", ""));
                    a.set_page("eq".into());
                    a.set_sheet("mic".into());
                }
                37 => {
                    ui.invoke_select_device(1);
                    a.set_sheet("".into());
                    click(&ui, 599., 639.);
                    ui.global::<Desk>().set_old_swipe(3000);
                    ui.global::<Desk>().set_match_dpi(1600);
                }
                38 => a.set_sheet("eq".into()),
                // Undo works on a page, in a sheet, and after a click in the settings.
                39 => {
                    a.on_undo(|| UNDONE.set(UNDONE.get() + 1));
                    a.on_redo(|| UNDONE.set(UNDONE.get() + 100));
                    control(&ui, "z");
                    assert_eq!(UNDONE.get(), 1, "in a sheet");
                    a.set_sheet("".into());
                }
                40 => {
                    control(&ui, "z");
                    control(&ui, "y");
                    assert_eq!(UNDONE.get(), 102, "on a page");
                    click(&ui, 48., 634.);
                    assert_eq!(a.get_sheet(), "profiles");
                }
                41 => {
                    control(&ui, "z");
                    assert_eq!(UNDONE.get(), 103, "in the profiles");
                    a.set_sheet("".into());
                    a.set_page("settings".into());
                }
                42 => {
                    control(&ui, "z");
                    assert_eq!(UNDONE.get(), 104, "in the settings");
                    click(&ui, 230., 98.);
                    assert_eq!(a.get_settings_tab(), 1);
                    control(&ui, "z");
                    assert_eq!(UNDONE.get(), 105, "after a click there");
                    // What is typed into the search is the field's own.
                    click(&ui, 800., 98.);
                    control(&ui, "z");
                    assert_eq!(UNDONE.get(), 105, "while typing");
                }
                _ => slint::quit_event_loop().unwrap(),
            }
            step.set(i + 1);
        },
    );
    slint::run_event_loop()
}
