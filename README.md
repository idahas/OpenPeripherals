# OpenPeripherals · Windows preview

OpenPeripherals extends OpenHeadset with a device picker for headsets, speakers, microphones, mice and keyboards. Select the device name beside **Settings** to switch views. Browsing leaves your Windows audio defaults alone.

![Mouse sensitivity, polling rate and button mapping alongside the G733 headset controls](docs/peripheral-controls.png)

The preview shows live G502 LIGHTSPEED readings and a simulated G733 headset.

## What you can try

| Device | Available controls |
| --- | --- |
| Logitech G733 | Headset controls and G-key shortcuts. G1 toggles the Windows default microphone while the app runs, including when a standalone mic is selected. |
| Logitech G502 LIGHTSPEED | Battery estimate, DPI, polling rate and additional shortcuts on secondary buttons. Original mouse actions still run. |
| Creative Pebble V3 | Volume, mute, output selection and a measured EQ preset through Equalizer APO. |
| Logitech Yeti Orb | Input controls and **Find My Voice**. Compare your original recording with a processed preview. Closing the panel discards the recording. |
| USB keyboards | Detection and illustration preview. Key programming is still planned. |

G502 LIGHTSPEED readouts have been checked on hardware. G502 X support, mouse setting writes and end-to-end mute toggling still need hardware verification.

## Run the native app

Install [Rust](https://rustup.rs) and Visual Studio C++ Build Tools on Windows. Quit any running OpenHeadset copy from its tray menu first. Otherwise Windows may bring that copy forward.

```powershell
cd native
cargo test --locked
cargo run --locked --bin openheadset-app
```

The window and settings folder retain the OpenHeadset name. A normal launch uses existing settings and applies the saved startup preference. For a separate preview, set `$env:OPENHEADSET_DIR = "$PWD\target\preview"` before launching. This isolates settings and redirects Equalizer APO configuration to the preview folder. Hardware controls are still live.

See the [Windows guide](native/README.md) for audio setup, button mapping and troubleshooting. The [roadmap](docs/openperipherals-roadmap.md) describes planned work. The older Electron files at the repository root are separate from this preview.
