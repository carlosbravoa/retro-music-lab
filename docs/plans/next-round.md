# Next round: collected items

Written 2026-11-01, refreshed 2026-11-02 after the overnight run (waves A
to E). Things noticed while testing or left out by a wave that are not worth
a build on their own; pick them up with the next wave. Keep this list short
and delete items as they land. (NES DPCM landed in wave B.)

## Export

- **GBS export.** Needs a GB register shadow, the NSF frame diff generalised
  over the chip, an LR35902 driver and a GBS header; the full list is in
  `wave-c-reach.md`, "## Report".
- **FLAC export.** Needs a pure-Rust FLAC encoder; none is in the cargo
  cache.

## Song building

- **Pan automation.** Needs a per-block CC path like the volume lane's.
- **Time-signature changes.** Bar math is song-level today.
- **Linked clips** beyond repeat markers.
- **Lanes show only the first repeat pass** (velocity, volume, echo
  outlines); the ghost passes show only the notes.
- **Bend on drum kits.**

## MIDI device output (left out of wave I)

- **Chip tracks' pan on the speakers.** The pan lane moves SoundFont
  tracks and every track on a MIDI device, but the chip rack mixes each
  chip unit in mono and shares units between tracks, so a chip track's
  pan (and its lane) is not heard on the speakers. It would need a
  per-voice pan in the cores or one unit per panned track.
- **Device delay is the nominal buffer.** In Both the device waits the
  SDL buffer (e.g. 5 ms at 256 frames); PipeWire/Pulse add their own
  latency on top, so the speakers may still trail the synth a little.
  A measured value, or a millisecond field instead of auto / 0 ms.
- **Shared channels.** Tracks that share a device channel (drum tracks on
  10, more than 15 melodic tracks) get CC 7 / CC 10 from the first one;
  the others fold their volume into velocity and their pan lane is not
  sent.
- **A section swap to a percussion chip sound on a melodic track** plays
  the drum-ladder keys on that track's melodic channel (with its program)
  rather than on channel 10.
- **`arpspeed=` as a note effect** is listed by the checker but neither
  the chips nor the device read it (both use the sound's `arpspeed=`).

## Platform and UI

- **Bluetooth MIDI on Android.**
- **The Check section clips a two-line finding when compact.**
