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

- **Zoom the piano roll for fingers.** Rows are a fixed 10 pt (`row_h` in
  `app/src/roll.rs`) and the pinch / Ctrl+wheel zoom only changes
  `px_per_beat`, so on the tablet a note row is thinner than a fingertip and
  taps land on the wrong pitch. Let the roll zoom vertically too: pinch
  scales `row_h` (say 6 to 40 pt) with the key column following, and on
  touch add zoom buttons (+ / −, and a "fit" that sizes rows to the finger)
  since a pinch over notes competes with the two-finger pan. Keep the
  desktop default as it is; it is not a problem with a mouse.

- **Pads header too small to tap.** The `▾ Pads` collapse control
  (`header()` in `app/src/pads_ui.rs`) is a frameless small-text button; on
  the tablet its hit area is barely the glyph. Make the whole header line the
  tap target (one `interact` over the row, as the track rows do), draw a
  larger chevron, and give the header the touch row height (40 pt or so)
  with the ✕ the same size. Same treatment for any later accordion section.

## Engine

- **Limiter at the rack output.** Chip units sum linearly and the sequencer
  hard-clips at full scale, so many simultaneous notes across units (chords
  on several tracks, drums ringing together) can distort. A soft knee or a
  simple peak limiter on the rack mix would keep it clean without changing
  the level of ordinary songs.
- **Triangle release.** The NES triangle has no volume, so a software release
  ends by switching the channel off at an arbitrary phase: a click. Ending
  on a zero crossing (or letting the linear counter run out) would remove it.
