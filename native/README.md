# Perimate for Windows

Manage headsets, speakers, microphones, keyboards and supported mice from one Windows app.
The native interface uses Rust and Slint and runs without G HUB or NGENUITY.

Start `Perimate.exe`. Closing the window keeps it running next to the clock; quit it from that
icon's menu or from Settings. It starts with Windows, in the background, unless you switch that off
in Settings.

## Sony INZONE H9 II

Connect the USB transceiver in PC mode. Choose **INZONE H9 II** in the device picker. The headset's Game endpoint provides the device page even when it is the default output. Chat remains separately routable in Windows.

- **Sound** controls headset volume and the hardware Game/Chat mix. Use the center button to return to an even mix. Perimate uses adjustable stereo crossfeed for spatial sound and linked stereo compression for dynamic range.
- **Equalizer** has ten bands from 31.5 Hz to 16 kHz, Standard and Immersive modes, and seven built-in presets. All playback edits take effect immediately. **Online EQs** stays open as you try presets and search results. **A/B** swaps the last two playback settings. **Restore previous** returns to the settings from before the first change in this session and resets the comparison.
- **Online EQs** includes eight H9 II community presets that work offline. These use Standard mode and preserve your spatial sound and dynamic range settings. Check volume before applying large boosts.
  - [Hitohashi Majika](https://note.com/hitohashimajika/n/n1c9c7cbd5a41) published Balanced for everyday use, Tactical FPS for Valorant and Rainbow Six Siege, and EDM for electronic music in 2026. The author recommends turning off spatial sound and dynamic range control for these three. Movies ’25 and FPS ’25 are the earlier general and competitive curves.
  - Neutral uses the [community transcription](https://www.reddit.com/r/playstation/comments/1rdvcao/) of the [GadgetryTech H9 II review](https://www.youtube.com/watch?v=Fpg0DpBCsGo).
  - Deep bass and Light bass come from [Shi's H9 II review](https://shi-blogdayo.com/inzone-h9-ii/), including the lighter Sound Connect curve adapted for PC.
  - The separate [AutoEq catalog](https://github.com/jaakkopasanen/AutoEq/blob/master/results/INDEX.md) shows exact matches when opened. Search any model to try its measurement mapped to ten bands. The original H9 and H9 II are different headphones.
- **Settings → Battery icons → Headset** controls the H9 II tray indicator. Windows may put the icon in the overflow area.
- **Noise** selects noise cancellation, ambient sound or off. In ambient mode, adjust the level and Focus on Voice. Choose which modes the NC/AMB button cycles through and which starts with the headset.
  - **Deep Focus** pairs noise cancellation with locally generated brown noise on the H9 II Game output. Its slider controls only the noise. At 0% the headset still cancels noise. The slider starts at 15% each time Perimate launches, and playback starts only when you turn it on. Switching Deep Focus off or quitting Perimate restores the previous noise mode while the headset is connected. If you choose a different mode, playback stops and your new choice takes priority.
  - **Full surroundings** sets ambient sound to 20 with voice focus off. **Conversation** uses the same level with voice focus on. **Return** restores the mode, level and voice focus from before the first shortcut. These shortcuts leave startup settings alone. The receiver exposes no separate noise cancellation strength setting.
- **Device** sets the idle timer, Bluetooth startup behavior, alerts and voice guide language. Both firmware versions are read only.

Headset controls take effect immediately. Perimate checks the receiver's response and refreshes the displayed values. The supported USB ID is 054c:0fa8. Bluetooth alone does not provide these controls.

INZONE Hub is optional. For playback effects, route audio to **INZONE H9 II - Game** and choose **Set up playback** if prompted. Setup installs Equalizer APO and Perimate's processor for Game. It restarts Windows audio and sets `DisableProtectedAudioDG=1` system-wide, reducing audio process isolation and potentially affecting protected playback. If removing Hub creates a new Game output, restart Perimate and repeat setup for that output.

On first use, Perimate can import an existing Sony Game configuration. Playback changes are saved automatically in `inzone-sound.json`. Named profiles live in `inzone-profiles.json`. Stereo processing does not reproduce Sony's personalized 7.1 sound field. The H9 II page leaves microphone processing and sidetone alone.

Protocol reference: [ZoneOut's H9 II report documentation](https://github.com/marcinjakubowski/zoneout/blob/main/SPECS.md).

## Controls across brands

Open **Aim** and **Wheel** on a mouse or **Typing** on a keyboard. On laptops or receivers that do not identify their individual devices they are in **Settings** instead. The app groups HID collections under USB or Bluetooth devices. Windows may expose only the receiver, so power detection depends on the device.

Pointer speed, scroll amount, key repeat rate and delay are [Windows user preferences](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow) shared by all corresponding devices. Use **Apply** on the individual control, or **Undo** before leaving the panel. Changes persist after exit. Hardware DPI, actuation and onboard profiles stay unchanged. Games reading raw input may ignore Windows pointer speed.

Headphone and display audio endpoints have separate **Equalizer** and **Volume** tabs. Volume, mute and metering depend on the Windows audio driver. Install Equalizer APO on the selected output for custom EQ. Virtual cables stay out of the device picker.

## Displays, cameras and controllers

Use **Display** for physical monitor settings. Windows may expose an audio endpoint separately when the display name cannot be matched. The picker hides both entries with **Settings → Hide screens**. Windows playback routing stays available under Output. For DDC/CI, enable the option on your monitor and connect it directly if the dock blocks commands. Switching inputs requires an explicit **Switch** and can make this PC disappear from the monitor. Cloned outputs are skipped when the physical target is ambiguous. The G27Q reported brightness. The Odyssey G61SD reported brightness, contrast and three inputs. Only the reads have been checked on these screens.

**Camera** uses driver-reported DirectShow ranges. Opening it can activate the camera indicator. No video stream is recorded or sent by the app. A driver may reset its own values on reconnect or when another app opens the camera.

**Test** shows XInput controller input and available battery information. The adjustable deadzone is a visual test only. The vibration button runs both motors for about a third of a second. Drivers can expose a non-Xbox controller to Windows as an XInput device.

## Lighting drivers

The app sets these lights itself over USB. No other lighting program, server or driver is needed. A mouse or keyboard gets a **Lighting** menu, anything else its own entry in the picker. Solid, breathing, rainbow, brightness and speed work the same everywhere, are saved for each device and come back when it is plugged in again. The colour of the desk, the red light of a muted microphone and lights that follow the music include them.

| Hardware | What works |
| --- | --- |
| Razer | 184 mice, keyboards, mats, headsets and docks, each light on its own |
| Logitech | Devices with HID++ lights (features 8070 and 8071), using the effects of the device |
| SteelSeries | Rival 3, 5, 100, 300, 310 and Sensei, Aerox 3, 5 and 9, Apex 5, 7, 9 and Pro, QcK Prism |
| HyperX | Pulsefire Haste, FPS Pro, Core, Surge and Mat, Alloy Origins and Origins Core, QuadCast S, DuoCast |
| Corsair | Lighting Node Pro and Core, Commander Pro, LS100, LT100, Obsidian 1000D |
| ASUS | Motherboards with Aura over USB, Aura connectors and the ROG Aura Terminal |
| Gigabyte | Motherboards with RGB Fusion 2 over USB, one colour for the whole board |
| ASRock | Motherboards with Polychrome over USB, one colour for each connector |
| NZXT | Hue 2, Kraken X3, Elite and Plus 2024, Smart Device V2, RGB and fan controllers |
| Keyboards with QMK and VIA | One colour for the board. What it showed before is put back afterwards |
| Any brand | Devices that follow the HID LampArray standard (Windows Dynamic Lighting) |

Only the G733, G502, Yeti Orb and QK61 were tried on real hardware. The other drivers are checked against the documented reports, not against the devices.

- The app leaves a device alone until you pick a light for it or for the desk. Then it sends colours only. It never stores them in the device and never speaks to fans or pumps.
- Close other lighting programs, since two of them would compete for the same lights.
- Memory, graphics cards and motherboards without a USB lighting controller are not supported. Their lights hang on the SMBus, which needs a kernel driver.
- MSI motherboards are left out on purpose, because wrong reports are known to have damaged some.

Webcams and controllers need physical testing as well. Run `cargo run --example check_hardware` for an inventory that changes nothing. It asks lighting devices what they have, reads monitor capabilities and does not open a camera for capture.

## Keyboard hardware

On the [QK61HE-AL Vector](https://qwertykey.eu/products/qk61-he-al-vector-hall-effect-rapid-trigger-rgb-snap-tap-magnetic-switches), open **Triggers** to read W and the key map. The sliders round to 0.1 mm. Choose **Normal**, **Single RT** or **Dual RT**, or one of the **Hairline** (0.8 / 0.2 mm), **Balanced** (1.5 / 0.5 mm) and **Stable** (2.2 / 0.8 mm) presets. **WASD**, **Whole keyboard** or **Choose keys** opens a picture of the keyboard; **Select all** and **Deselect** fill or clear the chosen keys. **Apply** gives all of these keys the same trigger settings, including any that differed, and **Reset** puts them back to Dual RT at 1.5 / 0.5 mm. Keys with a function of their own, set in Studio, are left alone. Some games forbid SOCD, so the app warns when you switch it on. It switches every SOCD rule off while Counter-Strike 2 runs and on again afterwards. Under **Control → Games** you choose that, or other triggers, for each game. While the page is open the keyboard reports how far each key is pressed: a key of the picture fills with its travel and lights up once Windows notices the press. **Change keys and Fn** writes the key map and the special keys into the keyboard, and reads every change back. Besides tap/hold, two depths and on/off, a key can be set to **Deepest wins** for a pair of keys. Changing the map, special keys, colours of single keys and calibration has not been tried on a real keyboard yet. Close Studio before using Perimate.

**SOCD**, on the Triggers page, opens the rule editor. Up to 20 rules pair any two keys of the keyboard, each with Last wins, Key 1 wins, Key 2 wins or Neutral, and an overall switch. Rules are stored in the keyboard. Check game rules before enabling SOCD. The page reads and writes each rule and confirms the change. The old A + D shortcut is a rule like any other.

**Lighting** offers all the firmware's effects (Wave, Breath, Neon, Stars, Radar, Static, Auto Ripple, Mode 15, Single, Laser, Cross, Speed, Fireworks, Ripple, Marquee, Music and Custom), any foreground and background colour, a rainbow, the six directions and the five firmware steps for brightness and speed. The effects list scrolls sideways with the mouse wheel. Manual changes turn off keyboard sync in Desk so that a saved desk color does not override them on restart. Re-enable it in **Desk → Lights**. The app sends changes directly to keyboard firmware and checks the response. No settings are sent just by opening the panels. The driver requires one matching USB interface and firmware layout QK61USQMJDLHEARGB. Trigger changes also require the tested 3.40 mm range and 0.01 mm hardware unit. Run `cargo run --example check_devices` for a read-only check.

**Performance** shows the installed firmware, sets the 1K, 2K, 4K or 8K polling rate, reads and applies the top and bottom deadband of every key (0 to 1 mm, reset to zero), resets all triggers, shows calibration, and controls the keyboard's Game Lock: the state of the Fn + Win switch and what it locks (Win, Shift + Tab, Alt + Tab, Alt + F4) plus 6-key rollover. Hardware macros and the controller (gamepad) output mode are not part of this app yet; the app has its own software macros under **Control → Macros**.

The app sets the lights of the G502 LIGHTSPEED and the Yeti Orb directly over HID++, without G HUB or Windows Dynamic Lighting: solid, breathing, rainbow or off, in any colour, across all zones. The chosen light is saved and set again when the app starts, when the device comes back, and when another program changes it. **Use the mouse’s own lights** hands the G502 back to its onboard profile. The QK61 stores its light in the keyboard, including the rainbow.

## What it does

- **Equalizer**: ten bands you drag, presets, your own presets, import and export of Equalizer APO
  and AutoEq text files. It runs inside the headset where the headset has an equalizer (G733,
  Cloud III S), or system-wide through [Equalizer APO](https://sourceforge.net/projects/equalizerapo/).
- **The right sound by itself**: when a headset is connected for the first time, the app looks up its
  measurement in AutoEq (needs internet) and uses that correction, unless you already chose a sound.
  It stays in the presets as "For your headset". If several people measured your headset, all of their
  equalizers are listed with their curves and you pick the one you like. The same list searches every
  headphone in AutoEq by name. There is no measurement yet for the Cloud II Core Wireless, Cloud III S
  Wireless and Cloud Alpha 2 Wireless.
- **Voice**: on the microphone, or on the headset if it is on. Live voice changer with noise removal. It works inside your microphone, through Equalizer
  APO, so games and chat programs hear it without changing anything in them.
- **Headset**: battery, sidetone, automatic power-off. Only what your headset really has is shown.
- **Lighting**: colour, effect, brightness and speed (G733 and similar Logitech headsets).
- **Profiles**, in the lower left corner: equalizer, lighting, sidetone and voice together, also in the tray menu. What you
  change is saved in the chosen profile at once. Click the chosen one again to change things without
  saving them in it.
- **Sound devices**: choose what you listen with and your microphone, in the window or in the tray
  menu. It is the same choice as in Windows' own sound settings.

Everything is saved at once in `%APPDATA%\Perimate\settings.json`, separately for each headset,
and sent again when the headset reconnects.

## Device picker

Select the device name at the upper left to browse peripherals. **Output** at the upper right
opens the Windows playback and microphone choices. Windows checks for changes every
two seconds while the app runs. Browsing leaves your default audio devices unchanged. If a
selected device disappears, the app returns to the headset view.

The picker lists USB mice and keyboards, active Windows speaker and microphone endpoints, and
the current headset. A **Receiver** label means that Windows sees the USB receiver. Its name
can differ from the paired device, and the peripheral may be asleep or switched off. Ambiguous
multi-device receivers may be skipped. **Audio only** means Windows exposes headset playback
but the headset engine has no hardware connection.

Unsupported mice have illustration previews.

Click an illustrated G733 G-key, supported G502 secondary button or keyboard key to edit
its shortcut. The keyboard opens the shortcut that key already has or suggests a new combination
for a free one. Win and Fn are reserved. Click the mic grille to open Tone or its base to
return to Level. A speaker cone opens presets and its knob returns to Volume.

### Battery icons

**Settings → Battery icons** has separate headset, mouse and keyboard switches. Bluetooth mice
and keyboards appear when Windows knows their battery. A keyboard with a cable has none. Choose **Numbers**
for a percentage, **Rings** for a device silhouette with a charge arc or **Bars** for a
horizontal gauge. The preview uses example values. Live icons appear when a device reports
a percentage and disappear when the reading becomes unavailable. Hover for the model and
reading, including an ≈ for estimates. Windows may put the icons in the tray overflow.

## Shortcuts

Open **Keyboard → Shortcuts** or **Settings → Keyboard shortcuts**. Pick one of the six places,
choose **Set trigger**, select a combination, then pick an action. For example, assign
**Ctrl + Alt + M** to **Mute microphone**. A dot marks each one that works. Choose
**Nothing** to free the keys again. **Anything else…** opens Control, where a key can do more.

Windows reserves each active trigger across all keyboards while the app runs, including
in the tray. The original combination is unavailable to other apps during that time.
Use Ctrl or Alt with a key, or a function key. F12 and plain F13 are reserved. If another
program owns a combination, choose a different one. The app registers only the chosen
combinations and leaves keyboard firmware unchanged.

The same action picker appears under **Mouse → Buttons** and **Headset → G keys**.
Choose volume, media controls, microphone or speaker mute, or **Custom keys**. To send
Ctrl + Shift + M to the foreground app, select **Ctrl**, **Shift**, **M**, then
**Save shortcut**. Release physical modifiers promptly so Windows can send the selected
combination. A custom output cannot also be a keyboard trigger. Windows may block
shortcuts sent to elevated applications. Each press sends one action.

## Logitech mouse and headset buttons

Select your G502 in the device picker. A mouse that sleeps keeps its last reading and is read
again once you move it. The Mouse page reads
the current sensitivity, supported DPI steps, polling rates and battery. A percentage
marked ≈ is estimated from battery voltage. Adjust the slider or use + and − for one
step at a time. **Apply** requests live changes and reads the settings back. The app
does not edit onboard flash or switch profiles. Changing profiles or using the mouse's
DPI buttons may override the live settings. A firmware refusal is reported in the app.

Choose **Mouse → Buttons** or **Headset → G keys** on a connected G733.
Choose a button or select **Identify button** and press it, then choose its action.
The app remembers shortcuts and listens while running in the tray. G733 G1 starts
with **Mute microphone**. It follows the Windows default recording device, even when
that device is a standalone microphone. This affects every app listening to that input.
An app using a different microphone can still transmit. Use **Mute headset mic** to target
only the headset. Choose **Nothing** on both G keys to release the headset controls.
Mouse shortcuts are additional actions. Original firmware actions still run. Primary
clicks are excluded. Avoid running two tools that manage the same buttons.

For Discord-only mute, assign **Discord mute** and set up a [desktop Toggle Mute
keybind](https://support.discord.com/hc/en-us/articles/217083547-How-do-I-add-different-Keybinds).
Press the assigned button while Discord is recording the binding, then leave Keybinds.
The app sends F13. It cannot read Discord's mute state. The Windows mute action needs no
Discord setup and does not change Discord's own icon.

The connected G502 LIGHTSPEED reported the classic DPI and rate features. The extended
protocol for G502 X hardware still needs a physical test. For a read-only check, run
`cargo run --example logitech_info`. The optional `-- --test-g733-key` argument temporarily
subscribes to headset notifications, prints the first key and releases the subscription.
It does not perform the mapped action.

## Speakers and standalone microphones

Select a speaker or microphone to change its Windows volume or mute state. **Make Windows
default** changes the selected playback or recording device for all roles, including calls.
The meter uses the Windows peak reading. Microphone activity may only appear while another
program is using that input. This view does not start recording.

Choose **Equalizer** for speakers or **Tone** for microphones. **Shared** follows the original
system-wide settings. **Off** bypasses this app's processing on that device. **Custom** saves
edits for that Windows endpoint. Choose **Voice changer** on a standalone mic for Normal,
Deep, Chipmunk, Robot, Radio, Megaphone, Echo or Cave. This switches the mic to Custom
and starts with the character's default pitch. Microphones also support pitch
in semitones and noise reduction. Custom microphone effects resume on app launch and stop
on normal quit. The speaker curve stays in the Equalizer APO configuration.
If needed, choose **Sound setup** and confirm the named device before enabling effects.

**Find presets** offers original starting points. Try Dialogue for speech or Clear calls for
a noisy room. These are listening preferences, not measured corrections. Export a custom
preset as JSON and import it on another device of the same type. Presets omit device IDs,
volume, mute and Windows routing. Importing replaces the device's custom settings.

Speaker presets also accept supported Equalizer APO text filters. The importer keeps up to
ten bands, recalculates headroom and ignores plug-ins and includes. Choose **Custom** or
a preset to drag the ten points. Adjustments layer over the underlying curve. Double-click
a band to clear its adjustment, or use **Reset** for flat EQ. Look for an exact speaker match on [Spinorama](https://www.spinorama.org/)
or explore [Sound of the Future](https://sotf.spinorama.org/). For the Yeti Orb, the
[BLUE VO!CE guide](https://www.logitechg.com/en-us/software/guides/blue-voice) explains
how to browse presets inside G HUB. G HUB presets cannot be imported directly here.

### Default sound

While no headset is on, the first entry of the device list is **Default sound**: whatever
Windows plays through and listens to. It has the equalizer, the voice changer and the volume, and the device
is not listed a second time. Other outputs keep a page of their own. Settings that the default
output had there before moved into the equalizer.

### Listening presets for speakers

Try **Balanced** for everyday use, **Music** for warmth, **Dialogue** for voices or
**Late night** for softer bass and highs. **Gaming** retains impact and reduces low-mid
congestion. **Footsteps** attenuates rumble and emphasizes details around 2 kHz. Compare
them with **Off** in a familiar scene. Choosing another preset replaces band adjustments.

These are original listening curves. The bass choices reflect [Creative's specifications](https://support.creative.com/kb/ShowArticle.aspx?c=&sid=200327)
and [TechBros' single-unit measurements](https://techbros.co.kr/creative-pebble-v3/).
The cue emphasis follows [SteelSeries' gaming EQ guidance](https://steelseries.com/blog/best-eq-settings-for-gaming).
Results depend on speaker placement and the game's mix.

### Find My Voice

Select **Yeti Orb → Tone → Find My Voice**. Stop monitoring and disable existing effects first
for an untreated baseline. Recording starts only when you choose **Start recording**. Stay
quiet for five seconds and then read the prompt for eight seconds. The app estimates background
noise, speech level and broad frequency balance. The suggested output gain is software gain,
separate from Windows input volume. These are starting points for listening.

Compare **Play original** and **Play preview** through the Windows default output. The preview
uses the captured signal, local EQ and the voice plug-in's processing code. Previously active
effects and the Windows audio path can make it sound different from the final result.
Applying replaces the selected mic's custom effects and resets pitch to natural. The recording
is held only in memory. Closing the panel discards it. No audio is uploaded or written to disk.

## Sound setup

Two features cannot work in Windows without a helper, Equalizer APO: the system-wide equalizer and the
voice changer. The setup opens once by itself, and later under Settings, Sound setup. You choose what
you listen with, your microphone and what to add. The Windows x64 build includes the official Equalizer APO
1.4.2 installer. Choose **Install Equalizer APO** to install offline after Windows asks for permission.
The app verifies the embedded file against a pinned SHA-256 digest before running it. It reuses existing
installations. Choose **Not now** to skip setup or reopen it through **Settings → Sound setup**. The voice changer is
the app's own add-on for Equalizer APO. It is inside `Perimate.exe` and is put into Equalizer APO's
`VSTPlugins` folder.

It then switches Equalizer APO on for the output and the microphone you chose. This is written the way Equalizer APO's
own Device Selector does it, with its backup, so that window and its uninstaller keep working. If the
device no longer opens afterwards, the change is taken back. When you switch to another output or
microphone, the equalizer and voice pages offer to switch it on there too. Windows' sound stops for a
moment each time.

Versions before 1.2 used the virtual microphone VB-CABLE. It is no longer needed. If you chose
"CABLE Output" as the microphone in a chat program, choose your real one there again.

The G733 does not need Equalizer APO for its equalizer, lighting, sidetone and battery.

## Headsets

| Headset | Battery | Sidetone | Power-off | Equalizer in headset | Lighting |
|---|---|---|---|---|---|
| Logitech G733 | yes | 0 to 100 | if its firmware has it | yes | yes |
| Other Logitech G headsets with HID++ 2.0 (G633, G635, G933, G935 …) | what the headset reports | | | | |
| HyperX Cloud II Wireless, Cloud II Core Wireless, Stinger 2 Wireless, Cloud Flight S | yes | on/off | yes | | |
| HyperX Cloud III Wireless | yes | on/off | yes | | |
| HyperX Cloud III S Wireless | yes | on/off | yes | yes | |
| HyperX Cloud Alpha Wireless | yes | 0 to 100 | yes | | |
| HyperX Cloud Alpha 2 Wireless | yes | 0 to 100 | | | |
| HyperX Cloud Flight | yes | | | | |
| HyperX Cloud III (USB), Cloud Alpha S | | on/off | | | |
| Other HyperX headsets | shown by name; system-wide equalizer and voice changer work | | | | |

The commands are tested against the documented bytes, not yet against real headsets.

Control needs the USB receiver or cable. Over Bluetooth or a 3.5 mm plug there is only sound.
Close G HUB or NGENUITY while using this app, or both will change the same settings.

## Building

Needs [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo test
cargo build --release
```

For a read-only list of the additional devices, run `cargo run --example list_devices`.
Use `cargo run --example check_stage -- --live` to exercise the picker with real Windows names
and simulated removal. This opens a temporary test window without the headset engine.

The tests verify the embedded Equalizer APO installer offline. To package a release with its matching
source and license, run `./package.ps1` from this folder. See [credits](THIRD_PARTY.md).

The program is then `target\release\Perimate.exe`. Its version, shown in Settings and in the
file's properties, is the one in `Cargo.toml`: raise it for every release.

For development: `OPENPERIPHERALS_DIR` uses another settings folder (and leaves autostart and Equalizer
APO alone; it writes to an `apo` folder there instead), and in
debug builds `OPENPERIPHERALS_DEMO=g733` or `hyperx` shows a pretend headset. Then
setup and device choices are only played, not done.

| File | Holds |
|---|---|
| `ui/app.slint`, `ui/widgets.slint` | the window |
| `src/app.rs` | connects window, tray, headset, voice and settings |
| `src/stage.rs` | the moving curve, light and voice wave |
| `src/engine.rs` | finds the headset and sends settings to it |
| `src/hid/` | the Logitech and HyperX protocols |
| `src/eq.rs`, `apo.rs`, `autoeq.rs` | equalizer maths, Equalizer APO, matching a headset in AutoEq |
| `src/setup.rs` | installs Equalizer APO and the voice changer |
| `src/apo_device.rs` | switches Equalizer APO on for an output or a microphone |
| `src/sound.rs` | Windows' sound devices |
| `addon/` | the voice changer, an add-on that Equalizer APO loads; `build.rs` builds it into the program |
| `src/voice.rs`, `resample.rs` | hearing yourself, the test sound |
| `src/model.rs`, `store.rs` | settings and saving |
| `src/win.rs`, `tray.rs` | autostart, single copy, title bar, tray icon |

Not affiliated with Logitech or HyperX. Credits are in [THIRD_PARTY.md](THIRD_PARTY.md).
