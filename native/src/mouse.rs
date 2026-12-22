use crate::{Gear, MainWindow};
use openperipherals::hid::gear::Reading;
use slint::{Global, ModelRc};

pub fn show(ui: &MainWindow, id: &str, state: &Reading, status: &str) {
    let panel = Gear::get(ui);
    panel.set_mouse_id(id.into());
    panel.set_name(state.name.trim_end_matches(" Wireless Gaming Mouse").into());
    panel.set_status(status.into());
    panel.set_count(state.count.into());
    panel.set_battery(state.battery.as_str().into());
    panel.set_rate(state.hz.into());
    panel.set_dpi(state.dpi.into());
    let index = state
        .steps
        .partition_point(|&v| v < state.dpi)
        .min(state.steps.len().saturating_sub(1));
    panel.set_current_index(index as i32);
    let ints = |values: &[u16]| {
        ModelRc::from(
            values
                .iter()
                .map(|&n| n as i32)
                .collect::<Vec<_>>()
                .as_slice(),
        )
    };
    panel.set_steps(ints(&state.steps));
    panel.set_rates(ints(&state.rates));
}
