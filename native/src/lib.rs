//! OpenPeripherals without its window: settings, equalizer, headset protocols and voice.
pub mod apo;
pub mod board;
pub mod command;
pub mod apo_device;
pub mod autoeq;
pub mod desk;
pub mod discovery;
pub mod doctor;
#[allow(dead_code)]
#[path = "../addon/src/dsp.rs"]
mod dsp;
pub mod endpoint_fx;
pub mod engine;
pub mod eq;
pub mod games;
pub mod gesture;
pub mod hid;
pub mod hardware;
pub mod levels;
pub mod mixer;
pub mod model;
pub mod popup;
pub mod pulse;
pub mod remote;
pub mod resample;
pub mod ring;
pub mod setup;
pub mod sound;
pub mod spectrum;
pub mod stage;
pub mod store;
pub mod tray;
pub mod tuning;
pub mod voice;
pub mod win;
