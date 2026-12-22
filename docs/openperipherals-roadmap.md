# OpenPeripherals roadmap

Draft for discussion, based on OpenHeadset 1.2.0 at d64465b.

## What the first release should do

Open the app on the last selected device. Use the device name to switch between a headset, speakers, a standalone microphone, a mouse and a keyboard. Choose speakers for playback and a USB mic for chat. Tune each independently. Adjust a supported mouse's DPI and a supported keyboard's lighting. Unplug the headset and keep working. Reconnect it and recover its settings without changing the other devices.

Keep Windows, Rust, Slint, the tray and local settings. Build in `native/`. Leave the older Electron app untouched during the transition. Ship the first preview under the OpenPeripherals name after upgrade testing. Decide on the GitHub rename separately with the repository owner.

## Keep the existing Stage

Show one large, friendly illustration at a time. Preserve the headset artwork, rounded controls, teal palette, soft glow, springy motion and floating bottom dock. Keep the main window free of a sidebar or card grid.

Turn the current device name into a small rounded picker. On selection, fade the illustration out and bring the next one in with the existing scale and position animation. Update the dock and controls together. Remember the last page per device. Switching the view never applies a profile or changes audio routing.

| Selection | Illustration | Example dock pages when supported |
|---|---|---|
| Headset | Original headset | Equalizer, Voice, Headset, Lighting |
| G502 X | Rounded mouse with a scroll wheel and thumb rest | DPI, Buttons, Mouse |
| QK61 | Compact keyboard with pillowy keycaps | Keys, Actuation, Keyboard, Lighting |
| Yeti Orb | Spherical microphone on a little stand | Level, Voice, Microphone, Lighting |
| Pebble V3 | Pair of rounded speakers with angled drivers | Equalizer, Speakers |

Reuse the Slint drawing style and motion of HeadsetShape. Give the keyboard a wider frame to keep the keys legible. On the Buttons or Keys page, highlight the part being edited. Keep device selection available when a device goes offline.

## Milestones

| Order | Deliverable | How we know it works |
|---|---|---|
| 1 | Existing Stage with a compact device picker, simulated devices and read-only discovery | All five categories appear in demo mode. Switching devices never changes Windows defaults. Unplugging one device leaves the rest available. |
| 2 | Multiple live devices and upgrade support | Existing headset pages work through the new manager. Two identical devices keep separate settings when identifiable. Delayed events from a removed device are ignored. |
| 3 | Speakers and standalone microphones | Change playback and recording defaults explicitly. Save speaker EQ and mic processing independently. Verify a second output and mic remain unaffected. |
| 4 | First mouse and keyboard | Verify one model and connection type per category on real hardware. Read current values, change one setting, confirm it, restore it, then repeat after reconnect. |
| 5 | OpenPeripherals preview | Upgrade from an existing install, check tray, startup, settings and audio integration, then test rollback. Publish a compatibility table with evidence for each feature. |
| 6 | Shared profiles and wider support | Switch between Work and Gaming from the tray. Missing devices are skipped and reported. Add models using the same acceptance tests. |

Begin read-only mouse and keyboard discovery in milestone 1. Test configuration after milestone 2 alongside audio. The first public preview needs both input categories to have a useful verified control.

## First hardware test setup

These are planned tests on available hardware. Manufacturer specifications establish product features only. OpenPeripherals compatibility still needs verification. Connection paths below are proposed test conditions.

