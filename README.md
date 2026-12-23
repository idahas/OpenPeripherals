# OpenPeripherals · Windows preview

Choose a device in the upper left to edit it. Use **Output** on the right to change Windows audio routing. Click the illustrated keys, G-buttons or mouse controls to set shortcuts. **Settings → Battery icons** offers Numbers, Rings and Bars for the headset and mouse.

![Mouse sensitivity, polling rate and button mapping alongside the G733 headset controls](docs/peripheral-controls.png)

The preview shows live G502 LIGHTSPEED readings and a simulated G733 headset.

![Display, webcam and controller panels alongside Settings in light Mint and dark Lilac](docs/hardware-preview.png)

The panels above use simulated hardware so you can see which controls appear when a device supports them.

## What you can try

The device picker sorts by category and model, with the headset first. Speakers open on **Equalizer**, with **Volume** second. In **Settings**, choose Ocean, Lilac or Mint and switch between light and dark.

| Device | Available controls |
| --- | --- |
| Displays | **Display** shows the brightness, contrast and input choices the monitor advertises over DDC/CI. **Settings → Hide screens** removes screen entries from the picker. |
| XInput controllers | Live stick, trigger and button test, deadzone preview, battery level where available and a short vibration test. |
| DirectShow webcams | Manual and automatic controls for exposure, focus, zoom, brightness, contrast, saturation and white balance where supported. |
| OpenRGB devices | Enable the local SDK server in OpenRGB, then switch on **Settings → OpenRGB**. Pick a controller for a solid color, a rainbow across LEDs or lights off. |
| USB lighting preview | Razer DeathAdder V2 and Viper Mini, SteelSeries Rival 3 wired, Corsair Commander Pro and Lighting Node Pro. [Check compatibility](native/README.md#lighting-drivers). |
| Mice, any brand | **Pointer** adjusts Windows pointer speed and wheel scrolling. |
| Keyboards, any brand | **Typing** adjusts Windows repeat speed and delay. |
| Headphones and HDMI or DisplayPort audio | **Equalizer** and **Volume** offer endpoint EQ, mute, metering and default playback selection. EQ requires Equalizer APO on that output. |
| Logitech G733 | Headset controls and G-key shortcuts. G1 toggles the Windows default microphone while the app runs, including when a standalone mic is selected. |
| Logitech G502 LIGHTSPEED | Battery estimate, DPI, polling rate and additional shortcuts on secondary buttons. Original mouse actions still run. |
| Creative Pebble V3 | Animated ten-band EQ, six listening presets including Gaming and Footsteps, and a separate measured EQ through Equalizer APO. |
| Logitech Yeti Orb | Eight voice choices, pitch, noise reduction and **Find My Voice**. Compare your original recording with a processed preview. Closing the panel discards the recording. |
| Keyboard shortcuts | Six Windows-wide shortcuts, available from the detected keyboard or Settings. |
| QwertyKey QK61HE-AL | WASD actuation and Rapid Trigger, A+D SOCD rules, RGB color, brightness and four effects. |

**Lighting** works directly on the headset, the G502, the Yeti Orb and the QK61, without G HUB or Windows Dynamic Lighting. Pick any colour from the spectrum, a rainbow, or an effect. Every menu of a device opens in the same screen. Devices that are switched off are not listed and appear by themselves when they are back.

**Flat EQ** clears the selected device’s EQ, band trims and measured correction. Microphone pitch, voice effects and noise reduction stay as configured. Find it on the Equalizer tab for playback and Voice for a standalone microphone.

Keyboard controls are experimental. A QK61HE-AL confirmed lighting writes and restoration. Trigger writes still need hands-on verification. [See the keyboard guide](native/README.md#keyboard-hardware) before changing settings.

Use **Custom keys** to send a key or combination from a G502 secondary button, G733 G-key or keyboard shortcut. You can also choose microphone mute, speaker mute, Discord mute, volume, playback and track controls. [See the shortcut guide](native/README.md#shortcuts).

G502 LIGHTSPEED readouts have been checked on hardware. G502 X support, mouse setting writes and end-to-end mute toggling still need hardware verification.

## Desk

**Desk** in the top bar works across every device.

- **Scenes** keep the sound, playback and microphone devices with their volume, lights and, if you choose it, mouse DPI. Switch from the window, the tray, a shortcut button or a script.
- **Autopilot** chooses a scene while an app runs, at a time of day, when the headset turns on or off, or when its battery is low. Afterwards it puts back only what the scene changed and you left alone. It looks at the names of running programs, never inside them.
- **App volume** is the Windows volume of each app on the current output.
- **Lights & alerts** sets one colour for every light, lights that follow the music, red lights while muted, pop-ups over games, low battery alerts, and sound that follows the headset.
- **Aim** converts mouse sensitivity between games.
- **Backup** saves and restores every setting. Soundboard files stay in the settings folder and are not part of it. A copy is also kept each day, for seven days.

On **Equalizer**, **Compare** takes the curve out at a matched level (system-wide equalizer only for the level), the bars show what is playing, and **More** copies or pastes an equalizer as a short code.

## Voices and soundboard

Both are on the **Voice** page.

- **Make a voice** mixes pitch with ten parts, such as robot, echo, warmth, a noise gate and even loudness, and saves the result beside the ready-made voices.
- **Soundboard** plays WAV, MP3, M4A, AAC, WMA and FLAC files, up to a minute each, to you, into your microphone, or both. Everyone hears them in any app that uses that microphone. The first three sounds can have a shortcut button.

Coming from an earlier version, both ask once to update the voice add-on in Equalizer APO, which needs the Windows permission prompt.

## Control

Under **Control**, in the bar at the top:

- **Quick panel** opens over anything with Ctrl + Alt + Space. Type what you want ("mute", "bass", "discord") and press Enter, or turn volumes with the left and right arrow.
- **Shortcuts** gives a key, a mouse button or a headset button up to three jobs: tap, double tap and hold. Each can do several things in a row: anything the app can do, press keys, type a text, open an app or wait. A shortcut can work everywhere or only in one game. Those used twice or taken by another app are marked. Several keys from one press stay off in games unless you allow them, because some games ban players for it. Texts are saved readable in the settings file, so do not use them for passwords.
- **Sound devices** keeps your order. If you turn it on, the best one that is connected is chosen whenever a device comes or goes.
- **Games** lists the games you have played, and can offer a new one its own sound, mouse DPI and shortcuts. Each becomes a scene that Autopilot chooses.
- **Phone** shows a code for your phone's camera. The page it opens has big buttons for scenes, sounds, mute and volume. It is off until you turn it on, works only in your own network and cannot type, open apps or change settings. The connection is not encrypted, so use it only in a network you trust. **New address** locks out every phone that had the old one.
- **Fix my sound** looks for what is muted, silent or wrongly chosen and repairs it.

Under **Desk → App volume** there are volumes for games, chat and music, and every app gets its volume back when it starts again.

## Scripts

For a Stream Deck or a script, start the program with `--scene "Late night"`, `--next-scene`, `--profile Gaming`, `--sound "Airhorn"`, `--stop-sounds`, `--mute` or `--equalizer`. `--do` takes anything a shortcut can do, such as `--do "volume +5"`, `--do "music 40"`, `--do next-output` or `--do panel`. The copy that is already open does the work.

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
