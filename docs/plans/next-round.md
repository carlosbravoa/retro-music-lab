# Next round: collected items

Written 2026-11-01. Things noticed while testing that are not worth a
build on their own; pick them up with the next wave. Keep this list short
and delete items as they land.

## UI

- **Status bar jitter.** The right end of the bottom bar (`load N%` plus the
  chip voice counts, `app/src/ui.rs` around line 641) is laid out right to
  left, so when the load goes from one digit to two everything to its left
  (velocity, octave, the scope) shifts. Give the load label a fixed width
  (`{:>3}` in a monospace small font, or a `min_size` on the label), and do
  the same for the `NES 2v x3` counts so a chip appearing does not move the
  rest either.

## Engine

- **Limiter at the rack output.** Chip units sum linearly and the sequencer
  hard-clips at full scale, so many simultaneous notes across units (chords
  on several tracks, drums ringing together) can distort. A soft knee or a
  simple peak limiter on the rack mix would keep it clean without changing
  the level of ordinary songs.
- **Triangle release.** The NES triangle has no volume, so a software release
  ends by switching the channel off at an arbitrary phase: a click. Ending
  on a zero crossing (or letting the linear counter run out) would remove it.
