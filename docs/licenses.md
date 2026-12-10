# Licenses

Retro Music Lab itself is licensed under the Apache License 2.0 with the
Commons Clause (the text is `LICENSE` in the source tree; Licensor: Carlos
Bravo). In short: you may use it for any purpose, commercial work
included, read and change the source, and share it or your changed version
free of charge; you may not sell it, as it is or modified, nor a product or
service whose value comes mainly from it. The music you make with it is
yours. The licence does not cover the name and the icon. The combination is
not an OSI open-source licence and has no SPDX identifier, so `Cargo.toml`
says `LicenseRef-Apache-2.0-with-Commons-Clause` and the snap
`proprietary`. Versions up to 0.2.0 were labelled MIT.

The third-party parts below keep their own licenses. The
Rust crates it links are listed in `Cargo.lock`; their licenses are the ones
each crate declares on crates.io.

One crate is built from a patched copy in the source tree:
`vendor/rustysynth` is RustySynth 1.3.8 (the SoundFont synthesizer, MIT,
Copyright (c) Nobuaki Tanaka; the licence text is
`vendor/rustysynth/LICENSE.txt`), with per-channel send buses and level
meters added to `src/synthesizer.rs` (the parts marked "Retro Music Lab
patch"), so the song's one reverb and chorus get each General MIDI track's
send. `[patch.crates-io]` in the workspace `Cargo.toml` points at it.

## Audio encoders

File > Export > Audio and Stems (and `--render`) write FLAC, MP3 and Ogg
Vorbis through these crates, all statically linked:

- **FLAC: `flacenc`** 0.5 (pure Rust, Apache-2.0, Copyright Google LLC and
  the flacenc-rs developers), in every build including Android.
- **MP3: `mp3lame-encoder`** 0.3 and **`mp3lame-sys`** 0.2 (LGPL-3.0, by
  Douman), which compile the LAME sources they carry (`lame-4.0`,
  LGPL-2.0-or-later, Copyright the LAME project's authors). LGPL is
  allowed here for an encoder library only. Its terms are met as the app
  is: the complete source of Retro Music Lab and of the LAME copy it links
  (in the crate, pinned by `Cargo.lock`) is public, so anyone can rebuild
  the program with a changed LAME. The licence text is `COPYING` in the
  `mp3lame-sys` crate. Not in the Android build.
- **Ogg Vorbis: `vorbis_rs`** 0.5 with **`aotuv_lancer_vorbis_sys`** 0.1 and
  **`ogg_next_sys`** 0.1 (BSD-3-Clause, the vorbis-rs authors), which
  compile the sources they carry: libogg and libvorbis (BSD-3-Clause,
  Copyright Xiph.Org Foundation) with the aoTuV and Lancer patches
  (BSD-3-Clause, Copyright Aoyumi). Not in the Android build.

The export tests decode the files back with `claxon` (Apache-2.0),
`lewton` (MIT or Apache-2.0) and `nanomp3` (MIT or Apache-2.0); they are
dev-dependencies and not part of the program.

The snap (`snap/snapcraft.yaml`) also bundles third-party data from Ubuntu
24.04 packages. Each package's full Debian copyright file ships inside the
snap at `$SNAP/usr/share/doc/<package>/copyright`, and this file at
`$SNAP/usr/share/doc/retromusiclab/licenses.md`. The source tree bundles no
fonts and no SoundFont; `scripts/get-soundfont.sh` downloads one into
`assets/` (git-ignored) for development.

## FluidR3 GM SoundFont (`fluid-soundfont-gm`)

File: `$SNAP/usr/share/sounds/sf2/FluidR3_GM.sf2`. Used for every General
MIDI track when no other SoundFont is set (`$RML_SF2` overrides it).

    Copyright (c) 2000-2002, 2008 Frank Wen
    Copyright (c) 2008 Toby Smithe

    "I hereby release Fluid under the MIT license, as described in COPYING."

    Permission is hereby granted, free of charge, to any person
    obtaining a copy of this software and associated documentation
    files (the "Software"), to deal in the Software without
    restriction, including without limitation the rights to use,
    copy, modify, merge, publish, distribute, sublicense, and/or sell
    copies of the Software, and to permit persons to whom the
    Software is furnished to do so, subject to the following
    conditions:

    The above copyright notice and this permission notice shall be
    included in all copies or substantial portions of the Software.

    THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
    EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES
    OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
    NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT
    HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
    WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
    FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
    OTHER DEALINGS IN THE SOFTWARE.

Fluid was built in part from public-domain samples; the contributor list is
in the package's copyright file.

## Fonts

The UI font is looked up by `app/src/theme.rs`, under `$SNAP` first when
packaged.

- **Ubuntu font family** (`fonts-ubuntu`, `Ubuntu-R.ttf`): Copyright
  2010-2022 Canonical Ltd, Ubuntu Font Licence 1.0. The licence allows
  bundling and redistribution with software; its full text is in
  `$SNAP/usr/share/doc/fonts-ubuntu/copyright`.
- **DejaVu Sans and DejaVu Sans Mono** (`fonts-dejavu-core`): the Bitstream
  Vera Fonts license (Copyright 2003 Bitstream, Inc.) for the Vera glyphs;
  DejaVu's changes are in the public domain. Full text in
  `$SNAP/usr/share/doc/fonts-dejavu-core/copyright`.

## Shared libraries

`libsdl2-2.0-0` (zlib license) and `libasound2t64` (LGPL-2.1+) are staged
as unmodified Ubuntu packages and dynamically linked; their copyright files
ship next to the others. GTK, Mesa, PulseAudio and the rest of the desktop
stack come from the `gnome-46-2404` content snap through the `gnome`
extension, not from this snap.

The app icon (`snap/gui/retro-music-lab.png`) is original artwork for this
project: a generic chip outline with piano-roll notes, no third-party marks.
