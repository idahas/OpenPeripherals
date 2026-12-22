# OpenPeripherals native app Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A single native `OpenPeripherals.exe` that controls Logitech and HyperX headsets from the tray, saves everything, and uses the Stage look.

**Architecture:** A UI-free library (`src/lib.rs`) holds settings, EQ maths, HID protocols and voice DSP, all tested without hardware through a fake transport. One worker thread owns the headset and talks to the UI over channels. `main.rs` joins the library to a Slint window, the tray and Windows.

**Tech Stack:** Rust (MSVC), Slint, hidapi, cpal, nnnoiseless, tray-icon, ureq, serde_json, winreg, windows-sys, rfd.

**Spec:** `docs/superpowers/specs/2026-12-18-native-rust-app-design.md`

## Global Constraints

- All code lives in `native/`. `index.html`, `main.js`, `preload.js` and `package.json` are not modified.
- Windows 11 x64, static C runtime, no console window in release builds.
- Settings file: `%APPDATA%\OpenPeripherals\settings.json`; `OPENPERIPHERALS_DIR` overrides the folder for tests.
- EQ: 10 bands, -12 to +12 dB. G733 EQ writes are debounced by 600 ms and skipped if unchanged.
- Never send a value to a headset that the user has not set or that was not saved for it.
- The project is not a git repository, so there are no commit steps.

## Review Focus

- A damaged settings file: keep a copy as `settings.bad.json` and start with defaults (Task 1).
- Headset switched off while the receiver stays plugged in: show it as off, then re-send saved values when it returns (Task 4).
- Replies meant for other software on the same receiver: ignored, not read as ours (Task 3).
- Equalizer APO missing or its folder read-only: say so in plain words, do not crash (Task 2).
- Microphone and output running at different sample rates: the voice still plays at the right pitch (Task 5).

## Tasks

### Task 1: Settings, presets and profiles
**Files:** `native/Cargo.toml`, `native/src/{lib,model,store}.rs`
**Produces:** `Settings`, `DeviceSettings { eq: Option<EqState>, light: Option<Light>, sidetone: Option<u8>, auto_off: Option<u16> }`, `EqState { on, bands: Vec<Band>, preamp, auto_preamp, preset, output }`, `Band { on, kind: BandKind, freq, gain, q }`, `Profile`, `Store::{open(dir), save(&Settings)}`.
- [ ] Tests: defaults round-trip through JSON; unknown and missing fields load; a damaged file is kept as `settings.bad.json` and defaults are returned; applying a profile changes only EQ, light, sidetone and voice.
- [ ] Implement; `cargo test` passes.

### Task 2: Equalizer maths and Equalizer APO
**Files:** `native/src/{eq,apo,autoeq}.rs`
**Produces:** `eq::response(&EqState, f32) -> f32`, `eq::auto_preamp(&[Band]) -> f32`, `eq::headset_gains(&EqState) -> [i8; 10]`, `apo::to_text(&EqState) -> String`, `apo::parse(&str) -> Option<EqState>`, `apo::write(dir, &str) -> Result<Applied, ApoError>`, `autoeq::{parse_index, search, profile_url}`.
- [ ] Tests: a +6 dB peak reads 6.0 at its centre; auto preamp cancels the maximum; plain bands pass straight through to headset gains and others are sampled and limited to ±12; text survives export and import; missing folder gives `ApoError::NotInstalled`; index lines parse and search ranks oratory1990 first.
- [ ] Implement; tests pass.

### Task 3: Headset protocols
**Files:** `native/src/hid/{mod,logitech,hyperx,registry}.rs`
**Produces:** `trait Transport { write, read_timeout, send_feature, get_input }`, `trait Headset { caps, poll -> Status, set_sidetone, set_auto_off, set_eq, set_light, read_saved }`, `registry::connect() -> Option<Connected>`.
- [ ] Tests with a fake transport: breathe packet equals `00 b6 ff 0f a0 00 64`; battery 3735 mV is 37%; replies with another software id are skipped; HID++ errors surface; EQ write is `02` then signed gains; every HyperX packet matches the bytes in the sources; Cloud III S EQ sends ten packets with `01` at offset 9 of the last; Alpha S sends its toggle only when the state differs; Alpha 2 changes only the sidetone bytes.
- [ ] Implement; tests pass.

### Task 4: Headset worker
**Files:** `native/src/engine.rs`
**Produces:** `Engine::spawn(events) -> Engine`, `Command::{Apply(DeviceSettings), Raw(Vec<u8>), Rescan}`, `Event::{Connected, Status, Disconnected, Log, Error}`.
- [ ] Tests: several EQ changes inside 600 ms give one write; an unchanged EQ gives none; off then on sends saved values again; nothing is sent to a new headset with no saved values.
- [ ] Implement; tests pass.

### Task 5: Voice changer
**Files:** `native/src/voice/{mod,dsp}.rs`
**Produces:** `dsp::Chain::{new(rate), set(preset, pitch, gain), process(f32) -> f32}`, `Voice::{devices, start, stop, level}`.
- [ ] Tests: a 440 Hz tone at +12 semitones peaks near 880 Hz; normal voice passes unchanged; all presets stay finite and within ±1; 44.1 to 48 kHz resampling keeps the pitch.
- [ ] Implement; tests pass.

### Task 6: Stage interface, tray and Windows integration
**Files:** `native/ui/*.slint`, `native/src/{main,app,stage,tray,win}.rs`, `native/build.rs`
- [ ] Tests: the autostart command quotes the path and passes `--background`; the spring settles on its target; reduced motion jumps straight to it.
- [ ] Implement the seven pages, tray menu, single instance, hide on close, and autostart.

### Task 7: Finished executable
**Files:** `native/README.md`, `native/THIRD_PARTY.md`, `dist/OpenPeripherals.exe`
- [ ] Build release, then check in the running app: every page, saving across a restart, hide and reopen, second launch, `--background`, idle CPU and memory.
- [ ] Independent code review; fix what it finds.
