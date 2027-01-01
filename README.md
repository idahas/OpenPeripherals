# Perimate · Windows preview

Choose a device in the upper left to edit it. The round buttons in the corners open the soundboard, the Windows sound devices, the volume of each app and, on the left, your profiles. The ring around a device shows its battery. Its picture shows the keys and buttons you press. Click the illustrated keys, G-buttons or mouse controls to set shortcuts. **Settings → Battery icons** offers Numbers, Rings and Bars for the headset, mouse and keyboard.

![Headset, mouse and keyboard pages: pressed buttons and keys light up, the Triggers page shows how far a key travels, and the Lighting page sets colours and effects](docs/peripheral-controls.png)

![Profiles that keep sound and lights together, Settings with search, themes and battery icons, display controls and the speaker equalizer](docs/profiles-settings-sound.png)

All pictures use simulated hardware so you can see which controls appear when a device supports them.

## Download

**[Download Perimate for Windows (64-bit)](https://github.com/idahas/OpenPeripherals/releases/latest/download/Perimate-Windows-x64.zip)**

Unpack the zip and start `Perimate.exe`; there is nothing to install. Windows may say it does not know the publisher, because the program is not signed: choose **More info → Run anyway**. Every version is listed under [Releases](https://github.com/idahas/OpenPeripherals/releases). If you used OpenPeripherals, quit it first. Your settings come along on the first start.

## What you can try

The device picker sorts by category and model, with the headset first. Speakers open on **Equalizer**, with **Volume** second. In **Settings**, choose one of eight themes, in dark, light or as Windows is set, and a colour of your own on top of it.

| Device | Available controls |
| --- | --- |
| Displays | **Display** shows the brightness, contrast and input choices the monitor advertises over DDC/CI. **Settings → Hide screens** removes screen entries from the picker. |
| XInput controllers | Live stick, trigger and button test, deadzone preview, battery level where available and a short vibration test. |
| DirectShow webcams | Manual and automatic controls for exposure, focus, zoom, brightness, contrast, saturation and white balance where supported, saved under names of your own. |
| RGB devices of other brands | Color, effects, brightness and speed for Razer, SteelSeries, HyperX, Corsair, ASUS, Gigabyte, ASRock, NZXT, VIA keyboards and Dynamic Lighting devices. No OpenRGB or vendor app needed. Not yet tried on the real devices. [See what is supported](native/README.md#lighting-drivers). |
| Mice, any brand | **Aim** adjusts Windows pointer speed and acceleration. **Wheel** sets the scroll lines, speed and direction, also for single programs, and can stop accidental double clicks. **Buttons → Two together** gives an action to holding the wheel, back or forward button while you scroll or click. |
| Keyboards, any brand | **Typing** adjusts Windows repeat speed and delay. |
| Headphones and HDMI or DisplayPort audio | **Equalizer** and **Volume** offer endpoint EQ, mute, metering and default playback selection. EQ requires Equalizer APO on that output. |
| Logitech G733 | Headset controls and G-key shortcuts. G1 toggles the Windows default microphone while the app runs, including when a standalone mic is selected. |
| Logitech G502 LIGHTSPEED | Battery estimate, DPI and its steps, polling rate, DPI shift while a button is held, and shortcuts on secondary buttons, with a second layer. **Turn off its own action** makes a button do only that. **Save in the mouse** writes steps, rate and simple buttons into its memory, and **Put the old one back** undoes it. Separate speed up and down and the lift-off height appear on mice that have them. |
| Speakers | Ten-band EQ with six listening presets, including Gaming and Footsteps, through Equalizer APO. |
| Logitech Yeti Orb | Eight voice choices, pitch, noise reduction and **Find My Voice**. Compare your original recording with a processed preview. Closing the panel discards the recording. |
| Keyboard shortcuts | Six Windows-wide shortcuts, available from the detected keyboard or Settings. |
| QwertyKey QK61HE-AL | **Triggers** sets Actuation and **Normal**, **Single RT** or **Dual RT** Rapid Trigger per key, with **Hairline**, **Balanced** and **Stable** presets, for WASD, the whole keyboard or the keys you choose, and shows live key travel. **SOCD** resolves up to 20 pairs of opposite keys (Last wins, Key 1 wins, Key 2 wins, Neutral). **Lighting** has all the firmware's effects, brightness, speed, direction, a foreground and a background colour and per-key painting. **Performance** shows the firmware, the 1K–8K polling rate, top and bottom deadband, the game lock and calibration. **Change keys and Fn** remaps keys on both layers, gives one key several actions by depth, by tap and hold, on/off or deepest-wins. **Test and calibrate** checks every key. |

**Lighting** works directly on the headset, the G502, the Yeti Orb and the QK61, without G HUB or Windows Dynamic Lighting. Pick any colour from the spectrum, a rainbow, or an effect. A colour picked there belongs to that device. Lights without one follow the Desk colour or the music, and **Desk is on** switches Autopilot and shared lights off together. Every menu of a device opens in the same screen. Devices that are switched off are not listed and appear by themselves when they are back.

**Flat EQ** clears the selected device’s EQ and band trims. Microphone pitch, voice effects and noise reduction stay as configured. Find it on the Equalizer tab for playback and Voice for a standalone microphone.

Keyboard controls are experimental. A QK61HE-AL confirmed lighting writes and restoration. Trigger writes still need hands-on verification. [See the keyboard guide](native/README.md#keyboard-hardware) before changing settings.

Use **Custom keys** to send a key or combination from a G502 secondary button, G733 G-key or keyboard shortcut. You can also choose microphone mute, speaker mute, Discord mute, volume, playback and track controls. [See the shortcut guide](native/README.md#shortcuts).

G502 LIGHTSPEED readouts have been checked on hardware. G502 X support, mouse setting writes and end-to-end mute toggling still need hardware verification.

## Desk

**Desk** in the top bar works across every device.

- **Autopilot** chooses a profile while an app runs, at a time of day, when the headset turns on or off, or when its battery is low. Afterwards it puts back only what the profile changed and you left alone. It looks at the names of running programs, never inside them.
- **Lights** sets one colour for every light, lights that follow the music and red lights while muted. Each device has its own brightness and can be left out. The QK61 stores its colour in its own memory, so it holds the colour of the desk and does not follow the beat.
- **Alerts** has pop-ups over games, low battery alerts, and sound that follows the headset.


Every output keeps its own curve, so speakers and headphones each get theirs back when you switch. **More** has a switch to share one curve instead. On **Equalizer**, the bars show what is playing, and **More** copies or pastes an equalizer as a short code. With headphones, the round button beside the Equalizer tab finds a curve made for them.

**Lights follow** lets all lights show the music, the main colour of the screen, or health and bomb in Counter-Strike 2 and Dota 2. The app writes a small file into the game's own folder for that, removes it when you switch it off, and needs one restart of the game. Dota 2 also needs the launch option `-gamestateintegration`.

**Off by themselves**, the button with the moon under Desk, Lights, turns every light you have set in the app off while you are away for 2 to 30 minutes, while the PC is locked, or every day between two times. They come back exactly as they were. Away means that neither the mouse, the keyboard nor a controller was used, so it also counts during a long film. The QK61 stores each change in its own memory, so it goes dark only after 10 minutes away, and it can be left out. Lights that you never set in the app stay as they are.

**Aim**, on the page of a mouse, converts your sensitivity from one game to another. **Match my old mouse** compares one swipe with each mouse and sets the DPI that feels the same.

**Profiles**, the button in the lower left corner, hold everything for one moment. Five small pictures choose what each one keeps: sound and voice, devices with their volume, one light for the desk, mouse DPI and the theme of the app. The sound follows what you change while the profile is in use. The rest stays as saved until you press **Keep everything as it is now**. Choose a profile again to leave it and put back what it changed. They are also in the tray, on a shortcut button and in scripts. What used to be scenes is here too: a scene and a profile with the same name are now one.

Profiles can keep the equalizer, lights, sidetone or voice the same everywhere, travel as a short code, and take macros and DPI steps from G HUB or Synapse files.

**Undo**, the arrow in the top bar or Ctrl + Z, takes back your last changes in the window, up to 40 of them. Ctrl + Y makes them again. It leaves alone what is stored in a device, such as DPI steps, triggers and painted keys, and what changed by itself.

**Settings** has a search that leads to any page of the app; Ctrl + F opens it from anywhere, the arrow keys choose a result, Enter opens it and Esc clears the search. **Backup** saves and restores every setting, and goes back to one of the last seven days. Soundboard files stay in the settings folder and are not part of it.

The window opens the way it was left: the same device, the headset's last page and the size of the window. **Settings → General** has **Keep above other windows** to hold the window over a game, next to **Reduce motion**, which turns animations off. Animations also slow down while the window is behind another one, so a full-screen game keeps the frames.

**Microphone sound** on the Voice page has a noise gate, a tone for your voice, a compressor and a softer S. The gate, compressor and softer S need the updated voice add-on. **Test microphone** records five seconds, says how the level is and plays it back. The recording stays in memory and is dropped afterwards.

**Settings → Pairing and updates** lists versions, opens the maker's page for updates and pairs a wireless Logitech device with its receiver. A link at the bottom opens the latest Perimate release. The app never writes firmware itself. **Settings** also has the window in German, Spanish, French, Portuguese and Romanian. Notes and messages stay in English.

## Voices and soundboard

**Make a voice** is on the **Voice** page of the microphone or headset and the soundboard in the lower right corner.

- **Make a voice** mixes pitch with ten parts, such as robot, echo, warmth, a noise gate and even loudness, and saves the result beside the ready-made voices.
- **Soundboard** plays WAV, MP3, M4A, AAC, WMA and FLAC files, up to a minute each, to you, into your microphone, or both. Everyone hears them in any app that uses that microphone. The first three sounds can have a shortcut button. Some programs, Discord among them, can take the microphone raw, without the effects of Windows. **Also for programs that take the microphone raw** covers those. Noise suppression that keeps only voices, such as Krisp or Discord's Voice Isolation, removes sounds in any case.

Coming from an earlier version, both ask once to update the voice add-on in Equalizer APO, which needs the Windows permission prompt.

## Control

Under **Control**, in the bar at the top:

- **Everyday** has twelve buttons you choose yourself and the volume of speakers and microphone.
- **Quick panel** opens over anything with Ctrl + Alt + Space. Type what you want ("mute", "bass", "discord") and press Enter, or turn volumes with the left and right arrow.
- **Shortcuts** gives a key, a mouse button or a headset button up to three jobs: tap, double tap and hold. Among them are push to talk and push to mute, which last as long as you hold. Each can do several things in a row: anything the app can do, press keys, type a text, open an app or wait. A shortcut can work everywhere or only in one game. Those used twice, taken by another app or needed by every app, such as Ctrl + C, are marked, and **Use it only here** takes the key away from the others. **Ready-made** has some to start from, and all of them can be paused. Several keys from one press stay off in games unless you allow them, because some games ban players for it. Texts are saved readable in the settings file, so do not use them for passwords.
- **Device order** keeps your order of sound devices. If you turn it on, the best one that is connected is chosen whenever a device comes or goes.
- **Games** lists the games you have played, and can offer a new one its own sound, mouse DPI and shortcuts. Each becomes a profile that Autopilot chooses. **Keys** sets the triggers of a QK61HE-AL while the game runs and puts them back afterwards. For Counter-Strike 2 it switches SOCD off by itself, as long as this app runs.
- **Macros** records keys and mouse buttons with their pauses and plays them once, while you hold the button, or until you press it again. **Game Mode** keeps the Windows key and others you choose quiet while a game is in front.
- **Fix my sound** looks for what is muted, silent or wrongly chosen and repairs it.

The device menu in the upper left shows everything that is connected with its battery and, once the app has learned it, how long that lasts. Volume, microphone and the balance between game and chat are there too.

The battery button there, on the headset page and on the mouse page opens **Battery history**: the last day or week of every battery, with a bar along the bottom while it was charging. Move the pointer over it to read a moment. The app writes it down while it runs, keeps two weeks and leaves a gap for the time a device was off. **Export CSV** saves the recorded changes as a spreadsheet file, and **Clear** removes the history after a second click. It is a small file on this PC, `batteries.json` beside the settings.

In **App volume**, in the lower right corner, there are volumes for games, chat and music, and every app gets its volume back when it starts again. The speaker beside an app chooses the output it plays on. Windows remembers that choice; some apps move only after a restart.

## Scripts

For a Stream Deck or a script, start the program with `--profile "Late night"`, `--next-profile`, `--sound "Airhorn"`, `--stop-sounds`, `--mute` or `--equalizer`. `--do` takes anything a shortcut can do, such as `--do "volume +5"`, `--do "music 40"`, `--do next-output` or `--do panel`. The older `--scene` and `--next-scene` still work. The copy that is already open does the work.

## Run the native app

The Windows x64 app includes Equalizer APO 1.4.2 for offline installation. On first launch, choose your playback device, microphone and effects. Select **Install Equalizer APO** and approve the Windows prompt, or choose **Not now** and return through **Settings → Sound setup**. Existing installations are reused. Audio may pause briefly during setup.

Install [Rust](https://rustup.rs) and Visual Studio C++ Build Tools on Windows. Quit any earlier version from the tray before starting the new build.

```powershell
cd native
cargo test --locked
cargo build --release --locked
.\target\release\Perimate.exe
```

On first launch, Perimate copies existing settings into `%APPDATA%\Perimate` and applies the saved startup preference. Existing Equalizer APO includes are reused to avoid applying effects twice. If prompted, use **Sound setup** to install the renamed voice plug-in.

For a separate preview, set `$env:OPENPERIPHERALS_DIR = "$PWD\target\preview"` before launching. This isolates settings and redirects Equalizer APO configuration to the preview folder. Hardware controls are still live.

See the [Windows guide](native/README.md) for audio setup, button mapping and troubleshooting. The [roadmap](docs/openperipherals-roadmap.md) describes planned work. The older Electron files at the repository root are separate from this preview.

## License

Copyright (C) 2026 the Perimate contributors.

Perimate is free software under the [GNU General Public License, version 3](LICENSE) only. You may use, change and share it. If you distribute it, changed or not, you must provide its source under the same license. It comes with no warranty.

The bundled Equalizer APO installer and the libraries keep their own licenses. See the [credits](native/THIRD_PARTY.md).
