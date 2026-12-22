# OpenPeripherals native app: design

Approved in conversation on 2026-12-18. The look is "Stage" from `docs/ui-options.html`.

## Intent

One native Rust program for Windows that keeps a headset set up without being opened first: it starts with Windows, stays in the tray, saves everything, and has a modern animated interface. It is for Logitech (the G733 first) and HyperX headsets.

## Goals

- Pages: Equalizer, Find EQ, Voice, Lighting, Headset (bottom dock); Console and Settings (top bar).
- Closing the window hides it to the tray. Tray menu: Open, Equalizer on/off, profiles, battery, Quit.
- "Start with Windows" switch, on by default, starting silently in the tray.
- Settings save automatically. Each headset keeps its own. Saved values are sent again when a headset reconnects.
- Profiles hold EQ, lighting, sidetone and voice; they can be saved, updated, deleted, exported and imported.
- EQ output is "In headset" where supported, or "System-wide" through Equalizer APO.
- Only controls the connected headset has are shown. No lighting page for HyperX.
- Animated: the headset moves between pages, the curve springs between presets and becomes a voice wave, and the window is lit by the lighting colour. A reduced-motion switch turns motion off.

## Non-goals

- No changes to the Electron files.
- No installer, auto-update, or virtual audio driver. The voice changer needs a virtual cable for other apps to hear it.

## Anti-goals

- Overwriting a headset's settings the first time it is seen. Values are read from the headset where possible; nothing is sent until the user changes something or has saved values.
- Wearing out headset memory. The G733 stores EQ in EEPROM, so EQ is sent 600 ms after the last change and only if it differs.
- Claiming something worked when it did not. Errors are shown in plain words.

## Approaches considered

1. **Rust with Slint (chosen).** Native drawing, no browser, single exe.
2. Rust with Tauri. Reuses the existing page, but still displays a web page, which is not "native".
3. Rust with egui. Native, but a rougher look and more work for this kind of animation.

## Headset support

| Headset | USB IDs | Controls |
|---|---|---|
| Logitech G733 | 046d: 0ab5, 0afe, 0b1f | battery, sidetone 0-100, 10-band EQ, lighting, auto power-off if firmware has it |
| Other Logitech HID++ headsets | 046d, usage page ff43, with feature 8300 or 8310 | whatever features answer |
| Cloud II Wireless | 0951: 1718, 0b92 | battery, sidetone on/off, auto-off |
| Cloud Flight S | 0951: 16ea, 16eb | same commands as Cloud II Wireless |
| Cloud II Wireless (HP) / Stinger 2 Wireless | 03f0: 1718, 018b, 0d93, 0696 | battery, sidetone on/off, auto-off |
| Cloud II Core Wireless | 03f0: 069f, 0995 | battery, sidetone on/off, auto-off |
| Cloud III Wireless | 03f0: 05b7, 0c9d | battery, sidetone on/off, auto-off |
| Cloud III S Wireless | 03f0: 06be, 02cc | battery, sidetone on/off, auto-off, 10-band EQ |
| Cloud Alpha Wireless | 03f0: 1743, 1765, 098d | battery, sidetone level, auto-off |
| Cloud Alpha 2 Wireless | 03f0: 08be | battery, sidetone level |
| Cloud Alpha S | 0951: 16ed | sidetone on/off |
| Cloud III (wired USB) | 03f0: 089d, 03cc | sidetone on/off |
| Cloud Flight | 0951: 16c4, 1723, 1749; 03f0: 0e90 | battery |

Commands come from g733-control, oma-logitech and HyperHeadset (all MIT, credited). HeadsetControl (GPL-3.0) is used only as a reference for protocol facts; none of its code is copied.

## Left to the builder

File layout, crate choices, exact spacing, and wording.
