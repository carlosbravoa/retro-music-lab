# Chipsmith

A retro music maker for Linux. Jam on the PC keyboard, let the app snap your
timing and keep you in key, arrange with real emulated chips (Atari POKEY,
C64 SID, NES, Game Boy) mixed with General MIDI SoundFont instruments, and
let a coding agent co-edit the open song over MCP.

Songs are plain text (`.score` v2, see `docs/score-format-v2.md`) and export
to standard MIDI. Full scope and milestones: `SCOPE.md`.

## Status: M0 (skeleton)

- Loads `.score` (v1/v2) and `.mid`, saves `.score`.
- Plays through a SoundFont (rustysynth) with a sample-accurate sequencer,
  tempo map, loop, mute, undo/redo.
- Piano roll (read-only), track list, transport. PC keyboard plays the selected
  track live (two rows: `Z`–`/` from C3, `Q`–`]` from C4, PageUp/Down octave).
- Offline render to WAV for checks and previews.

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

Keys: Space play/stop · Home to start · Ctrl+L loop · Ctrl+S save ·
Ctrl+Z / Ctrl+Y undo/redo · Esc all notes off. In the roll: wheel scrolls
pitch, Shift+wheel scrolls time, Ctrl+wheel zooms, click seeks.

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
