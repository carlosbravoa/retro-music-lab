# Retro Music Lab

A retro music maker for Linux and Android tablets. Jam on the PC keyboard, a
MIDI controller or on-screen pads, let the app snap your timing and keep you
in key, arrange with real emulated chips (NES 2A03 with its DPCM channel,
Game Boy, C64 SID, Atari POKEY) mixed with General MIDI SoundFont
instruments and your own WAV samples, and let a coding agent co-edit the
open song over MCP.

![Retro Music Lab with the NES demo](docs/img/main.png)

Songs are plain text (`.score` v2, see `docs/score-format-v2.md`) and export
to MIDI, audio (FLAC, MP3, OGG Vorbis or WAV, with tags, and one file per
track as stems) and, for NES songs, NSF. **The manual, with every feature in
the order you meet it, is [docs/manual.md](docs/manual.md).** Scope and
milestones: `SCOPE.md`.

## Install

From the Snap Store (Linux, amd64). The snap carries the FluidR3 GM
SoundFont and its fonts, so nothing else is needed:

```sh
sudo snap install retro-music-lab          # add --edge while it is only on the edge channel
retro-music-lab                            # or "Retro Music Lab" in the applications menu
```

Installed this way the command is `retro-music-lab`; use it in place of
`retromusiclab` in the examples below.

### MIDI keyboards and synths

Sound, the file dialogs and your home folder work at once. MIDI devices
need one connection, made once, because the store does not grant it
automatically:

```sh
sudo snap connect retro-music-lab:alsa
```

It covers both directions: **MIDI in** (a USB keyboard or pad controller
you play) and **MIDI out** (a hardware synth or sound module the app
plays). Without it the app runs and sounds normally but lists no MIDI
ports. Then restart the app and pick the ports in the Setup tab:

- **Input**: your keyboard, or `all inputs`. It plays the selected track.
- **Output**: `Speakers`, a MIDI device, or both.

To check the connection: `snap connections retro-music-lab | grep alsa`
shows `:alsa` in the Slot column once it is made.

For songs on a USB drive (under `/media` or `/run/media`), also:

```sh
sudo snap connect retro-music-lab:removable-media
```

Inside the snap, settings and autosaves live under
`~/snap/retro-music-lab/current/.config/retromusiclab/`. Building the snap
yourself: `docs/packaging.md` (licenses: `docs/licenses.md`).

From source, with the SDL2 and OpenGL development libraries and a GM
SoundFont (`$RML_SF2`, `assets/*.sf2` via `scripts/get-soundfont.sh`,
or `/usr/share/sounds/sf2/`):

```sh
cargo build --release
cargo install --path app --locked     # puts retromusiclab in ~/.cargo/bin
```

The Android port lives next to this repo in `../chipsmith-android` (Gradle,
vendored SDL2, `cargo ndk`) and links this `app` crate; its README has the
build and the touch gestures.

## Run

```sh
retromusiclab                          # the start page (or the unsaved work of last time, restored)
retromusiclab song.score --play        # or song.mid
retromusiclab --demo nes               # a demo per chip: nes gameboy c64 atari gm
retromusiclab song.score --check       # validate (headless; exit 1 on errors; --all lists every out-of-key note)
retromusiclab song.score --render out.flac  # headless audio: .wav .flac .mp3 .ogg (--normalize: peak at -1 dBFS)
retromusiclab song.score --stems stems/ --format flac  # one file per track, lined up at zero
retromusiclab song.score --export-midi out.mid  # headless MIDI file (or --save out.mid)
retromusiclab song.score --nsf out.nsf # the NES tracks as an NSF
retromusiclab --midi-out DOREMiDi      # every track and the keys to a hardware synth (this run)
```

Where sound goes is an app setting: the Setup tab's Output picks the
speakers or a MIDI device (every track on its own channel, arpeggios,
volume and pan lanes included, noise drums on channel 10), or both, lined
up by delaying the device one audio buffer. The roll's Vol and Pan lanes
automate a track's volume and pan. One reverb (room, hall or plate) and
one chorus are shared by every track, chips and SoundFont alike, each
track sending as much as its `reverb=` and `chorus=` say; View > Mixer
shows every track's meter, fader, pan and sends side by side with the
song's master level, its limiter and a clip light, and audio exports can be
normalised to -1 dBFS.

Keys are a tonic and a scale: major, the three minors, the church modes,
the pentatonics, the blues or chromatic, picked from the transport (the
key at the playhead, with the scale's notes written out). A section can
have a key of its own (`key="Bb major"` on its SECTION line; Sections >
Key…), and Snap key, the scale shading, the pads, chord mode, note names,
the checker and the MIDI export's key signature follow it. `minor` accepts
the raised sixth and seventh. `--check --all` lists every out-of-key note,
grouped per track and section.

Sections can play in any order without copying notes: Play again on a
section and the Order row (a `## PLAY Intro Verse Chorus Verse Chorus+2`
line in the file) send a chorus round again, a tone up, twice, while the
roll shows the later passes as ghosts that edit the written notes; Unroll
writes the played song out.

Bars can change their time signature: right-click (long-press) a bar
number for a time signature change from there (a `## TIME 9 6/8` line in
the file), the Song tab lists the changes and puts a pickup (a short
upbeat bar 1) in front; the roll, the grid, the metronome (6/8 clicks its
eighths, the fourth lighter), the count-in, Assist's drum patterns and the
MIDI export follow each bar's signature.

Closing never asks to save: unsaved work is autosaved to a side file (never
over your song) and the next start opens it again; Save keeps it, File >
Revert to saved drops it.

F1 in the app lists every shortcut; Help > Tutorials has eight short guided
tours in three groups (Start here, Write and arrange, Sound and mix),
including Build a jam loop, where dashed guide notes in the roll show what
to click in, then you play leads over your loop. For coding agents: `skills/retromusiclab-score/` (a Claude Code skill)
and `docs/mcp-tools.md`.

## Develop

`cargo test`; `scripts/ci.sh` runs what CI runs. Layout, frame timing and
the rest: [docs/manual.md#for-developers](docs/manual.md#for-developers).

## License

Apache License 2.0 with the Commons Clause: see [LICENSE](LICENSE).
Copyright 2026 Carlos Bravo.

- You may use Retro Music Lab for any purpose, including commercial work,
  and the music you make with it is yours.
- You may read and change the source and share it, or your changed
  version, free of charge.
- You may not sell it, as it is or modified, nor a product or service
  whose value comes mainly from it.

The name and the icon are not covered by the license. Third-party parts
(the SoundFont, the fonts, the audio encoders, the Rust crates) keep their
own licenses: [docs/licenses.md](docs/licenses.md).
