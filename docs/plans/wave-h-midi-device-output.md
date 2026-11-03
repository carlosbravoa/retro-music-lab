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

Wave H, built 2026-11-03 by an Opus agent, unattended and silent (every
launch with `SDL_AUDIODRIVER=dummy`, no MIDI port opened by any test or
screenshot run, no adb, the Android repo not touched).

### Commits

- `3c7b689` output: a MIDI device gets every track, and a Setup tab
  (engine `Output` + `Command::SetOutput`, routes with a channel and GM
  program for every kind, device mirroring, settings, CLI, picker and
  + New sound without MIDI out, Setup tab, status bar marker, desktop
  hot-plug rescan, tests).
- `6f07e9d` docs: manual (Sound output and MIDI out, The Setup tab, the
  picker, tab list, Android audio engine path), F1, README, SCOPE, the
  skill's chips.md, next-round; `--tab sound|assist|song|setup` for
  screenshots.
- this report.

### Decisions where the brief left room

- **Channels.** The parser always gives a track a `channel` (it defaults
  to spreading tracks over 1-9, 11-16), so "when the score sets one"
  cannot be told apart. Rule: `midi=out` sounds keep the channel they
  name; percussion (GM channel-10 tracks, any `kit=`, noise and DMC
  voices, SID noise, POKEY white noise) shares 10; every other track keeps
  its own channel when no earlier track took it, else the next free one;
  past 15 melodic tracks they wrap. GM tracks use the same allocation for
  the SoundFont (it used to be in-order, ignoring `channel=`); this only
  renumbers SoundFont channels, nothing audible.
- **Programs.** GM tracks: their program. Chip tracks: the track's
  `program` when non-zero (the demos and `new_song` write 80 / 38), else
  `playable::gm_for_sound` (one table with a comment: pulse 80, NES
  triangle 38, GB wave 81, SID saw/pulse/tri 81/80/38, POKEY 80, samples
  0, percussion as above). A section's swap to a chip sound changes the
  device program for its bars.
- **Local rendering of `midi=out`.** With the speakers as the output, a
  `midi=out` track plays on the SoundFont with its channel and program
  instead of being silent; on the device it is the same as any route.
  The checker's Info line now says so.
- **CC 7** goes out as 100 (a reset), with the track volume and volume
  lane scaled into velocity as on the SoundFont, rather than CC 7 from the
  track volume plus unscaled velocity. Program, bank, CC 7, CC 10, CC 1 and
  the RPN bend range go out on play, on output change and on port attach
  (all of them), and on a song swap only what changed (tracked per
  channel), so dragging notes does not flood a 31.25 kbaud DIN cable.
