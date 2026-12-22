# OpenPeripherals for Windows

Manage headsets, speakers, microphones and supported mice from one Windows app.
The native interface uses Rust and Slint and runs without G HUB or NGENUITY.

Start `OpenPeripherals.exe`. Closing the window keeps it running next to the clock; quit it from that
icon's menu or from Settings. It starts with Windows, in the background, unless you switch that off
in Settings.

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
- **Voice**: live voice changer with noise removal. It works inside your microphone, through Equalizer
  APO, so games and chat programs hear it without changing anything in them.
- **Headset**: battery, sidetone, automatic power-off. Only what your headset really has is shown.
- **Lighting**: colour, effect, brightness and speed (G733 and similar Logitech headsets).
- **Profiles**: equalizer, lighting, sidetone and voice together, also in the tray menu. What you
  change is saved in the chosen profile at once. Click the chosen one again to change things without
  saving them in it.
- **Sound devices**: choose what you listen with and your microphone, in the window or in the tray
  menu. It is the same choice as in Windows' own sound settings.

Everything is saved at once in `%APPDATA%\OpenPeripherals\settings.json`, separately for each headset,
and sent again when the headset reconnects.

## Device picker

Select the device name beside Settings to browse peripherals. Windows checks for changes every
two seconds while the app runs. Browsing leaves your default audio devices unchanged. If a
selected device disappears, the app returns to the headset view.

The picker lists USB mice and keyboards, active Windows speaker and microphone endpoints, and
the current headset. A **Receiver** label means that Windows sees the USB receiver. Its name
can differ from the paired device, and the peripheral may be asleep or switched off. Ambiguous
multi-device receivers may be skipped. **Audio only** means Windows exposes headset playback
but the headset engine has no hardware connection.

Keyboards and other unsupported mice have illustration previews.

## Logitech mouse and headset buttons

Select your G502 in the device picker. The mouse must be awake. The Mouse page reads
the current sensitivity, supported DPI steps, polling rates and battery. A percentage
marked ≈ is estimated from battery voltage. Adjust the slider or use + and − for one
step at a time. **Apply** requests live changes and reads the settings back. The app
does not edit onboard flash or switch profiles. Changing profiles or using the mouse's
DPI buttons may override the live settings. A firmware refusal is reported in the app.

Choose **Mouse → Buttons** or **Headset → Button mapping** on a connected G733.
Choose a button or select **Identify button** and press it, then choose its action.
The app remembers shortcuts and listens while running in the tray. G733 G1 starts
with **Mute active mic**. It follows the Windows default recording device, even when
that device is a standalone microphone. This affects every app listening to that input.
An app using a different microphone can still transmit. Use **Mute G733 mic** to target
only the headset. Choose **No shortcut** on both G keys to release the headset controls.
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

Choose **Equalizer** for speakers or **Voice** for microphones. **Shared** follows the original
system-wide settings. **Off** bypasses this app's processing on that device. **Custom** saves
separate bass, mids and treble for that Windows endpoint. Microphones also support pitch
in semitones and noise reduction. Custom microphone effects resume on app launch and stop
on normal quit. The speaker curve stays in the Equalizer APO configuration.
If needed, choose **Sound setup** and confirm the named device before enabling effects.

**Find presets** offers original starting points. Try Dialogue for speech or Clear calls for
a noisy room. These are listening preferences, not measured corrections. Export a custom
preset as JSON and import it on another device of the same type. Presets omit device IDs,
volume, mute and Windows routing. Importing replaces the device's custom settings.

Speaker presets also accept supported Equalizer APO text filters. The importer keeps up to
ten bands, recalculates headroom and ignores plug-ins and includes. Reset to return to the
three tone sliders. Look for an exact speaker match on [Spinorama](https://www.spinorama.org/)
or explore [Sound of the Future](https://sotf.spinorama.org/). For the Yeti Orb, the
[BLUE VO!CE guide](https://www.logitechg.com/en-us/software/guides/blue-voice) explains
how to browse presets inside G HUB. G HUB presets cannot be imported directly here.

### Pebble V3 measured EQ

Select **Pebble V3 → Equalizer → Measured EQ**. The nine parametric cuts come from
[a June 2021 community measurement](https://gall.dcinside.com/mgallery/board/view/?id=speakers&no=181872).
They target the speaker model, not your room. The built-in curve preserves the 17 dB cut at
11,397 Hz. Other imports and sliders keep their usual limits. Applying replaces this endpoint's
custom EQ. Choose **Off** to compare without it or **Reset** to return to flat tone controls.

### Find My Voice

Select **Yeti Orb → Voice → Find My Voice**. Stop monitoring and disable existing effects first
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
you listen with, your microphone and what to add. The app downloads the official file, accepts only the
exact file it knows (SHA-256), and installs it after one Windows permission prompt. The voice changer is
the app's own add-on for Equalizer APO. It is inside `OpenPeripherals.exe` and is put into Equalizer APO's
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

`cargo test -- --ignored official` also checks that the download is still the expected file.

The program is then `target\release\OpenPeripherals.exe`. Its version, shown in Settings and in the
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
