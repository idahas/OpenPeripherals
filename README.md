# OpenPeripherals · Windows preview

Choose a device in the upper left to edit it. The round buttons in the corners open the soundboard, the Windows sound devices, the volume of each app and, on the left, your profiles. The ring around a device shows its battery. Its picture shows the keys and buttons you press. Click the illustrated keys, G-buttons or mouse controls to set shortcuts. **Settings → Battery icons** offers Numbers, Rings and Bars for the headset, mouse and keyboard.

![Headset, mouse and keyboard pages: pressed buttons and keys light up, and the Triggers page shows how far a key travels](docs/peripheral-controls.png)

![Display, webcam and controller panels alongside Settings in light Mint and dark Lilac](docs/hardware-preview.png)

All pictures use simulated hardware so you can see which controls appear when a device supports them.

## What you can try

The device picker sorts by category and model, with the headset first. Speakers open on **Equalizer**, with **Volume** second. In **Settings**, choose one of eight themes, in dark, light or as Windows is set, and a colour of your own on top of it.

| Device | Available controls |
| --- | --- |
| Displays | **Display** shows the brightness, contrast and input choices the monitor advertises over DDC/CI. **Settings → Hide screens** removes screen entries from the picker. |
| XInput controllers | Live stick, trigger and button test, deadzone preview, battery level where available and a short vibration test. |
| DirectShow webcams | Manual and automatic controls for exposure, focus, zoom, brightness, contrast, saturation and white balance where supported. |
| RGB devices of other brands | Color, effects, brightness and speed for Razer, SteelSeries, HyperX, Corsair, ASUS, Gigabyte, ASRock, NZXT, VIA keyboards and Dynamic Lighting devices. No OpenRGB or vendor app needed. Not yet tried on the real devices. [See what is supported](native/README.md#lighting-drivers). |
| Mice, any brand | **Pointer** adjusts Windows pointer speed and wheel scrolling. |
| Keyboards, any brand | **Typing** adjusts Windows repeat speed and delay. |
| Headphones and HDMI or DisplayPort audio | **Equalizer** and **Volume** offer endpoint EQ, mute, metering and default playback selection. EQ requires Equalizer APO on that output. |
| Logitech G733 | Headset controls and G-key shortcuts. G1 toggles the Windows default microphone while the app runs, including when a standalone mic is selected. |
| Logitech G502 LIGHTSPEED | Battery estimate, DPI, polling rate and additional shortcuts on secondary buttons. Original mouse actions still run. |
| Speakers | Ten-band EQ with six listening presets, including Gaming and Footsteps, through Equalizer APO. |
| Logitech Yeti Orb | Eight voice choices, pitch, noise reduction and **Find My Voice**. Compare your original recording with a processed preview. Closing the panel discards the recording. |
| Keyboard shortcuts | Six Windows-wide shortcuts, available from the detected keyboard or Settings. |
| QwertyKey QK61HE-AL | Actuation and Rapid Trigger for WASD, every key or the ones you choose, A+D SOCD rules, live key travel, other triggers while a game runs, RGB color, brightness and four effects. |

**Lighting** works directly on the headset, the G502, the Yeti Orb and the QK61, without G HUB or Windows Dynamic Lighting. Pick any colour from the spectrum, a rainbow, or an effect. A colour picked there belongs to that device. Lights without one follow the Desk colour or the music, and **Desk is on** switches scenes, rules and shared lights off together. Every menu of a device opens in the same screen. Devices that are switched off are not listed and appear by themselves when they are back.

**Flat EQ** clears the selected device’s EQ and band trims. Microphone pitch, voice effects and noise reduction stay as configured. Find it on the Equalizer tab for playback and Voice for a standalone microphone.

Keyboard controls are experimental. A QK61HE-AL confirmed lighting writes and restoration. Trigger writes still need hands-on verification. [See the keyboard guide](native/README.md#keyboard-hardware) before changing settings.

Use **Custom keys** to send a key or combination from a G502 secondary button, G733 G-key or keyboard shortcut. You can also choose microphone mute, speaker mute, Discord mute, volume, playback and track controls. [See the shortcut guide](native/README.md#shortcuts).

G502 LIGHTSPEED readouts have been checked on hardware. G502 X support, mouse setting writes and end-to-end mute toggling still need hardware verification.

## Desk

**Desk** in the top bar works across every device.

- **Scenes** keep the sound, playback and microphone devices with their volume, lights and, if you choose it, mouse DPI and the theme of the app. Switch from the window, the tray, a shortcut button or a script.
- **Autopilot** chooses a scene while an app runs, at a time of day, when the headset turns on or off, or when its battery is low. Afterwards it puts back only what the scene changed and you left alone. It looks at the names of running programs, never inside them.
- **Lights** sets one colour for every light, lights that follow the music and red lights while muted. Each device has its own brightness and can be left out. The QK61 stores its colour in its own memory, so it holds the colour of the desk and does not follow the beat.
- **Alerts** has pop-ups over games, low battery alerts, and sound that follows the headset.
- **Backup** saves and restores every setting. Soundboard files stay in the settings folder and are not part of it. A copy is also kept each day, for seven days.

On **Equalizer**, the bars show what is playing, and **More** copies or pastes an equalizer as a short code. With headphones, the round button beside the Equalizer tab finds a curve made for them.

**Aim**, on the page of a mouse, converts your sensitivity from one game to another.

## Voices and soundboard

**Make a voice** is on the **Voice** page and the soundboard in the lower right corner.

- **Make a voice** mixes pitch with ten parts, such as robot, echo, warmth, a noise gate and even loudness, and saves the result beside the ready-made voices.
- **Soundboard** plays WAV, MP3, M4A, AAC, WMA and FLAC files, up to a minute each, to you, into your microphone, or both. Everyone hears them in any app that uses that microphone. The first three sounds can have a shortcut button. Some programs, Discord among them, can take the microphone raw, without the effects of Windows. **Also for programs that take the microphone raw** covers those. Noise suppression that keeps only voices, such as Krisp or Discord's Voice Isolation, removes sounds in any case.

Coming from an earlier version, both ask once to update the voice add-on in Equalizer APO, which needs the Windows permission prompt.

## Control

Under **Control**, in the bar at the top:

- **Everyday** has twelve buttons you choose yourself, the volume of speakers and microphone, and a timer that stops the music or sends the PC to sleep.
- **Quick panel** opens over anything with Ctrl + Alt + Space. Type what you want ("mute", "bass", "discord") and press Enter, or turn volumes with the left and right arrow.
- **Shortcuts** gives a key, a mouse button or a headset button up to three jobs: tap, double tap and hold. Each can do several things in a row: anything the app can do, press keys, type a text, open an app or wait. A shortcut can work everywhere or only in one game. Those used twice or taken by another app are marked. **Ready-made** has some to start from, and all of them can be paused. Several keys from one press stay off in games unless you allow them, because some games ban players for it. Texts are saved readable in the settings file, so do not use them for passwords.
- **Device order** keeps your order of sound devices. If you turn it on, the best one that is connected is chosen whenever a device comes or goes.
- **Games** lists the games you have played, and can offer a new one its own sound, mouse DPI and shortcuts. Each becomes a scene that Autopilot chooses. **Keys** sets the triggers of a QK61HE-AL while the game runs and puts them back afterwards. For Counter-Strike 2 it switches SOCD off by itself, as long as this app runs.
- **Phone** shows a code for your phone's camera. The page it opens has big buttons for scenes, sounds, mute and volume. It is off until you turn it on, works only in your own network and cannot type, open apps or change settings. The connection is not encrypted, so use it only in a network you trust. **New address** locks out every phone that had the old one.
- **Fix my sound** looks for what is muted, silent or wrongly chosen and repairs it.

In **App volume**, in the lower right corner, there are volumes for games, chat and music, and every app gets its volume back when it starts again.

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