- **Slide** goes out as pitch bend over the chip's 0.12 s glide (steps of
  1/128 of the range), centred at its note-off or the next plain note on
  that channel; bends past the bend range clamp. **Vibrato** (the sound's
  `vib=` or the note's) is CC 1 at note-on, a quarter semitone = 127.
- **All-notes-off** on stop, output change, panic and port change goes
  to the channels the song uses plus those that sounded; on song swaps and
  loop wraps only to those that sounded. The port's own thread still sends
  CC 123 on all 16 when it closes.
- **Metronome**: a synthesized click, so it never goes to the device and
  always plays on the speakers, also in MIDI-only mode.
- **Speakers forgets nothing**: choosing Speakers closes the port but keeps
  `midi_port` in the settings (`output=speakers` decides). Old settings
  files load as speakers even when they name a port.
- **`--midi-out NAME`** sets output=midi for the run and is not saved.
  **`--midi-all`** is accepted and ignored with a stderr note (kept for
  scripts), and is no longer in `--help`.
- **Picker**: the Advanced category held only MIDI out, so it is gone
  (and `--picker advanced`); with it the "Use anyway" confirmation.
- **Setup tab layout**: Output (Speakers row, one row per port, "Also play
  on the speakers" under the chosen one, Rescan, the output line, Audio,
  Android engine pair), Input, SoundFont (name + Load…), Agent (MCP). Tab
  buttons are min 60 pt wide in a wrapping row; all four fit at 1280x800
  and at `--scale 2 --size 1056x660`.
- **Hot-plug on the desktop**: while the output is a device, the port
  list is read every 2 s (also while it is open, to notice an unplug).
  Only the real app does this (`App::midi_hotplug`, set in `run`); in tests
  `open_midi_port` never calls `MidiOut::open` (`cfg!(test)`: every port is
  "not found"), a guard against ever opening the DOREMiDi from a test.
- **Status bar marker**: `→ MIDI` (dim; `→ MIDI ?` in the warning colour
  while the device is missing), hover gives where sound goes, a click (tap)
  opens the Setup tab.
- Also fixed in passing: the Agent line said "started without --no-mcp"
  when it meant "with".

### Verified

- `cargo test --workspace` (new: 4 route tests in `playable.rs`, 5
  device tests in `sequencer.rs` through the ring: chip demo on distinct
  channels with drums on 10 and programs first and silent speakers in
  Midi mode, Both plays and sends, Local sends nothing, setup on output
  switch and diff-only on song swap, slide as pitch bend back to centre,
  `midi=out` routing and live key/bend/off on the track's channel; app:
  live keys through `press` reach the selected track's channel, the
  output choice / unplugged / `--midi-out` settings test, settings round
  trip and old file, picker without MIDI out).
- `crates/engine/tests/audio_thread.rs` now runs with a MIDI ring
  attached and the output switching Both -> Midi -> Both: still zero
  allocations and frees.
- clippy `-D warnings` (host and aarch64-linux-android), release build,
  `cargo check --target aarch64-linux-android`, `--check` on every example,
  `--render` of the nes and gm demos (non-silent, unchanged path).
- Silent screenshots: Setup and Song tabs at 1280x800 and at `--scale 2
  --size 1056x660`, looked at with PIL. Not taken: the status bar marker,
  which needs a chosen device, and choosing one would call
  `MidiOut::open`; it is covered by the unit test of `output_device()`.
- Not run: the APK build (`./gradlew assembleRelease`), since this run was
  told not to touch the Android repo.

### Left out (also in next-round.md)

Arpeggios on the device (only the written note plays), CC 7 / CC 10 from
volume and pan automation, latency compensation between device and
speakers in Both, a key map for pitched noise tracks on channel 10, ALSA
announce-based hot-plug instead of polling.

### What the brief got wrong or glossed

- Tracks always have a `channel` after parsing, see Channels above.
- The Song tab's Input section also holds the virtual-port line and the
  USB hint; both moved to Setup with it.
- "All-notes-off when the port closes" already happened in the port's
  thread; the engine now also sends it into the ring before the swap.

### Android README lines for the reviewer

`~/extended/devel/chipsmith-android/README.md`:
- l.70 "the bend range is in Song tab > Input" -> Setup tab > Input.
- l.120-121 "MIDI out sits under Advanced and asks before Use when no port
  is open." -> remove; the picker has no Advanced category now.
- l.142 "(the port is in Help > About / the Song tab" -> the Setup tab.
- l.145-147 "a USB MIDI interface works as MIDI out ... Pick them in the
  Song tab (Input / Output)" -> "a USB MIDI interface can be the sound
  output: every track and the keys play on the synth behind it (Setup tab
  > Output, 'Also play on the speakers' for both). Pick the input in Setup
  > Input." The saved-ports-reopen sentence stays true.
- l.153 "Song tab > Output > Audio engine" -> Setup tab > Output > Audio engine.

### What to try

1. Desktop, synth on: Setup tab > Output, tap `DOREMiDi-FFA4 MIDI 1`. The
   status bar says "Sound output: DOREMiDi-FFA4 MIDI 1" and shows `→ MIDI`.
   Play the NES demo: lead on channel 1 (square lead), bass on 2 (synth
   bass), drums on 10; the app is silent. Play keys and pads: they sound
   on the synth on the selected track's channel.
2. Tick "Also play on the speakers": both. Untick: the synth only.
3. Pull the USB cable while playing: within ~2 s sound comes back on the
   speakers, `→ MIDI ?` in orange, Setup says "(not found), playing
   here". Plug it back: it reopens by itself.
4. A note with `slide=+2` (roll right-click > slide): the synth bends.
5. Tablet: the four tabs fit; Setup rows are finger sized; a USB MIDI
   interface on OTG as the output.
