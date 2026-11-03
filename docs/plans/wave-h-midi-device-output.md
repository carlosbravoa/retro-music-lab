# Wave H: a MIDI device as the sound output, and a Setup tab

Written 2026-11-03. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy`, never adb, no sudo, no git push, decide
instead of asking, commit per logical step with the trailers in that file,
append `## Report` here when done). Previous waves for the habits:
`wave-f-sound-picker.md`, `wave-g-dock-tabs.md`.

**Extra rule for this wave: never open a real MIDI port.** This PC has a
DoReMidi USB cable (`DOREMiDi-FFA4 MIDI 1`) wired to a hardware synth;
opening it from a test or a screenshot run would make noise there. Tests
drive the engine through the `rtrb` ring the port would read (see
`Command::SetMidiOut`); never pass `--midi-out`, never call
`midi::MidiOut::open` outside the app's own UI path.

## Why

Carlos tested MIDI out: he chose the cable in Song tab > Output and played
keys, and nothing reached the synth, because today only tracks whose sound
is `midi=out` (and GM tracks with the "Play General MIDI tracks on the MIDI
output" box) go to the port; a chip track never does, and nothing says so.
His words: *"It is odd to think to have one track sent and others don't. Or
writing sounds local while playing sounds on the device... If the device is
connected and I selected to use it for output, then that should be enough."*
And: *"it feels odd that the MIDI out is there [in the Song tab], if it
should be a wide app setting."*

## What to build

### 1. One app-wide sound output

A setting `output` with three values: **Speakers** (default), **MIDI
device** (a chosen port), **Both**. With a MIDI device as the output,
*everything* goes to it: every track during playback, the live keys, pads
and MIDI-in echo, the metronome if it is a note (if it is a sample,
skip it on the device). Speakers-only behaviour is exactly today's.

- Engine (`crates/engine/src/sequencer.rs`, `playable.rs`): replace
  `gm_to_midi: bool` / `Command::SetGmToMidi` with an `Output` enum
  (`Local`, `Midi`, `Both`) and `Command::SetOutput`. Every `Route` gets a
  MIDI channel and program, not just `Gm`/`Midi` routes, so `Inst` and
  `Chip` routes can be mirrored to the port. In `Midi` mode the local
  synths are not triggered (chips, rack, SoundFont stay silent); in `Both`
  they play as well. Audio-thread rules stay (no allocation, no locks;
  `crates/engine/tests/audio_thread.rs` must still pass).
- Channel assignment, done on the control thread when routes are built:
  a track's own `channel` when the score sets one, else tracks in order
  on 1–9, 11–16; percussion tracks (drum kits, drum sounds, GM ch 10) on
  10. Program: the track's `program` when set, else a GM program chosen
  from the chip voice (pulse → 80 Lead 1 square, triangle → 38 Synth Bass
  1 or 33, noise → percussion on 10, wave (GB) → 81 Lead 2 saw, SID
  voices by waveform, POKEY → 80, samples → 0 piano unless they are drums).
  Put the table in one place with a comment. Program change and CC7
  volume / CC10 pan go out when playback starts, when the output switches
  to the device and when a track's sound changes. Bend goes out as pitch
  bend (14-bit, the song's bend range), vibrato on a chip note as CC1 if
  cheap, otherwise skip. All-notes-off (CC123) on every used channel on
  stop, on output change and when the port closes.
- The `midi=out` track sound stays parsed, checked and routed for existing
  songs (it is the same as the device route), but it leaves the sound
  picker's Advanced list and the "+ New sound" menu: the device is an
  output now, not a sound. Keep the checker's Info line.
- Live keys (`press_to` in `app/src/lib.rs`), pads and the MIDI-in echo
  follow the same rule as playback: the selected track's channel and
  program. Remove the "Silent: this track plays through MIDI out…" hint
  and the `warn_silent` menu label; replace with one status line when the
  output switches: "Sound output: DOREMiDi-FFA4 MIDI 1" / "… and the
  speakers" / "Sound output: speakers".
- The port can vanish (USB unplug) and come back: when the chosen port is
  not there, play through the speakers and say so in the status bar and in
  Setup ("DOREMiDi (not found), playing here"); keep the Android
  `midi_out_wanted` retry and make it work on the desktop too (rescan every
  couple of seconds while a wanted port is missing, cheap).
- Settings (`app/src/settings.rs`): `output=speakers|midi|both` next to
  `midi_port`; old files without it load as speakers, or as `midi` when
  they had `midi_all`-style state if any (there is none in the file; just
  default speakers). The `--midi-out` CLI flag sets `output=midi` for the
  run; `--midi-all` goes away (or becomes an alias of `--midi-out`'s
  effect, your call, keep `--help` honest).
- Status bar: a small `→ MIDI` marker (dim, with the port name as hover
  text) at the right when the output is the device or both, so it is
  always clear where sound goes.

### 2. A Setup tab for app-wide things

A fourth tab on the right panel, after Song: **Setup**. It holds what is
app-wide today in the Song tab: **Output** (the sound output selector
above: Speakers, each MIDI port, plus an "also the speakers" checkbox
under a chosen port; the Audio line; the Android audio engine pair),
**Input** (MIDI in port, channel-10 drums, bend range, whatever the Input
section has now), **SoundFont**, **Agent (MCP)**. The Song tab keeps Song,
Chips in use, Tempo, History: things saved in the file. Touch sizes as the
other tabs; the tab fits with four labels at the tablet width (shorten
"Assist" to fit if needed, or let the row wrap, your call; check at
`--scale 2 --size 1056x660` and at 1280x800).

## Verify

- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D
  warnings`, release build, the audio-thread allocation test.
- Engine tests (through the ring, no real port): with `Midi` output every
  track of a chip demo song sends note on/off on distinct channels, drums
  on 10, program changes first; a bent note sends pitch bend; `Both`
  renders non-silent audio and sends MIDI; `Local` sends nothing;
  all-notes-off on stop; a `midi=out` track still routes. Live key press
  through the app state sends on the selected track's channel. Settings
  round trip of `output`; an old settings file loads as speakers.
- Silent screenshots, speakers only (no port): the Setup tab and the Song
  tab at 1280x800 and at `--scale 2 --size 1056x660`, and the status bar
  marker (fake it in a test build if the marker needs a port; otherwise
  skip the screenshot and say so).
- Docs: `docs/manual.md` (the MIDI out / Output text, the Song tab
  description, a Setup tab paragraph, the keyboard/F1 list in `ui.rs`),
  `settings.rs` doc comments, tutorials or hints that say "Song tab >
  Output", `SCOPE.md` if it mentions GM-to-MIDI or the Song tab's Output,
  `docs/plans/next-round.md` (add anything you leave out). The Android
  README is handled by the reviewer; list the lines it should change in
  the report.

## Report

(append here)
