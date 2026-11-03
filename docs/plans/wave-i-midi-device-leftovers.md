# Wave I: the MIDI device plays everything the speakers play

Written 2026-11-03. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy`, never adb, no sudo, no git push, decide
instead of asking, additive score-format changes only, commit per logical
step with the trailers in that file, append `## Report` here when done).
Previous wave and its report: `wave-h-midi-device-output.md`.

**Never open a real MIDI port.** A DoReMidi cable on this PC drives a
hardware synth. Tests go through the `rtrb` ring (`Command::SetMidiOut`),
never `MidiOut::open`, never `--midi-out`.

## Why

Carlos verified wave H on the cable ("it works, it sounds so good"). The
items wave H left out all share one need: the audio thread sending MIDI
per block, not only at note starts. This wave closes them, from
`docs/plans/next-round.md` "MIDI device output".

## What to build

1. **Arpeggios on the device.** A note with `arp=` (per-note effect) or on
   an instrument with `arp=` / `arpspeed=` (`chips::instrument::InstrumentDef`,
   fields `arp`, `arp_speed`) plays its steps on the device: at each step
   boundary the audio thread sends note-off for the previous step's key
   and note-on for the next, same timing as the chip rack uses. Chords
   built by the Assist arp presets ("Arp chord") must sound as chords on
   the synth. No allocation on the audio thread: fixed-size per-voice
   state. Keep `crates/engine/tests/audio_thread.rs` at zero allocations.
2. **Volume as CC 7, per block.** Today the device gets CC 7 = 100 and the
   track volume plus the volume lane are folded into velocity. Change to:
   velocity as written, track volume (the slider in the track row, see
   `app/src/tracks_ui.rs` for where it lives in the model) as CC 7, and the volume lane (`Playable.volume`,
   `Automation::value_at`) sent as CC 7 updates per block while the value
   changes (quantise to the 7-bit value, send only on change, so a flat
   lane sends nothing). The SoundFont path keeps its current behaviour.
3. **Pan automation lane** with CC 10. Add `"pan"` to
   `score::Track::PARAMS` and the automation storage (additive; files
   without it unchanged; `write_score` round trips it; `-100..100` with 0
   centre). The roll gets a Pan lane like the volume lane (`app/src/roll.rs`
   around line 53 and 211, the Vol button and View > Volume lane): a Pan
   button next to Vol, View > Pan lane, same drag editing, same undo. The
   engine applies it per block to the SoundFont (CC 10) and to the chip
   rack (the rack has a per-instrument `pan`; apply a per-track pan on top
   if the mixer allows, else only to GM and the device, and say so) and
   sends CC 10 to the device on change. WAV render honours it.
4. **Device latency in Both.** Notes reach the device a buffer early.
   Delay the device by the audio buffer: the ring carries a due time
   (frames since start, or an `Instant` computed on the audio thread
   without allocation), and the MIDI output thread waits until it is due.
   Speakers-and-device then line up to within a millisecond. In Midi-only
   mode no delay (lowest latency). Make the delay the measured buffer
   (`status.buffer_frames` / `sample_rate`), with a user override only if
   cheap (Setup > Output, "Device delay: auto / 0 ms").
5. **Noise tracks on channel 10.** A chip noise track written at pitches
   plays random drums today. Two additive instrument params for every chip
   sound: `gm=N` picks the device program (overrides the table in
   `playable::gm_for_sound`) and `gmkey=K` pins a percussion sound to one
   GM drum key on channel 10. Without `gmkey=`, map a noise sound's pitch
   range onto a fixed drum ladder (low → 36 kick, mid → 38 snare, high →
   42 closed hat, higher → 46 open hat, top → 49 crash; put the table next
   to `gm_for_sound`). Drum kits keep their per-pad keys. The inst editor
   shows `gm` and `gmkey` under an "On a MIDI device" line; the checker
   accepts both and validates their ranges.
6. **Desktop hot-plug by announce.** Replace the two-second poll with an
   ALSA sequencer announce subscription (the `alsa` crate is already in
   the lock through midir; Linux only, behind `cfg(target_os = "linux")`)
   that wakes the main loop when a client or port appears or vanishes.
   Keep the poll as the fallback where the subscription fails. The
   behaviour stays: device gone → speakers with a status line; device back
   → reopened and the channel setup resent.