| Target | First test | Acceptance check |
|---|---|---|
| [Creative Pebble V3](https://us.creative.com/p/speakers/creative-pebble-v3) | Start with USB audio. Test Windows volume, mute and software EQ. | Switch to a headset and back. The headset never inherits speaker EQ. Test Bluetooth separately. With AUX, identify the computer's audio output rather than guessing the speaker model. |
| [Logitech G Yeti Orb](https://www.logitechg.com/en-us/shop/p/yeti-orb-gaming-microphone.988-000549) | Show USB input level, meter and mute. Test optional denoise before investigating LIGHTSYNC. | Record a short sample with effects on and off. A second microphone remains unaffected. Group any verified lighting interface with the mic. |
| [Logitech G502 X LIGHTSPEED](https://www.logitechg.com/en-us/discover/learn/g502-hero-vs-g502-x) | Identify the mouse behind its wireless receiver. Probe battery and DPI support before testing one reversible DPI change. | Read back the new DPI, restore the original value and check after sleep and wake. Distinguish the X from the PLUS and older G502 models. |
| [QwertyKey QK61 HE-AL Vector](https://qwertykey.ro/products/qk61-he-al-vector-alb-hall-effect-rapid-trigger-rgb-snap-tap-switch-uri-magnetice-gaming-aluminium-mechanical-keyboard) | Identify the configuration interface and establish whether a documented or verified lighting command is available. | Change and restore one lighting setting without altering key behavior. Defer per-key actuation and Rapid Trigger until settings can be backed up and restored. |

Use the four models as demo fixtures alongside a simulated G733. For the first live demo, keep the Pebble playing while monitoring the Orb, let the mouse sleep and wake, then reconnect the keyboard. Check that the audio continues, picker entries do not duplicate and Windows defaults stay unchanged. Log unsupported controls separately from failures.

## Architecture and implementation

### 1. Start with a read-only device list

1. Capture the current Rust test results, sample settings and demo headset behavior. Keep the existing headset controls working during the transition.
2. Introduce device records with an instance ID, model, connection, online state and supported controls. Keep the transport address separate from saved identity. Represent ranges, steps and allowed values for each control.
3. Extend `native/src/hid/registry.rs` to enumerate candidates. Combine these with playback and recording endpoints from `sound.rs`. Group related interfaces only when the association is reliable. Let users link ambiguous endpoints or leave them separate. A shared receiver can represent several devices.
4. Extend `hid/demo.rs` with a five-device desk, duplicate models, disconnects and errors. Extend the existing Stage with a device picker in `ui/app.slint` and selection handling in `src/app.rs`. Keep the old headset page accessible.
5. Show which controls come from Windows, optional audio processing or device firmware. For an unknown device, show identification and connection information only. Do not send speculative commands.

**First pull request** covers the record type, simulated desk, device picker, matching illustrations and selection tests. It leaves live hardware writes, startup, settings paths and branding unchanged. The next pull request adds live enumeration and deduplication.

### 2. Route commands and migrate settings

- Replace the single active headset in `engine.rs` with sessions keyed by device instance. Include instance and connection generation in commands and events. Serialize traffic on a shared receiver. Keep timeouts, retries and pending changes local to the affected session.
- Wrap the current Logitech and HyperX headset implementations. Add separate implementations for mouse and keyboard features. Share battery and lighting controls where their reported capabilities match.
- Version the schema in `model.rs` and `store.rs`. Prefer stable hardware identifiers. When identical devices lack reliable identity, ask for a mapping before restoring settings. Never select one by enumeration order.
- Import a copy of the old settings, including presets, profiles, global voice settings and the legacy fallback entry. Preserve the original file. Keep ambiguous settings unassigned until confirmed. Test repeat launches, corrupt input and interrupted migration.

### 3. Separate audio paths

The current `apo.rs` distinguishes playback from capture. The same processing can reach multiple enabled endpoints. The existing `model.rs` stores voice settings globally.

- Use Windows endpoint controls for volume, mute and explicit default selection where available. Keep browsing separate from changing the default device.
- Store playback EQ and capture effects by endpoint. Verify endpoint targeting with two outputs and two inputs before enabling independent effects. If targeting cannot be verified, expose the shared scope clearly and leave independent effects disabled.
- Keep headphone AutoEq matching off for speakers. Preserve the existing safeguard against applying hardware and software EQ twice. Offer optional Equalizer APO setup only for features that need it.
- Test that bypassing effects restores clean audio and preserves unrelated Equalizer APO configuration.

### 4. Choose narrow hardware targets

| Category | First useful control | Expand after verification |
|---|---|---|
| Mouse | Read and set DPI within supported steps | Battery, polling rate, buttons, onboard profiles |
| Keyboard | Lighting brightness or effect | Zones, per-key colour, remapping, layers |
| Speakers | Output volume, mute and software EQ | Hardware DSP and lighting on specific models |
| Standalone mic | Input level, mute, meter and optional denoise | Hardware gain, monitoring and pickup pattern where supported |
| Headsets | Preserve existing controls and profiles | Validate additional models and transports |

For each model, record vendor/product IDs, firmware, connection type, feature, permitted values, test evidence and recovery steps. Track detected, simulated, and hardware-verified support separately. A working USB cable path does not establish receiver or Bluetooth support. The current native README says headset commands still need real-device testing.

### 5. Release and expand

- Audit executable metadata, tray identity, single-instance lock, startup entries, settings directory, Equalizer APO includes and voice plug-in paths. Retain compatibility names where a rename could break installed audio processing. Verify one startup entry and one running app after upgrade.
- Test a clean install and an upgrade with and without Equalizer APO. Exercise sleep, wake, unplug, reconnect, app restart and failed writes. Run `cargo test` and `cargo build --release` from `native/`. Use an isolated `OPENHEADSET_DIR` for development and real Windows hardware for final acceptance.
- Add profiles that reference per-device settings. Preview changes, report partial failures and allow restoring previous values. Add per-game switching and lighting sync after manual switching is reliable.
- Defer macros, system-wide input interception, firmware updates and additional operating systems until the core device model is proven.
