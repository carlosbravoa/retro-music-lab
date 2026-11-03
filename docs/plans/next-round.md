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

## MIDI device output (left out of wave H)

- **Arpeggios on the device.** A chip note's `arp=` (and an instrument's
  arp chords) plays only its written note on a MIDI device; the steps
  would need per-block note-on/off from the audio thread.
- **Track volume as CC 7.** The device gets CC 7 = 100 and the track
  volume (and the volume lane) scaled into velocity, as the SoundFont;
  volume and pan automation as CCs need the per-block CC path that pan
  automation needs too.
- **Device latency in Both.** Notes reach the device a buffer earlier
  than the speakers play them; no compensation (the old SCOPE.md note).
- **Noise voices on channel 10** play whatever GM drum their key names;
  a chip noise track written at pitches (not drum names) sounds random
  there. A key map per noise sound would fix it.
- **Desktop hot-plug** polls the port list every two seconds while a
  device is chosen; an ALSA announce subscription would be instant.

## Platform and UI

- **Bluetooth MIDI on Android.**
- **The Check section clips a two-line finding when compact.**
