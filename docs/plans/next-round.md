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

## Platform and UI

- **Bluetooth MIDI on Android.**
- **The Check section clips a two-line finding when compact.**
- **Pads shrink first in the dock**; Carlos to confirm the order.
