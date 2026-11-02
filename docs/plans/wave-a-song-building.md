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

## Report

Commits, in order (main, on top of 20cf21d):

- `36811fb` tempo: place, edit and remove tempo changes from the roll, grid and Song tab
- `e29a7d2` echo: track echo as delayed, quieter copies of every note
- `b9622b5` automation: a volume lane per track, in the format, playback and the roll
- `56c0c3f` sections: swap a track's sound inside a section
- `9b705e3` sections: play a section transposed, or modulate its notes to another key
- `3728e2d` swing: the song's swing plays, and recording takes it out again
- `60d980b` check: a Check song panel with Go buttons, and the verdict in the status bar
- `bd775d1` roll: ghost notes can be turned off, and drums only ghost behind drums
- `95a2d6a` export: WAV export renders on a worker thread with progress in the status bar
- `1504cb0` roll: the velocity and volume lanes shrink when the roll is short (a fix to item 3, found on the tablet-proportion screenshot)
- `e6476f6` docs: README and the skill cover song building, with an example song
- chipsmith-android `00e40c6` docs: touch gestures for song building

Every commit passed `cargo test --workspace`, clippy `-D warnings`, `cargo
build --release` and the Android `cargo check` + clippy. `./gradlew
assembleRelease -q` builds (APK not installed). All six skill examples pass
`--check`.

### Left out, and why

- **FLAC export**: no pure-Rust FLAC encoder is in the local cargo cache and
  this run does not fetch crates. WAV only.
- **Pan automation**: GM pan is sent once per song load (CC10 in
  `set_song`); a lane would need per-block CC10 on the GM path. Chips have no
  pan. `param=volume` is the only parameter; the checker warns on others.
- **Time signature changes**: bar arithmetic is one song-level
  `ticks_per_bar()` used throughout the app (roll, grid, sections, clipboard,
  arrange). The signature stays song-level.
- **Automation and section reorder**: inserting, deleting and duplicating
  bars move or copy volume points, and so do track moves and deletes.
  Reordering sections (`< >` in the strip) does not move points.

### Decisions where the brief was open

- **Volume automation is read at each note's start**, not once per block. It
  scales the velocity together with the track volume. Chip voices have no
  continuous level, so a held note keeps its level. This is still
  allocation-free (`Automation::value_at` is a binary search). The MIDI
  export writes CC7 at each point, plus a step every sixteenth along ramps.
- **One expansion module.** `score::expand::sounding_notes` applies echo,
  section sound swaps, section transpose and swing. Playback, the MIDI
  export and the checker all read it, so the exported MIDI is what you hear
  (echoes, transposed pitches and swung timing included).
- **Echo**: `echo_vol` defaults to 50 and `echo_n` to 1; at most 16 repeats.
  A repeat is dropped once its velocity rounds below 1 or it starts past the
  song end, and a repeat that runs past the end is cut there. Echoes keep
  the effects, the section sound and the transpose of their written note.
  Echo controls live in the Sound tab under "Track effects" (there is no
  Track tab) and in the track row's right-click menu.
- **Section sound swaps**: a chip sound can stand in on any track. A
  SoundFont sound only works on a GM melodic track, where it changes the
  channel's program; the sequencer tracks the program per channel and
  restores it after the section. Any other swap keeps the track's sound and
  the checker warns. Swapped notes count against the swapped chip's voices.
- **Section Key… menu** also holds the non-destructive `transpose=`
  (− / value / +), next to Modulate to… (24 keys) and ±1 / ±12. Modulate
  moves notes from the song key, or the detected key when none is set. The
  tonic moves by the nearest interval (−6..+5), and scales of different
  sizes move chromatically.
- **Swing** moves only notes that start exactly on the second grid unit of
  a pair. It uses the song's `grid` (sixteenths unless the file says
  otherwise); the app has no control for `grid`. A note end on an off-beat
  moves too. Recording undoes the swing with the inverse warp before
  quantizing. The Song tab slider is 0–60 %; files with more still play.
- **Tempo menu**: the bar-header menu has the bpm field inline with −5 / +5
  and Set / Remove, instead of a submenu. The Song tab list commits a
  dragged bpm when the drag ends, so each change is one labelled step. A
  right-click on a grid bar row (its position label) opens the same menu.
- **Check song**: errors are listed first. A finding about a sound jumps to
  the first track that uses it and opens the Sound tab. The panel's open
  state is saved as `show_check`, and ghost notes as `show_ghosts`. The
  volume lane's state is saved as `volume_lane`.

### What the brief got wrong about the code

- It is `Playable::new`, not `Playable::from_song`.
- The roll already drew every other track as faint ghost notes. Item 8 was
  only a toggle plus the drums/melodic filter.
- File > Export > WAV audio already existed, but it rendered on the UI
  thread. Item 9 moved it to a worker.
- The Song tab already had a swing slider (0–100, "file"); only playback was
  missing.
- There is no Track tab; per-track settings live in the Sound tab.
- The grid has no bar header; its bar rows' position labels serve instead.
- The SECTION parser rejected unknown attributes. `inst=` and `transpose=`
  had to be taught to it, so builds from before this wave refuse files that
  use them. An older build also fails on `## AUTOMATION`: it ignores the
  block line, then reads the point lines as broken note lines. Additive, but
  not forward compatible.
- The roadmap says unknown blocks are "preserved on round trip". The parser
  ignores them and the writer drops them; this wave did not change that.

### What to try (desktop and tablet)

1. Open `skills/chipsmith-score/examples/song-building.score` and play it.
   You should hear the drum fade-in, the lead echo, a brighter lead in B,
   and C a step higher at 150 bpm. The orange "150 bpm" flag and the "+2"
   badge are in the roll header.
2. Right-click (tablet: long-press) a bar number → Tempo change here; check
   that Song tab > Tempo lists it and that undo says "tempo N at bar M".
3. Lead track → Sound tab → Echo 1/8.; the echoes are faint outlines in the
   roll. Then Freeze echo to notes, and undo.
4. Vol (left of the velocity lane): add, drag, remove (long-press) and clear
   (double-tap) points, and listen to a fade.
5. Tap a section in the strip → Sounds… (pick another sound for the lead),
   then Key… (+2 transpose; Modulate to G major on a C-major song).
6. Song tab swing at 40 %, record a hi-hat line over the loop, and check
   that it lands on the grid.
7. Make an out-of-key note: the status bar says "1 warning"; tap it, then
   Go, and the note is selected. On the tablet, with the pads and the check
   panel both open, the roll gets small: collapse a panel.
8. File > Export > WAV audio: the status bar counts percent, then shows the
   length and peak.
9. View > Ghost notes off and on, with a drum track selected and with the
   lead selected.
