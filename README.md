# Chipsmith

A retro music maker for Linux. Jam on the PC keyboard, let the app snap your
timing and keep you in key, arrange with real emulated chips (Atari POKEY,
C64 SID, NES, Game Boy) mixed with General MIDI SoundFont instruments, and
let a coding agent co-edit the open song over MCP.

Songs are plain text (`.score` v2, see `docs/score-format-v2.md`) and export
to standard MIDI. Full scope and milestones: `SCOPE.md`.

## Status: M2 in progress

- Loads `.score` (v1/v2) and `.mid`, saves `.score`.
- Plays through a SoundFont (rustysynth) and clean-room chip cores (NES 2A03,
  Game Boy APU, Atari POKEY; C64 SID in progress) with a sample-accurate
  sequencer, tempo map, loop, metronome, mute, undo/redo.
- Instruments: per-chip templates and drum kits, 60 Hz envelopes, vibrato,
  arpeggio and duty macros, per-note effects (`arp=`, `slide=`, `duty=`...).
  Voice limits are real per chip; extra units are spawned when exceeded and the
  panel warns. `strict: 1` in the header forbids extra units.
- Piano roll with mouse editing (click adds, drag moves, edge resizes, Delete),
  tracker grid view (Tab), live recording over the loop with count-in and grid
  quantize (Ctrl+R), scale lock and chord mode on the PC keyboard.
- Offline render to WAV, demo songs per chip (`--demo nes`).

## Build and run

```sh
cargo build --release
./target/release/chipsmith song.score            # or song.mid
./target/release/chipsmith song.score --play     # start playing
./target/release/chipsmith song.score --render out.wav --seconds 20
```

Needs SDL2 and OpenGL development libraries and a GM SoundFont. The app looks
for `$CHIPSMITH_SF2`, then `assets/*.sf2`, then the usual system locations
(`/usr/share/sounds/sf2/`).

Keys: Space play/stop · Home to start · Ctrl+R record · Ctrl+L loop ·
Ctrl+M metronome · Ctrl+K scale lock · Ctrl+H chord mode · Tab roll/grid ·
Ctrl+S save · Ctrl+Z / Ctrl+Y undo/redo · Delete remove selection ·
PageUp/PageDown octave · Esc all notes off. Piano keys: `Z`–`/` from C3,
`Q`–`]` from C4. In the roll: wheel scrolls pitch, Shift+wheel scrolls time,
Ctrl+wheel zooms, click the bar header to seek. In the grid: arrows move the
cursor, piano keys write a note and advance.

## Layout

```
crates/score    .score v2 model, parser/writer, MIDI import/export
crates/sf2      SoundFont synth wrapper
crates/chips    chip cores (M1)
crates/engine   sequencer, playable snapshot, document + undo
app/            SDL2 + egui application
tests/scores    conformance corpus (must round-trip text and MIDI)
docs/           format and tool documentation
```

## Tests

```sh
cargo test
```
