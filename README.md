# OpenPeripherals · Windows preview

Choose a device in the upper left to edit it. Use **Output** on the right to change Windows audio routing. Click the illustrated keys, G-buttons or mouse controls to set shortcuts. **Settings → Battery icons** offers Numbers, Rings and Bars for the headset and mouse.

![Mouse sensitivity, polling rate and button mapping alongside the G733 headset controls](docs/peripheral-controls.png)

The preview shows live G502 LIGHTSPEED readings and a simulated G733 headset.

## What you can try

The device picker sorts by category and model, with the headset first. Speakers open on **Equalizer**, with **Volume** second. In **Settings**, choose Ocean, Lilac or Mint and switch between light and dark.

| Device | Available controls |
| --- | --- |
| Logitech G733 | Headset controls and G-key shortcuts. G1 toggles the Windows default microphone while the app runs, including when a standalone mic is selected. |
| Logitech G502 LIGHTSPEED | Battery estimate, DPI, polling rate and additional shortcuts on secondary buttons. Original mouse actions still run. |
| Creative Pebble V3 | Animated ten-band EQ, six listening presets including Gaming and Footsteps, and a separate measured EQ through Equalizer APO. |
| Logitech Yeti Orb | Eight voice choices, pitch, noise reduction and **Find My Voice**. Compare your original recording with a processed preview. Closing the panel discards the recording. |
| Keyboards | Six Windows-wide shortcuts, available from the detected keyboard or Settings. |
| QwertyKey QK61HE-AL | WASD actuation and Rapid Trigger, A+D SOCD rules, RGB color, brightness and four effects. |

**Lighting** on the G502 and Yeti Orb uses Windows Dynamic Lighting. If Windows reports unavailable, enable Dynamic Lighting and check the priority of other RGB software. **Release** gives control back to Windows.

Keyboard controls are experimental. Hardware reads have been checked on a QK61HE-AL. Writes still need hands-on verification. [See the keyboard guide](native/README.md#keyboard-hardware) before changing settings.

Use **Custom keys** to send a key or combination from a G502 secondary button, G733 G-key or keyboard shortcut. You can also choose microphone mute, speaker mute, Discord mute, volume, playback and track controls. [See the shortcut guide](native/README.md#shortcuts).

G502 LIGHTSPEED readouts have been checked on hardware. G502 X support, mouse setting writes and end-to-end mute toggling still need hardware verification.

## Run the native app

The Windows x64 app includes Equalizer APO 1.4.2 for offline installation. On first launch, choose your playback device, microphone and effects. Select **Install Equalizer APO** and approve the Windows prompt, or choose **Not now** and return through **Settings → Sound setup**. Existing installations are reused. Audio may pause briefly during setup.

Install [Rust](https://rustup.rs) and Visual Studio C++ Build Tools on Windows. Quit any earlier version from the tray before starting the new build.

```powershell
cd native
cargo test --locked
cargo build --release --locked
.\target\release\OpenPeripherals.exe
```

On first launch, OpenPeripherals copies existing settings into `%APPDATA%\OpenPeripherals` and applies the saved startup preference. Existing Equalizer APO includes are reused to avoid applying effects twice. If prompted, use **Sound setup** to install the renamed voice plug-in.

For a separate preview, set `$env:OPENPERIPHERALS_DIR = "$PWD\target\preview"` before launching. This isolates settings and redirects Equalizer APO configuration to the preview folder. Hardware controls are still live.

See the [Windows guide](native/README.md) for audio setup, button mapping and troubleshooting. The [roadmap](docs/openperipherals-roadmap.md) describes planned work. The older Electron files at the repository root are separate from this preview.

## License

Copyright (C) 2026 the OpenPeripherals contributors.

OpenPeripherals is free software under the [GNU General Public License, version 3](LICENSE) only. You may use, change and share it. If you distribute it, changed or not, you must provide its source under the same license. It comes with no warranty.

The bundled Equalizer APO installer and the libraries keep their own licenses. See the [credits](native/THIRD_PARTY.md).
