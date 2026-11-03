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
