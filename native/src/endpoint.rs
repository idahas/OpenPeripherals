//! Short-lived controls for the selected Windows audio endpoint.
use crate::{Endpoint, MainWindow};
use openperipherals::{
    model::EndpointFx,
    sound::{Device, Kind, Meter, Sound, Volume},
};
use slint::Global;
use std::time::{Duration, Instant};

pub fn selected<'a>(ui: &MainWindow, sound: &'a Sound) -> Option<&'a Device> {
    if !ui.get_audio_view() {
        return None;
    }
    let id = ui.get_selected_id();
    sound
        .outputs
        .iter()
        .chain(&sound.inputs)
        .find(|d| matches!(d.kind, Kind::Microphone | Kind::Speakers | Kind::Headphones | Kind::Screen) && d.id == id.as_str())
}

pub struct Controls {
    pub id: String,
    volume: Option<Volume>,
    meter: Option<Meter>,
    next: Instant,
}

impl Controls {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.into(),
            volume: Volume::open(id).ok(),
            meter: Meter::new(id),
            next: Instant::now(),
        }
    }

    pub fn refresh(&mut self, ui: &MainWindow, sound: &Sound) {
        let endpoint = Endpoint::get(ui);
        let now = Instant::now();
        if now < self.next {
            return;
        }
        self.next = now + Duration::from_millis(60);
        let level = self.volume.as_ref().and_then(|v| v.read().ok());
        endpoint.set_ready(level.is_some());
        if let Some((value, muted)) = level {
            endpoint.set_level(value);
            endpoint.set_muted(muted);
        } else {
            // Release invalidated COM handles after a device or audio service restart.
            self.volume = Volume::open(&self.id).ok();
            self.meter = Meter::new(&self.id);
            self.next = now + Duration::from_secs(2);
        }
        endpoint.set_current(
            sound.input.as_ref() == Some(&self.id) || sound.output.as_ref() == Some(&self.id),
        );
        endpoint.set_has_meter(self.meter.is_some());
        endpoint.set_peak(self.meter.as_ref().map_or(0., Meter::level).clamp(0., 1.));
        endpoint.set_id(self.id.as_str().into());
        endpoint.set_pebble(
            sound
                .outputs
                .iter()
                .any(|d| d.id == self.id && openperipherals::endpoint_fx::is_pebble(&d.maker)),
        );
    }

    pub fn change(&mut self, level: Option<i32>, muted: Option<bool>) -> Result<(), String> {
        let volume = self.volume.as_ref().ok_or("Device unavailable")?;
        self.next = Instant::now();
        let result = match (level, muted) {
            (Some(value), None) => volume.level(value),
            (None, Some(value)) => volume.mute(value),
            _ => return Err("Invalid volume control".into()),
        };
        result.map_err(|e| {
            format!("Windows could not change this device’s level or mute setting. {e}")
        })
    }
}

pub fn show_fx(ui: &MainWindow, fx: Option<&EndpointFx>) {
    let endpoint = Endpoint::get(ui);
    endpoint.set_mode(match fx {
        None => 0,
        Some(f) if f.shared => 0,
        Some(f) if f.bypass => 1,
        Some(_) => 2,
    });
    endpoint.set_flat(fx.is_some_and(EndpointFx::is_flat));
    endpoint.set_voicing(fx.and_then(|f| f.pebble_preset).map_or(-1, i32::from));
    let defaults = EndpointFx::default();
    let fx = fx.unwrap_or(&defaults);
    endpoint.set_character(openperipherals::model::VoicePreset::ALL.iter().position(|v| *v == fx.character).unwrap_or(0) as i32);
    endpoint.set_corrected(fx.pebble_v3);
    endpoint.set_trim(fx.voice_level.map_or(0, i32::from));
    endpoint.set_imported(fx.imported.is_some());
    endpoint.set_bass(fx.tone[0] as i32);
    endpoint.set_mids(fx.tone[1] as i32);
    endpoint.set_treble(fx.tone[2] as i32);
    endpoint.set_pitch(fx.pitch as i32);
    endpoint.set_denoise(fx.denoise);
}
