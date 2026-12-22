//! The icon next to the clock and its menu.
pub mod battery;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open,
    ToggleEq,
    Profile(String),
    Scene(String),
    Autopilot,
    /// Make a sound device the one Windows uses, by its id.
    UseDevice(String),
    Quit,
}

/// What the menu shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub eq_on: bool,
    pub profiles: Vec<(String, bool)>,
    pub scenes: Vec<(String, bool)>,
    pub autopilot: bool,
    /// Id, name and whether it is in use.
    pub outputs: Vec<(String, String, bool)>,
    pub inputs: Vec<(String, String, bool)>,
    /// Headset name and battery.
    pub headset: String,
}

pub struct Tray {
    batteries: std::collections::BTreeMap<String,battery::Entry>,
    icon: TrayIcon,
    shown: State,
}

const PROFILE: &str = "profile:";
const DEVICE: &str = "device:";
const SCENE: &str = "scene:";

fn menu(s: &State) -> tray_icon::menu::Result<Menu> {
    let profiles = Submenu::new("Profiles", !s.profiles.is_empty());
    for (name, on) in &s.profiles {
        // "&" marks a shortcut letter in menus, so a real one is doubled.
        let label = name.replace('&', "&&");
        profiles.append(&CheckMenuItem::with_id(format!("{PROFILE}{name}"), label, true, *on, None))?;
    }
    let devices = |title: &str, list: &[(String, String, bool)]| -> tray_icon::menu::Result<Submenu> {
        let sub = Submenu::new(title, !list.is_empty());
        for (id, name, on) in list {
            sub.append(&CheckMenuItem::with_id(format!("{DEVICE}{id}"), name.replace('&', "&&"), true, *on, None))?;
        }
        Ok(sub)
    };
    let (outputs, inputs) = (devices("Listen with", &s.outputs)?, devices("Microphone", &s.inputs)?);
    let scenes = Submenu::new("Scenes", !s.scenes.is_empty());
    for (name, on) in &s.scenes {
        scenes.append(&CheckMenuItem::with_id(format!("{SCENE}{name}"), name.replace('&', "&&"), true, *on, None))?;
    }
    let m = Menu::new();
    m.append_items(&[
        &MenuItem::with_id("headset", s.headset.replace('&', "&&"), false, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("open", "Show OpenPeripherals", true, None),
        &CheckMenuItem::with_id("eq", "Equalizer", true, s.eq_on, None),
        &profiles,
        &scenes,
        &CheckMenuItem::with_id("autopilot", "Autopilot", true, s.autopilot, None),
        &PredefinedMenuItem::separator(),
        &outputs,
        &inputs,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit", "Quit", true, None),
    ])?;
    Ok(m)
}

impl Tray {
    /// `act` is called from the tray's own message handler.
    pub fn new(act: impl Fn(Action) + Send + Sync + Clone + 'static) -> Result<Tray, String> {
        let icon = include_bytes!("../assets/tray.rgba");
        let icon = Icon::from_rgba(icon.to_vec(), 32, 32).map_err(|e| e.to_string())?;
        let shown = State::default();
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("OpenPeripherals")
            .with_menu(Box::new(menu(&shown).map_err(|e| e.to_string())?))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| e.to_string())?;
        let click = act.clone();
        TrayIconEvent::set_event_handler(Some(move |e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                click(Action::Open);
            }
        }));
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let id = e.id.0.as_str();
            match id {
                "open" => act(Action::Open),
                "eq" => act(Action::ToggleEq),
                "autopilot" => act(Action::Autopilot),
                "quit" => act(Action::Quit),
                _ => {
                    if let Some(name) = id.strip_prefix(PROFILE) {
                        act(Action::Profile(name.into()));
                    } else if let Some(id) = id.strip_prefix(DEVICE) {
                        act(Action::UseDevice(id.into()));
                    } else if let Some(name) = id.strip_prefix(SCENE) {
                        act(Action::Scene(name.into()));
                    }
                }
            }
        })));
        Ok(Tray { icon, shown, batteries: Default::default() })
    }

    pub fn batteries(&mut self, devices: Vec<battery::Battery>) {
        self.batteries.retain(|id,_| devices.iter().any(|d| d.id == *id));
        for device in devices {
            if let Some(entry) = self.batteries.get_mut(&device.id) {
                entry.update(device);
            } else if let Some(entry) = battery::Entry::new(device) {
                self.batteries.insert(entry.battery.id.clone(),entry);
            }
        }
    }

    /// Build the menu again at the next update. Windows ticks or unticks an item when it is
    /// clicked, whatever the app then does.
    pub fn refresh(&mut self) {
        self.shown = State::default();
    }

    pub fn update(&mut self, s: State) {
        if s == self.shown {
            return;
        }
        if let Ok(m) = menu(&s) {
            self.icon.set_menu(Some(Box::new(m)));
        }
        let _ = self.icon.set_tooltip(Some(format!("OpenPeripherals\n{}", s.headset)));
        self.shown = s;
    }
}
