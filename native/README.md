# OpenHeadset for Windows

Control for Logitech and HyperX headsets, written in Rust. One program file, no browser inside, and
no G HUB or NGENUITY needed.

Start `OpenHeadset.exe`. Closing the window keeps it running next to the clock; quit it from that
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

Everything is saved at once in `%APPDATA%\OpenHeadset\settings.json`, separately for each headset,
and sent again when the headset reconnects.

## Sound setup

Two features cannot work in Windows without a helper, Equalizer APO: the system-wide equalizer and the
voice changer. The setup opens once by itself, and later under Settings, Sound setup. You choose what
you listen with, your microphone and what to add. The app downloads the official file, accepts only the
exact file it knows (SHA-256), and installs it after one Windows permission prompt. The voice changer is
the app's own add-on for Equalizer APO. It is inside `OpenHeadset.exe` and is put into Equalizer APO's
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

`cargo test -- --ignored official` also checks that the download is still the expected file.

The program is then `target\release\openheadset-app.exe`. Its version, shown in Settings and in the
file's properties, is the one in `Cargo.toml`: raise it for every release.

For development: `OPENHEADSET_DIR` uses another settings folder (and leaves autostart and Equalizer
APO alone; it writes to an `apo` folder there instead), and in
debug builds `OPENHEADSET_DEMO=g733` or `hyperx` shows a pretend headset. Then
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
