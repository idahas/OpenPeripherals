//! OpenPeripherals without its window: settings, equalizer, headset protocols and voice.
pub mod apo;
pub mod apo_device;
pub mod autoeq;
pub mod discovery;
#[allow(dead_code)]
#[path = "../addon/src/dsp.rs"]
mod dsp;
pub mod endpoint_fx;
pub mod engine;
pub mod eq;
pub mod hid;
pub mod model;
pub mod resample;
pub mod setup;
pub mod sound;
pub mod stage;
pub mod store;
pub mod tray;
pub mod tuning;
pub mod voice;
pub mod win;
