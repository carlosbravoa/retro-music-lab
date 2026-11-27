# Retro Music Lab — scope (v1)

*Working title: **Retro Music Lab** (binary `retromusiclab`). Veto freely; it only needs to
not collide with the existing Python engine, also named `retro-music-maker`.*

Scoped 2026-10-27 with Carlos. Decisions below are locked unless he says otherwise.

**Status (2026-11-02):** M0–M5 done except the snap build: snap packaging is
yaml ready, build pending disk space (`snap/snapcraft.yaml` bundles the FluidR3
GM SoundFont and fonts; procedure in `docs/packaging.md`, licenses in
`docs/licenses.md`). See README.md for what works today, `docs/manual.md` for
the user manual and docs/mcp-tools.md for the agent API.
2026-11-01: MIDI-in is built (ports, a virtual "Retro Music Lab in" port, channel 10 to drums, sustain, Start/Stop), with keypad / touch pads.

2026-11-02, overnight roadmap run (waves A to E, `docs/plans/wave-*.md`): song
building got tempo markers, echo, volume automation, per-section sound swaps,
transpose/modulate and swing; a sampler and the NES DPCM channel landed; songs
export to NSF; sections take repeat markers; the roll render work cut 113 draw
calls a frame (measured; no texture cache was needed); CI runs
`scripts/ci.sh`; the user manual is written; live MIDI controllers drive the
app; a test proves the audio thread allocation-free; the SoundFont loads on a
thread; a crash writes an autosave; and the UI got a dock and a two-row
transport for touch and narrow windows.

2026-11-26, product round (`docs/plans/product-round.md`): MIDI export and
save keep what the song says (wave O); one reverb and chorus for every
track, a master level and limiter, and a mixer (wave P); audio export as
FLAC, MP3, OGG Vorbis or WAV with tags, stems, and `--render` by extension
(wave Q); thirteen scales, a key per section and a `## PLAY` order (wave
R); time signature changes (`## TIME`) and a pickup bar, with one bar map
under the roll, the grid, the click, Assist and the MIDI export (wave S).

## 1. What it is

A Linux desktop retro music maker for someone with a good ear but no
tracker/DAW experience. You jam on the PC keyboard over a looping pattern, the
app snaps your timing, keeps you in key, fills in drums and accompaniment, and
you arrange the result into a song. Instruments are real emulated sound chips
(Atari POKEY, C64 SID, NES 2A03, Game Boy APU) plus a General MIDI SoundFont
layer, freely mixable per track (an NES pulse lead over sampled drums is a
first-class use case, not a hack).

The song is plain text (`.score` v2) that an LLM can read and edit. The app runs
an MCP server exposing the live, open song so a coding agent can collaborate on
it in real time while the user listens.

Primary user: Carlos. Hardware: realtime kernel, PipeWire+JACK, a DOREMiDi USB
MIDI interface wired to a hardware GM synth (output only, for now).

## 2. Locked decisions

| Area | Decision |
|---|---|
| Stack | Rust, SDL2 window/input/audio. UI widgets via `egui` drawn into the SDL2 OpenGL context (custom painter for piano roll / pattern grid). Single static binary, snap-packageable later. |
| Sound | Own clean-room Rust cores for POKEY, SID, 2A03, GB APU, driven as synths. Plus built-in SoundFont synth (`rustysynth`, MIT, pure Rust) with a bundled small GM SF2 and user-loadable SF2s. An app-wide sound output (Setup tab): the speakers, a MIDI device (`midir`; every track on its own channel with a GM program, chip voices mapped to their nearest one) or both. |
| Format | Extend the existing `.score` format to v2 (section 5). v1 files load unchanged. The `midi-score` skill and `game-music` engine keep working on these files. |
| Agent | MCP server embedded in the app, streamable HTTP on `127.0.0.1`, tools operate on the in-memory song with undo. The agent connects to the *already running* session. |
| Main view | Piano roll per track, arrangement strip above, tracker-style pattern grid as the alternate precision view. |
| Input v1 | PC keyboard: live record over a loop with snap, step entry, scale lock, chord mode. MIDI-in is designed for but not built (nothing to test on). |
| Export v1 | `.score` (native) and Standard MIDI. WAV/FLAC, NSF/SAP/SID/GBS/VGM deferred. |
| Smart v1 | Drum presets + fill button, harmony helper, humanize/quantize strength, song-structure assistant, auto-accompaniment from a chord progression. |
| Location | `/home/carlos/extended/devel/retro-music-maker` (this folder). |

