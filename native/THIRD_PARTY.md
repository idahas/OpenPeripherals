# Credits

OpenPeripherals itself is under the [GNU General Public License, version 3](../LICENSE). The work
listed here keeps its own licence.

## Headset protocols

The commands for these headsets follow the work of these projects, all under the MIT licence below:

- [g733-control](https://github.com/felipearomani/g733-control), Copyright (c) 2026 Felipe Romani (G733)
- [oma-logitech](https://github.com/TheOlympusCloud/oma-logitech), Copyright (c) 2026 saurasanchezpablo (G733 equalizer and lighting)
- [HyperHeadset](https://github.com/LennardKittner/HyperHeadset), Copyright (c) 2023 Lennard Kittner (HyperX)
- [HyperX-Cloud-2-Battery-Monitor](https://github.com/auto94/HyperX-Cloud-2-Battery-Monitor), Copyright (c) 2023 auto94 (Cloud II)

The byte layouts of a few models (Cloud III wired, Cloud Alpha S, Cloud Alpha 2) were learned from
the documentation in [HeadsetControl](https://github.com/Sapd/HeadsetControl). None of its code is used.

## Lighting protocols

The reports for Razer, SteelSeries, HyperX, Corsair, ASUS, Gigabyte, ASRock, NZXT and Logitech lights
in `src/hardware/rgb` follow [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) by Adam Honse and
contributors, GNU General Public License, version 2 or later. The list of Razer models comes from there
too, and goes back to [OpenRazer](https://github.com/openrazer/openrazer), GPL version 2 or later.

The parts for Gigabyte boards, HID LampArray and VIA keyboards were written for this app, from the
documented bytes, the [HID usage tables](https://usb.org/document-library/hid-usage-tables-15) and the
protocol of [QMK](https://github.com/qmk/qmk_firmware).

## Measurements

The app downloads corrections from [AutoEq](https://github.com/jaakkopasanen/AutoEq) by Jaakko
Pasanen, MIT licence. The equalizer options name who measured your headset.

## Programs it can install

[Equalizer APO 1.4.2](https://sourceforge.net/projects/equalizerapo/files/1.4.2/) by Jonas Thedering
is a separate program. OpenPeripherals embeds the unmodified Windows x64 installer for optional offline
installation. The [license](vendor/EqualizerAPO/License.txt) and [matching source archive](vendor/EqualizerAPO/EqualizerAPO-src-1.4.2.zip)
are included with the distribution. The device activation logic was written independently.

The voice changer is a separate OpenPeripherals add-on. It is written without any VST development kit.
VST is a trademark of Steinberg Media Technologies GmbH.

## Libraries

- [Slint](https://slint.dev), used under the GNU General Public License, version 3. Made with Slint.
- [nnnoiseless](https://github.com/jneem/nnnoiseless) and RNNoise, BSD licence, in full below
- [cpal](https://github.com/RustAudio/cpal), Apache licence 2.0
- hidapi, rfd, winreg, MIT; tray-icon, ureq, serde, windows, MIT or Apache 2.0

Every other library and its version is listed in `Cargo.lock`.

## MIT licence

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial
portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES
OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## nnnoiseless and RNNoise

Copyright (c) 2020, Joe Neeman
Copyright (c) 2017, Mozilla
Copyright (c) 2007-2017, Jean-Marc Valin
Copyright (c) 2005-2017, Xiph.Org Foundation
Copyright (c) 2003-2004, Mark Borgerding

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

- Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

- Neither the name of the Xiph.Org Foundation nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