## Verify

- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D
  warnings`, release build, the audio-thread allocation test (now with an
  arp note and a moving volume lane in its song).
- Engine tests through the ring: an `arp=0,4,7` note sends the three keys
  in sequence with note-offs between; the volume lane sends CC 7 only when
  the value changes; a pan lane sends CC 10; `gm=` and `gmkey=` are
  honoured; a pitched noise track lands on the ladder; the Both-mode due
  times are one buffer later than Midi-mode's; a WAV render with a pan
  lane has a left/right difference.
- Score tests: pan automation round trips; old files without it unchanged.
- Silent screenshots at 1280x800 and `--scale 2 --size 1056x660`: the Pan
  lane open, the inst editor with the new line, Setup > Output.
- Docs: `docs/manual.md` (lanes, MIDI device, the new params), the
  chipsmith-score skill (`skills/chipsmith-score/` and its `chips.md`,
  new params), `docs/score-format-v2.md` and its copy in `skills/chipsmith-score/`,
  F1 list, `docs/plans/next-round.md` (remove what landed, add what you
  leave out), `SCOPE.md` only if it mentions the latency note.

## Report

(append here)

Wave I, built 2026-11-03 by an Opus agent, unattended and silent (every
launch with `SDL_AUDIODRIVER=dummy`; no MIDI port opened by any test or
screenshot run: the engine tests read the `rtrb` ring, the Setup screenshot
names a port that does not exist, `zz-no-such-port-zz`; no adb, the Android
repo not touched).

### Commits

- `81cd47e` midi out: messages carry a due time; the device waits a buffer
  in Both (item 4).
- `873c0a2` device: arpeggios step, volume is CC 7, a pan lane, gm=/gmkey=
  and a drum ladder (items 1, 2, 3 engine and format, 5 engine and
  checker; format docs and skill in the same commit).
- `e9826e8` roll: a Pan lane; inst editor: On a MIDI device; desktop
  hot-plug by ALSA announce (items 3 UI, 5 UI, 6).
- `64d82a2` docs: manual, F1, README, SCOPE, next-round, an example.
- this report.

### Decisions where the brief left room

- **Due time.** The ring carries `MidiEvent { msg, due: Instant }`. The
  audio thread stamps `block start + frames rendered before the message`
  (plus the delay in Both): a note in the middle of a block now goes out at
  its own moment, in Midi mode too (no added delay there, only the in-block
  position, which used to be lost). The port thread peeks, sleeps up to
  1 ms towards the due time, then sends. `Instant::now()` once per block
  is the only clock read on the audio thread (it already read it for the
  load meter).
- **Device delay** is `status.buffer_frames` (the buffer SDL granted) in
  Both, overridable in Setup > Output > Device delay: `auto (N ms)` /
  `0 ms`, shown under "Also play on the speakers", saved as
  `device_delay=auto|0`. `Command::SetDeviceDelay(Option<u32>)`.
- **Arpeggios** step only for chip routes (the rack is the reference): the
  note's `arp=` else the sound's, at the sound's `arpspeed` in 60 Hz frames
  from the note's start; never for kits, `hz=` sounds or percussion. The
  render loop splits a block at the next step, and steps are sent after
  the events due at the same moment, so a note ending on a step boundary
  does not step first. A step to the same key sends nothing. 32 fixed
  slots (`[DevArp; 32]`); a 33rd arpeggio plays its first key only. The
  "Arp chord" templates (speed 1, a step per frame) step at 60 Hz as on the
  chip; I did not turn fast arps into held chords, since the brief asked
  for steps and that is what the chip plays. Live keys on an arp sound step
  too; Stop/Panic release the sounding step.
- **CC 7.** Velocity as written; CC 7 = track volume x volume lane x 100
  (vol=100 gives 100, as before), sent in the channel setup and, for tracks
  with a lane, once per block only when the lane's value changed (kept
  separately from the last CC sent, so a MIDI keyboard's live CC 7 is not
  overridden by a flat lane). A track sharing its channel with an earlier
  one (drums on 10, more than 15 melodic tracks) keeps the old
  velocity scaling and sends no CC 7 / CC 10 (`Route::shares_channel`);
  the channel's first track owns them. SoundFont path unchanged.
- **Pan lane.** `Automation::PARAMS = ["volume", "pan"]` (the brief said
  `Track::PARAMS`; it lives on `Automation`) with `Automation::range`:
  pan is -100..100, the parser and `set_automation` use the range (volume
  stays 0..100). While a lane exists it *is* the track's pan (not added to
  `pan=`). Applied per block as CC 10 to the SoundFont (GM and `midi=out`
  tracks) and to the device; the MIDI export writes CC 10 like CC 7.
  **Chips: not applied.** The rack has no per-track mixer: units are
  shared between tracks and mix their voices in mono (only the GB core has
  a per-voice `pan=l|r|c`), so a chip track's pan lane is heard on a MIDI
  device only; said in the manual, the format doc and next-round.
- **Roll.** Lanes are generic (`LaneSpec`): Vol and Pan buttons stacked in
  the key column of the velocity lane, the pan lane under the volume lane,
  up = right with R/L marks, a faint line at the track's own pan when the
  lane is empty, the drag label "L 40 / C / R 40". `RollAction::SetLanePoints
  { param, .. }`, `App::set_lane_points` (one undo step per edit, labels
  "pan point", "clear pan lane"...). Settings `pan_lane=`. On a short roll
  the two buttons share the velocity lane's height (they can drop under
  28 pt on a tablet with the docks open; then the "vel" label is hidden).
- **gm= / gmkey=.** Parsed into `InstrumentDef::gm` / `gm_key` for every
  chip and sample sound. `gmkey=` takes a number or a drum name (`Snare`).
  Precedence for the program: the sound's `gm=`, then the track's
  `program=`, then the table (the track program used to win; `gm=` is the
  more specific). `gm=` on a noise sound makes it melodic on that program;
  `gmkey=` makes any sound percussion. Ladder (`playable::drum_ladder`,
  next to `gm_for_sound`): <48 kick 36, 48-59 snare 38, 60-71 closed hat
  42, 72-83 open hat 46, >=84 crash 49; only for percussion sounds on a
  melodic track (a drum track's notes are drum names already; kits keep
  their pads). The device key is computed per event at build time
  (`Event::dev_key`), so a section swap gets its own sound's mapping. The
  checker accepts both on every chip, errors on `gm` outside 0..127 or an
  unknown drum, warns on a `gmkey` outside the GM drum map (27..87).
  Also fixed: a section swap to a percussion chip sound no longer sends
  program 0 on the melodic channel.
- **Inst editor.** A last section "On a MIDI device": Program (a combo,
  "auto: 81 Lead 2 (sawtooth)" or "auto (drums on channel 10)") and Drum
  ("auto: by pitch" for noise, "none (melodic)" otherwise, then the GM drum
  names). Kits show one line instead of Drum.
- **Hot-plug.** `midi::watch_devices(wake)` (Linux, `alsa` 0.9 added to the
  app for `cfg(target_os = "linux")`; it was already in the lock): a client
  `chipsmith-hotplug` with a hidden port subscribed to System:Announce, on
  a thread blocked in `event_input`. PortStart/PortExit of a client that
  is not ours (name `chipsmith*` / `Chipsmith in`, remembered per port at
  start because an exiting client may be gone) sets the changed flag and
  wakes the loop. The main thread then compares the port lists and acts
  only when they changed: an unplugged output falls back to the speakers
  with the status line, a returning one reopens (SetMidiOut + SetOutput
  resend the channel setup), a chosen input that returns reopens. The
  two-second rescan runs only when the subscription failed. Auto-opening
  every input when none was ever chosen stays Android-only.

### Verified

- `cargo test --workspace` (new engine tests through the ring: arp=0,4,7
  sends C E G in turn with note-offs between and 50 ms steps at
  arpspeed=3; an Arp chord sound steps a live key and Panic releases it;
  the volume lane sends CC 7 only while it moves, velocity stays as
  written, a track without a lane gets only its setup; a pan lane is a
  rising CC 10 ramp; gm=19 beats program=80 and gmkey=Clap / 42 land on 10;
  a noise track at pitches plays 36 38 42 46 49 with matching note-offs
  and the NES kit keeps its keys; Both is due one buffer after Midi, 0 ms
  override at once; notes inside a block are due a beat apart. Score: pan
  round trip and clamping, old files unchanged, -101 rejected, volume
  still 0..100; MIDI export CC 10. Checker: gm/gmkey known and range
  checked, pan a known lane. App: pan lane undo and `pan_at`, settings
  `device_delay` round trip and default; a WAV render with a pan lane on
  a SoundFont track is left in bar 1 and right in bar 2).
- `crates/engine/tests/audio_thread.rs` song now has an Arp chord track
  with gm=, a noise ladder track, a gmkey track, a falling volume lane and
  two pan lanes, plus SetDeviceDelay switches: zero allocations and frees,
  and it asserts the device got CC 7 and CC 10 movement.
- clippy `-D warnings` (host and aarch64-linux-android), release build,
  `cargo check --target aarch64-linux-android`, `--check` on every example
  (the new `midi-device.score` included), `--render` of it (non-silent,
  L/R differ).
- Silent screenshots, looked at with PIL: the Vol and Pan lanes open with
  points, Setup > Output with the Device delay row (Both, missing port), at
  1280x800 and `--scale 2 --size 1056x660`; the instrument editor's "On a
  MIDI device" section (Program for a pulse with gm=81, Drum "38 Snare"
  for a noise with gmkey=Snare) in a 1280x976 window with the piano
  hidden, since at 1280x800 it is below the fold of the scrolling panel.
- Hot-plug end to end without any device: the release app (silent, no
  MCP) running while `aseqdump` started and stopped showed "MIDI devices
  changed" in the status bar; the same run without aseqdump did not (our
  own ports are filtered). Not tested: a real USB unplug of the output.
- Not run: the APK build (the Android repo was off limits).

### Left out (in next-round.md)

Chip tracks' pan on the speakers (no per-track mixer in the rack); a
measured device delay or a ms field (the delay is the nominal SDL buffer;
PipeWire may add more); CC 7 / CC 10 for tracks that share a channel; a
swap to a percussion chip sound on a melodic track plays ladder keys on
that channel; the `arpspeed=` note effect (listed by the checker, read by
neither the chips nor the device).

### What the brief got wrong or glossed

- `score::Track::PARAMS` is `score::Automation::PARAMS`, and the parser
  and `set_automation` clamped every lane to 0..100, so pan needed a
  per-parameter range.
- "The rack has a per-instrument `pan`": only the Game Boy core reads
  `pan=` (l/r/c per voice); the other cores are mono.
- Due times from offline renders are compressed (each `render` call is a
  block that started "now"), so tests that compare times render one long
  block.

### Android README lines for the reviewer

`~/extended/devel/chipsmith-android/README.md`: next to the volume lane
text, "Pan (under Vol by the velocity lane): the pan lane, tap / drag /
long-press / double-tap as the volume lane; up is right"; next to the MIDI
device output text, "arpeggios step on the device, the track volume and
the volume and pan lanes are CC 7 / CC 10, noise sounds play drums on
channel 10; Sound tab > On a MIDI device picks a sound's program and
drum". Nothing changes for Android hot-plug (still the Java callback).

### What to try

1. Desktop, synth on, Setup > Output > DOREMiDi. Load
   `skills/chipsmith-score/examples/midi-device.score` and play: the chord
   track arpeggiates on Lead 2, the noise track plays kick/hats/crash on
   10, the Snare track a GM snare, the pad (ch 5) swells and pans left to
   right.
2. Sound tab on the Chords track: On a MIDI device > Program, pick another
   program, play a key: the synth changes. On the Noise track pick a Drum:
   every note becomes that drum.
3. Tick "Also play on the speakers": Device delay auto (5 ms). Play the NES
   demo and listen for flams between speakers and synth; try 0 ms to hear
   the difference (expect the speakers to trail a little with auto too,
   PipeWire adds its own buffer).
4. Roll: Vol and Pan by the velocity lane. Draw a pan sweep on a SoundFont
   track (View > Pan lane too); export WAV and listen on headphones.
5. Pull the USB cable while playing: the status line says the device is
   not found at once (not after ~2 s) and sound moves to the speakers;
   plug it back: it reopens and the programs are sent again.