## 3. Chip presets

A **preset** = a chip, its voice budget, instrument templates, a drum kit built
from that chip's noise/voices, and a GM mapping used on MIDI export.

| Preset | Voices | Instrument templates | Drum kit source |
|---|---|---|---|
| `atari` (POKEY) | 4 channels, 8-bit or 2×16-bit pairs | pure/dist. square polys (4,5,17-bit), bass pairs | poly noise bursts, pitch-swept clicks |
| `c64` (SID 6581/8580) | 3 | pulse (PWM sweep), saw, tri, noise; ADSR; ring/sync; filter | noise+pitch-drop kick, noise snare, hat |
| `nes` (2A03) | pulse×2, tri, noise, DPCM | duty 12.5/25/50%, tri bass, noise, DPCM samples | tri-drop kick, noise snare/hat, DPCM kit |
| `gameboy` (APU) | pulse×2 (sweep), wave, noise | duty, 4-bit wavetable, 7/15-bit noise | noise kit, wave kick |
| `gm` (SoundFont) | 16 ch (SF2 polyphony) | GM 128 programs | GM kits (ch 10) |

Voice budgets are **advisory**: the app shows a per-preset voice meter and
warns when a track set would exceed the real chip, but never blocks (the user
explicitly wants to be able to escape). A song's `preset:` header sets defaults;
each track picks its own instrument, so chips mix.

SNES is not a chip to emulate: it is a sampler. "SNES-style" lands as SF2
instruments (short looped BRR-flavored samples) in a later preset pack.

## 4. Architecture

Cargo workspace, one binary, library crates:

```
retromusiclab/
  crates/score      .score v2 model, parser, writer, MIDI import/export (no deps beyond midly)
  crates/chips      Synth trait + pokey, sid, apu2a03, gbapu cores; per-chip drum kits
  crates/sf2        rustysynth wrapper + GM bank, kit mapping
  crates/engine     transport, sequencer, quantize, mixer, assist (scale lock, chords,
                    accompaniment, fills, humanize, harmony analysis), undo document
  crates/mcp        rmcp server exposing engine tools over HTTP
  app/              SDL2 + egui UI, keyboard mapping, settings
  assets/           bundled GM SF2 (small, permissive), presets, demo songs
  docs/             score-format-v2.md, mcp-tools.md, keyboard.md
```

Threading: UI thread owns the `Document` (song + undo stack). Audio callback
(SDL2 audio, 48 kHz, 256-frame buffer target, measured on the RT kernel) reads
an `arc-swap` snapshot of the playable song and a lock-free command ring
(transport, live note on/off, parameter tweaks). MCP server runs on a tokio
thread and posts edits to the UI thread as transactions, each one an undo
step labeled with the agent's tool name.

## 5. `.score` v2 (extension of v1)

Goals: still columnar and token-cheap, LLM-editable without tooling, backward
compatible, and sufficient to render chips.

```
# SCORE v2
title: Cave Theme
tempo: 150 bpm
time_signature: 4/4
grid: 1/16 note (4 units per beat)
key: A minor
swing: 0%
preset: nes

## INSTRUMENT 0 "lead"   chip=nes voice=pulse duty=50 env=fast-decay vibrato=4/0.3
## INSTRUMENT 1 "bass"   chip=nes voice=tri
## INSTRUMENT 2 "kit"    chip=nes voice=noise kit=nes-basic
## INSTRUMENT 3 "drums"  sf2=gm bank=128 program=0

## SECTION intro bars=1-4
## SECTION A     bars=5-12 repeat=2
## SECTION B     bars=13-20

# Columns:  bar:beat  note  dur(beats)  velocity  [effects]

## TRACK 0  "Lead"  instrument=0  channel=0  program=80  notes=142
005:01.00  E5   0.25  v100
005:01.25  G5   0.25  v96   arp=0,3,7
005:01.50  A5   0.50  v100  slide=+2 duty=25

## TRACK 3  "Drums"  instrument=3  channel=9  program=0  notes=64  Percussion
005:01.00  Kick    0.25  v110
005:01.50  HiHatC  0.25  v70
```

