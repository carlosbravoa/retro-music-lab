# Wave A: song building

Rules: `docs/plans/overnight-roadmap.md`. Goal: a 2-minute song arranged from
a 4-bar idea without leaving the app, using the tricks every chiptune uses.
Do the items in order; land the `crates/score` change of an item before its
UI. Orientation: `Song` in `crates/score/src/model.rs` (`tempos`,
`time_sig`, `swing`, `sections`, tracks with `attrs`), `Playable::from_song`
in `crates/engine/src/playable.rs` (what the sequencer plays), the roll in
`app/src/roll.rs`, sections in `app/src/arrange_ui.rs`, the Song tab in
`app/src/ui.rs`, the checker in `crates/engine/src/check.rs`, WAV rendering
in `app/src/render.rs`.

## Item 1: tempo markers in the UI

The format has `## TEMPO bar:beat N bpm` and `Song.tempos`; nothing in the UI
places one. Add: right-click (long-press on touch) the bar header of the roll
and grid → "Tempo change here…" (DragValue bpm, Remove); markers drawn as a
small flag with the bpm in the bar header; a "Tempo" list in the Song tab
(position, bpm, edit, remove). Changes are undoable edits with labels like
`"tempo 170 at bar 13"`. Time signature changes: only if bar arithmetic is
already centralized in one place (`ticks_per_bar`); if it is spread across
the app, keep the signature song-level and say so in the report.
Tests: tempo edits round-trip through the writer; the sequencer honours a
mid-song change (an existing test probably covers playback; add one if not).

## Item 2: echo tracks

Track attributes `echo=<beats>` (delay as a beat fraction, e.g. `0.75`),
`echo_vol=<percent of the source velocity>` (default 50) and `echo_n=<repeats>`
(default 1). Non-destructive: `Playable::from_song` adds the echo notes (each
repeat quieter by the same factor, clipped to the song end) to the track's
event list so playback and the voice meter see them. The MIDI exporter writes
them as real notes. Track context menu and Track tab: "Echo…" (beats, volume,
repeats) and "Freeze echo to notes" (writes the notes into the track, clears
the attributes, one undo step). The checker counts echo notes in the voice
overflow pass. The roll draws echo notes faintly (hatched or 40% alpha) on
the track, not selectable. Tests: expansion count and velocities; freeze
equals the expansion; writer keeps the attributes.

## Item 3: volume automation lane

New block, one per track and parameter:

```
## AUTOMATION track=0 param=volume
001:01.00  100
005:01.00  60
009:01.00  100
```

Values 0–100, linear interpolation between points, flat before the first and
after the last. `Song.automation: Vec<Automation { track, param, points }>`;
parameters today: `volume` only (pan if the GM path can do it cheaply, see
`r.pan` in the sequencer; chips have no pan, say so). Playback: the Playable
carries the per-track point list; the sequencer evaluates the gain once per
block for each track (no allocation) and multiplies it into the per-track
`gain`. The exporter writes CC7 at each point for MIDI. UI: a lane under the
velocity lane, toggled by a "Vol" button next to the lane header (View menu
too); click adds a point, drag moves it, right-click or long-press removes,
double-click the lane clears. Undo labels `"volume point"`. Tests:
interpolation at edges and between points; parse/write round trip.

## Item 4: per-section instrument swaps

`## SECTION "B" bars=5-12 inst=0:2,1:3` where each pair is
`track index:instrument id`. `Section.instruments: Vec<(u32,u32)>`.
Playback: the Playable resolves each note's instrument by its start bar's
section (sections may not overlap; the first match wins). The voice meter and
the checker see the per-section instrument. UI: in the Arrange panel each
section row gets a "Sounds…" menu listing the tracks with a combo of the
song's instruments plus "(track default)". Tests: a note in B plays the
override, a note outside plays the track instrument; round trip.

## Item 5: section transpose and modulate

Non-destructive `## SECTION ... transpose=+2` (`Section.transpose: i8`),
applied at playback to melodic tracks only (not `channel=9`, not kits). The
roll draws transposed sections with a small `+2` badge in the bar header.
Destructive action in the Arrange panel: "Modulate to key…" picks a target
key and rewrites the section's melodic notes diatonically using
`crates/engine/src/theory.rs` (one undo step `"modulate B to G major"`), and
"Transpose section ±12/±1" as plain semitone shifts. Tests: playback pitch of
a transposed section; modulate maps C major I–IV–V to G major correctly.

## Item 6: song-level swing actually plays

`Song.swing` is parsed and written but `grep swing crates/engine` finds no
playback use: it is not applied. Apply it in `Playable::from_song` to
off-beat grid units (the second half of each beat division at the song
`grid`, shifted late by `swing% × half a grid unit`), to recorded notes when
quantizing (recording honours the song swing), and show it as a slider in
the Song tab (0–60%). The Vary menu's per-selection swing stays. Tests:
expansion shifts off-beats only; 0% changes nothing.

## Item 7: "Check song" panel

Surface `engine::check::check` in the app: a dock section (use
`app/src/dock.rs` like Channels) under View > Check song, listing every
finding with its level icon, text, and a "Go" that selects the track, seeks
or reveals the tick (`roll.reveal`) and selects the notes involved when the
finding carries them. Re-run on every document change (cache by the undo
step counter, not per frame). Status bar shows `✓` or `N warnings` as a
button that opens the section. Tests: a finding's jump target.

## Item 8: ghost notes

View > Ghost notes (on by default on both platforms, setting persisted):
the roll draws the other tracks' notes at low alpha behind the current
track's notes, not selectable, drum tracks excluded when the current track is
melodic and vice versa. Setting `show_ghosts` in `app/src/settings.rs`.

## Item 9: WAV export in the UI

File > Export WAV… (desktop `rfd` save dialog; Android in-app browser like
Export MIDI) renders the song with `render::render_song` on a worker thread
with a progress line in the status bar, writes 16-bit stereo-or-mono as the
engine produces, and reports peak in the status bar. FLAC only if a pure Rust
encoder crate builds for Android without C; otherwise WAV only, say so.

## Item 10: docs

`README.md`, F1 help, `docs/score-format-v2.md`, the skill (SKILL.md +
format copy + one new example song that uses tempo changes, echo, automation,
a section swap and a transposed section; it must pass `--check`), MCP docs if
a tool grew, Android README for the touch gestures (long-press bar header,
lane editing). Then the report under `## Report` here.