Rules:
- Everything new is optional. A v1 file has no `INSTRUMENT`/`SECTION` lines and
  no effects column; it loads as `preset: gm` with programs from the track lines.
- `channel=`/`program=` stay on tracks so the MIDI export and the `midi-score`
  skill keep working with no translation.
- Effects are `key=value` tokens after velocity, one note's worth, order free.
  v1 set: `arp`, `slide`, `duty`, `vib`, `vol` (envelope override), `cut`.
- Tempo changes and time-signature changes: `## TEMPO 017:01.00 170 bpm` lines
  (v1's lossless tempo map, made visible).
- Spec lives in `docs/score-format-v2.md`; the Python `midi-score` skill gets a
  small patch to ignore unknown `##` blocks and the effects column so it stays
  lossless on the MIDI-relevant parts.

## 6. Features and milestones

**M0 — skeleton (plays something)**
Workspace, SDL2 window, audio thread, `.score` v1 load/save, GM via rustysynth,
transport (play/stop/loop), piano roll read-only. *Done when a Descent `.score`
from the Python engine plays through the SoundFont.*

**M1 — chips**
POKEY, 2A03, GB APU cores; SID without filter, then filter. Instrument editor
panel (duty, envelope, vibrato, sweep). Per-chip drum kits. Voice meter.
*Done when each preset's demo pattern plays and sounds like the console.*

**M2 — input**
Keyboard mapping (two-row piano: `Z..M` lower octave, `Q..P` upper, `[ ]`
octave shift, `-`/`=` velocity), live record over loop with snap (1/8, 1/16,
triplet, swing %), overdub, step entry in the pattern grid, scale lock, chord
mode (one key = triad/7th in key), metronome, count-in. Undo/redo everywhere.
*Done when Carlos records a two-track loop with drums in under five minutes
without reading docs.*

**M3 — smart assist**
Drum pattern presets per kit (rock, funk, breakbeat, half-time, four-on-floor,
march) and the **Fill** button (writes a one-bar fill before the next section,
style-aware, three variants cycling). Auto-accompaniment: pick a progression
(roman numerals or play the chords), choose a style, get bass + comp/arp + drum
tracks in the current preset, editable afterwards. Harmony helper: key detect,
current chord display, next-chord suggestions, out-of-key notes highlighted,
"snap to chord tones on strong beats" action. Humanize: quantize strength,
swing, velocity shaping, "strict chiptune" button.
*Done when a melody recorded alone can be turned into a full arrangement with
three clicks and still edited note by note.*

**M4 — song structure**
Arrangement strip: sections (intro/A/B/bridge/outro), drag to reorder, repeat
counts, one-click section variation (transpose, invert, thin, octave, add
counter-line), per-section instrument swaps. Song-level loop vs section loop.
*Done when a 2-minute song is arranged from a 4-bar idea.*

**M5 — MCP and MIDI out**
Embedded MCP server (section 7). MIDI export (per-track, GM programs from the
preset mapping, chip effects as CC where sensible: duty→CC70-ish timbre, vib→CC1,
slide→pitch bend). Per-track MIDI-out live to the DOREMiDi/GM synth with
latency compensation (built as: with the synth and the speakers both
playing, the synth waits one audio buffer; alone it plays at once).
Settings persistence. `README.md`, `docs/`, demo songs.
*Done when Claude Code, connected to the running app, can add a counter-melody
to the open song and Carlos hears it without touching the keyboard.*

Order is negotiable; M0→M1→M2 is the critical path. M5's MCP can be pulled
earlier (right after M0) if agent collaboration is wanted during development
itself, which it probably is.

## 7. MCP server

Transport: streamable HTTP, `http://127.0.0.1:7878/mcp`, bearer token printed in
the app and written to `$XDG_RUNTIME_DIR/retromusiclab/mcp.token`. Registered in
Claude Code once:

```
claude mcp add --transport http retromusiclab http://127.0.0.1:7878/mcp
```

Tools (all edits are undoable transactions, visible in the UI history):

| Tool | Purpose |
|---|---|
| `song.get` | Full `.score` v2 text of the open song (or a bar/track range) |
| `song.replace` | Replace the whole song or one `## TRACK`/`## SECTION` block with new `.score` text; validated, returns diagnostics |
| `song.patch` | Add/remove/move notes by `(track, bar:beat, note)` without resending the file |
| `track.add` / `track.set_instrument` | New track, instrument from a preset template or explicit params |
| `instrument.list` / `instrument.set` | Browse presets, edit synth params |
| `transport.play` / `stop` / `loop` / `locate` | Control playback, optionally a bar range |
| `assist.accompany` / `assist.fill` / `assist.harmony` / `assist.quantize` | Same smart actions the UI buttons run |
| `render.preview` | Render a bar range to a short WAV file path for the agent to listen/analyze (offline render; cheap) |
| `export.midi` / `file.save` / `file.open` | Files |
| `ui.selection` | What the user has selected right now (track, bars, notes), so the agent works where they are looking |

Resources: `retromusiclab://song` (live text, subscribable so the agent sees user
edits), `retromusiclab://presets`, `retromusiclab://keyboard-map`.

Collaboration rules: agent edits land as a named undo step and flash the
affected bars in the UI; if the user has unsaved edits in the same bars since
the agent's last `song.get`, `song.replace` of that range is rejected with the
current text so the agent re-bases. No file watching in v1.

## 8. Relationship to the existing Python engine

`/home/carlos/devel/games/retro-music-maker` (profiling, seed-based homage
generation, refine pass) is **not ported**. It keeps living in Python; the bridge
is the `.score` file plus MCP: an agent can run `rmm.py homage ... -o x.score`,
then `file.open` or `song.replace` it into the live app, listen, and edit.
Retro Music Lab's own accompaniment generators (M3) are smaller, real-time, preset-
aware, and written in Rust. If the Python generators prove essential inside the
app later, port the needed pieces then.

## 9. Not in v1

WAV/FLAC export (the engine can do it, the UI will not expose it yet). Chip-
native exports (NSF/SAP/SID/GBS/VGM). MIDI-in. SNES/SPC sampler preset. Plugin
hosting (LV2/VST). Collaboration between two humans. Windows/macOS builds. Snap
packaging (planned right after v1 with the `snapcraft-packaging` skill).

## 10. Risks and how they are handled

- **SID 6581 filter** is the hardest emulation piece. Ship the SID oscillators
  and envelopes first, a simple SVF filter second, revisit accuracy later.
- **Audio latency with keyboard play**: measure SDL2 audio on PipeWire on the RT
  kernel in M0; if above ~10 ms round-trip, switch to `cpal` with the JACK
  backend. Decision point is M0, not later.
- **UI effort in raw SDL2**: that is why egui is layered on top. Piano roll and
  pattern grid are the only fully custom widgets.
- **Format drift between Rust and the Python tools**: a shared conformance corpus
  (`tests/scores/*.score`) that both the Rust crate and the Python skill must
  round-trip, run in CI.
- **Scope creep**: every milestone has a done-when sentence; new ideas go to a
  `BACKLOG.md`, not into the current milestone.

## 11. Open questions (small, can be decided while building)

1. Bundled GM SoundFont: GeneralUser GS (free, ~30 MB) vs a trimmed ~4 MB bank.
   Default proposal: trimmed bank bundled, GeneralUser downloadable in settings.
2. Keyboard layout for non-US keyboards (Carlos's layout?) affects the two-row
   piano mapping. Proposal: map by scancode, show the mapping on screen.
3. Should the MCP server start automatically with the app, or on a toggle?
   Proposal: on by default, localhost only, token-gated.
