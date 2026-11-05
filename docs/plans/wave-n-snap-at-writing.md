# Wave N: what you play is what sounds; snapping happens when notes are written

Written 2026-11-04. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy` and a scratch `XDG_CONFIG_HOME`, never adb,
never the Android repo, no APK build, no sudo, no git push, no `cargo
clean`, decide instead of asking, commit per logical step with the
trailers in that file, append `## Report` here when done). Never open a
real MIDI port.

## Why

Carlos found black keys on the PC keyboard playing white notes. The cause
was Scale lock (`App::scale_lock`, "Scale" in the tools row, Ctrl+K),
which snaps the pitch *before it sounds* (`pitches_for_raw` in
`app/src/lib.rs` ~1164, also used for the pads and MIDI in), and which
`start_jamming()` and the "Stay in key" tutorial step switch on silently.
His design (2026-11-04), verbatim where it matters:

1. "A keyboard/piano is a ground truth. I hit a key and the corresponding
   sound should sound. Always."
2. "If we need to snap the note, we snap it at writing, not at playing.
   That means that we move the block of the note in the track diagram and
   we highlight/hint that we moved it."
3. Two kinds of snap, each its own toggle: **timing** (the user pressed
   earlier or later than the tick; on by default; "a professional player
   could like to delay or play with timings on purpose", hence a toggle)
   and **key** (the note was probably a mistake; off by default). Both
   apply to notes written directly on the track (immediate) and to
   recording, where the snap "should happen immediately after stop
   recording, so it doesn't interrupt or change anything and it is visible
   when it happens".

## What to build

1. **Playing never changes pitch.** `pitches_for_raw` drops the scale
   snap for the keyboard, the pads and MIDI in. Chord mode is unchanged
   (it adds notes, it does not move the pressed one). `scale_lock` goes
   away as a concept.

2. **Two toggles in the tools row** replacing "Scale": `Snap time` (default
   on) and `Snap key` (default off), both remembered in settings
   (`snap_time=`, `snap_key=`, additive keys in `app/src/settings.rs`).
   Ctrl+K toggles Snap key (it was Scale lock); give Snap time a free
   shortcut if one exists, otherwise none. Hover texts say exactly what
   each does and when ("Notes you draw or record move to the Grid value
   when they are written" / "... move to the nearest note of the song key
   when they are written; what you hear while playing never changes").
   Snap key with no song key does nothing and the hint (`app/src/hints.rs`
   ~31) says so.

3. **Recording keeps the raw timing while it runs.** `add_to_take` stores
   the note as played (start and end in song ticks, the repeat map still
   applied, no rounding; a minimum length so the note is visible, 1/64 at
   most). The take is drawn as today, so the player sees exactly what they
   played. Loop passes still commit at every wrap (`poll_recording`),
   unsnapped.

4. **On Stop the recording is snapped, as its own undo step.**
   `end_recording` commits the take, then applies the snap to every note
   recorded since Record was pressed (all passes), on their tracks: with
   Snap time, start and length to the Grid value (take the swing out first
   as `add_to_take` does today, so a late off-beat against a swung song
   lands on the straight grid); with Snap key, pitch to `Key::snap`,
   except on percussion tracks. Snapping is one `doc.edit("snap N
   notes")` after the record step, so one Ctrl+Z gives back the raw take.
   Nothing is edited when nothing moved. Status line, in this shape:
   `Recorded 14 notes into track 1 · 12 moved to 1/16, 3 into A minor (Ctrl+Z undoes the snap)`,
   or `Recorded 14 notes into track 1 (nothing to snap)` when none moved;
   keep the "Nothing recorded" message. When Snap time is off, decide how a
   raw note interacts with the song's swing (playback swings grid off-beats
   again) and write the decision down.

5. **Writing directly on the track snaps immediately.** The roll's
   `AddNote` and a drag's `dt` rounding, Step entry (`step_record`), and
   the Grid view follow Snap time: on, as today; off, the roll places and
   moves notes at the exact pointer tick (grid lines still drawn). With
   Snap key on, a note drawn or stepped outside the key lands on the
   nearest in-key row (drums excluded) and the status bar says
   `C#4 → D4 (Snap key)`. Resizing and the velocity/automation lanes are
   not pitch-related and do not change.

6. **Moved notes are highlighted.** After a snap (record stop, draw, step)
   the roll outlines each moved note in the accent colour and draws a
   faint ghost at its old position, fading out over about 3 s (the roll
   must request repaints while the fade runs; nothing per frame
   afterwards). Put the state in `RollView` (a list of
   `(track, old note, new note, since)`), cleared by any edit that is not
   a snap and by loading a song.

7. **Start jamming and the tutorial.** `start_jamming()` no longer turns
   any snap on. The "Stay in key" step (`app/src/tutorial.rs` ~199) now
   teaches Snap key: what you hear is always what you play; notes you
   record move into the key when you stop, with the highlight; `done` is
   `snap_key`. Tutorial tests (`--tutorial` silent runs, existing tests)
   stay green.

8. **MCP and bridge.** If `app/src/bridge.rs` or `crates/mcp` expose
   scale lock anywhere (`grep -rn scale_lock`), replace it with the two
   snaps, additively.

9. **Tests** (`app/src/state_tests.rs`, `app/src/input_tests.rs`,
   `app/src/usability_tests.rs`, wherever they fit):
   - the black-key probe: with Snap key on and an A minor song, pressing
     the S key sounds C#, never D;
   - recording with Snap time on: the take holds the raw ticks while
     recording, after Stop the notes are on the grid, the undo stack has
     "record" then "snap", one undo restores the raw ticks (update
     `records_quantized_notes_over_the_loop` and
     `records_linearly_without_a_loop`, which assume quantization at
     record time);
   - Snap time off: notes stay where they were played;
   - Snap key on: a recorded C# in A minor becomes D on Stop, drums are
     untouched; an `AddNote` on a C# row lands on D with the status line;
   - both off: nothing is edited after the record step and the status says
     so;
   - the settings round trip for the two keys.

10. **Docs.** `docs/manual.md` (lines ~30, 63, 93, 101, 190, 533: Scale
    lock → the two snaps, what happens on Stop, the highlight, the undo
    step), the F1 list in `app/src/ui.rs` (~1607), the hints, and the
    tutorial text. Not the Android README (other repo).

11. **Silent checks.** `cargo test --workspace`, `cargo clippy --workspace
    --all-targets -- -D warnings`, `cargo build --release -p retromusiclab`,
    the Android lib check and clippy; a `--demo nes --screenshot` at
    `--size 1280x800` and at `--scale 2 --size 1056x660` showing the tools
    row with the two toggles still fitting on one line on the tablet
    geometry (if it does not fit, shorten the labels to `Time` and `Key`
    with a small "Snap" label before them, and say so).

## Decisions already taken

- Sound is never altered by a snap. Snapping is an edit, visible and
  undoable.
- Snap time on by default, Snap key off by default, both persisted.
- Recording snaps once, at Stop, over everything recorded since Record
  was pressed.

## Report

Commits, in order:

1. `app: playing never snaps; Snap time and Snap key apply when notes are
   written` (items 1-9: `pitches_for_raw` without the snap, the two
   toggles and their settings keys, raw takes, the snap at Stop, the
   roll / step / grid entry, the highlight, Start jamming, the tutorial,
   the hint, the F1 list, the tests).
2. `docs: the manual says what you hear is what you press, and how Snap
   time and Snap key work` (item 10; also the skill's SKILL.md line).
3. `app: roll test for Snap time off (click and drag at the pointer, resize
   on the grid) and the fading highlight`.
4. This report.

Tests: app lib tests 110 (103 before). New: `settings` round trip and
defaults of `snap_time` / `snap_key` (old files keep time on, key off);
`input_tests::snap_key_never_changes_what_sounds` (the black-key probe: S
sounds C#3 with Snap key on in A minor, also MIDI in and a finger, and
nothing is written); in `state_tests`
`snap_time_off_keeps_recorded_notes_where_they_were_played` (also the 1/64
minimum and "(nothing to snap)"),
`snap_key_moves_a_recorded_c_sharp_to_d_on_stop_and_leaves_drums_alone`
(also both snaps at once, the status lines, the marks and their expiry),
`both_snaps_off_edit_nothing_after_the_record_step`,
`a_note_drawn_or_stepped_on_a_c_sharp_row_lands_on_d_with_snap_key`
(roll click, drum track untouched, step entry);
`usability_tests::roll_with_snap_time_off_places_and_moves_notes_at_the_pointer`
(egui rig: click and drag at the exact tick, resize still on the grid, the
highlight requests repaints and is gone after 3 s). Updated:
`records_quantized_notes_over_the_loop` (raw in the take and in the
committed pass, grid after Stop, "snap 1 notes" on top, one undo restores
the raw note, the chord check), `records_linearly_without_a_loop`,
`recording_counts_in_quantizes_and_commits_each_loop_pass` ("record" then
"snap 2 notes", status, marks, undo), `recording_takes_the_swing_out_before_quantizing`
(now through `snap_recorded_note`), the hint and Start jamming tests, the
scale pads test. `cargo test --workspace`, clippy `-D warnings`, the
release build, the Android `cargo check` and clippy are green.

Decisions where the brief was open:

- **Swing with Snap time off**: the raw note is stored at the played tick
  (source ticks through the repeat map, no unswing). Playback swing only
  moves a note that sits exactly on an off-beat grid tick, so a raw note
  plays where it was played; one landing exactly on such a tick by chance
  is swung (a few ticks). With Snap time on, Stop unswings start and end
  before rounding, as `add_to_take` did.
- **Chord mode**: the brief said it "does not move the pressed one", but
  `Key::chord` snapped the root. Now the pressed key is the chord's root as
  played, with the third and fifth of the nearest in-key chord above it
  (C# in A minor plays C#-F-A, was D-F-A). In-key keys are unchanged.
- **Shortcut**: Ctrl+T (free) toggles Snap time; Ctrl+K Snap key. Both
  toggles (buttons and keys) set a status line saying what they now do.
- **Recording**: `App::recorded` collects every note committed since
  Record (each loop pass and the final take). Stop computes the snapped
  copy of each; the moved ones are replaced in one `doc.edit("snap N
  notes")` (found first, then replaced, so a note snapped onto another's
  old place is not confused with it). "Recorded N" now counts all passes
  (it counted only the last one, so a stop right after a loop wrap said
  "Nothing recorded"). Statuses: `· 12 moved to 1/16, 3 into A minor`,
  `· 12 moved to 1/16`, `· 3 moved into A minor` (alone it needs the verb),
  `(nothing to snap)`, and `(Snap time and Snap key are off)` when both are
  off. The take while running: start and length as played, at least
  PPQ/16 (a 1/64 note), clipped to the loop end with the loop on.
- **Snap time and loops at Stop**: with the loop on, a snapped end is
  still clipped at the loop end (as before).
- **Writing directly**: roll click and step entry snap time as before when
  on; off, the click starts at the exact tick, a drag moves by the exact
  ticks, step entry writes at the playhead and advances one grid value
  from there. Resizing keeps grid steps either way (the brief said resizing
  does not change). The Grid view is grid rows by nature: Snap time has
  nothing to do there; Snap key applies to its note entry. Moving notes
  by dragging up and down is not snapped to the key (only notes drawn or
  stepped, as the brief lists).
- **Highlight**: only for notes a snap moved. A drawn or stepped note on
  the grid is not highlighted for its time (it was placed there, nothing
  moved); one moved by Snap key is, and the status bar says `C#4 → D4
  (Snap key)` (several: comma-separated). `RollView::marks` holds
  `SnapMark { track, old, new, since }` with the document revision of the
  snap; any other revision (an edit, undo, redo) clears them, as does
  loading a song. The roll draws them for the selected track only, fading
  over 3 s, and requests a repaint every 40 ms only while one is alive.
  Accent colour (`theme::ACCENT`, orange): 2-point outline at the new
  place, faint filled ghost with a thin outline at the old one.
- **Labels**: "Snap time" and "Snap key" fit on one row at 1280x800 and at
  `--scale 2 --size 1056x660` (checked in screenshots), so no short labels.
- **The toggles are buttons** (`Button::selectable`), not `toggle_value`,
  so a click goes through the same `toggle_snap_*` as the keys.
- **Tutorial**: "Stay in key" teaches Snap key (`done` is `snap_key`); the
  Record and Tidy the timing steps now say the recording is snapped on
  Stop and that Quantize is for notes written without it.
- **Other mentions**: the checker's "add 'key: …' so Scale lock…" info
  line and the skill's SKILL.md now say Snap key; `theory.rs` doc comment.
  SCOPE.md (a history of scope) still says scale lock; left alone.

Left out:

- MCP and bridge: nothing exposed scale lock (`grep` found only the key's
  scale notes in `bridge.rs`), so nothing was added.
- No screenshot of the highlight: it needs a recording or a click, which
  the `--screenshot` runs cannot do; the egui rig test draws it.
- No APK (per the rules).

What the brief got wrong about the code:

- Chord mode did move the pressed key (see above).
- The tutorial's anchors check only looks at `## ` headings, so the new
  manual section is `## Snapping`, not a subsection of Recording.
- The status "Recorded N notes" counted only the last pass, not the whole
  recording.

Silent checks (scratch `XDG_CONFIG_HOME`, `SDL_AUDIODRIVER=dummy`,
`--no-mcp`): `--demo nes --size 1280x800 --screenshot` and `--scale 2
--size 1056x660` show "Grid 1/16 · Step · Snap time (lit) · Snap key ·
Chord | Roll Grid Follow" on one row; `--tutorial melody` runs; the
settings file written by the runs has `snap_time=1` and `snap_key=0`.

What to try:

- Open an A minor song, turn Snap key on (Ctrl+K) and play S, the black
  key: you hear C#, not D. Turn it off and on: the status bar says what it
  does.
- Record a few notes a bit off the beat (Snap time on): while recording
  the yellow notes sit exactly where you played; press Stop and they jump
  onto the grid, outlined in orange with a faint ghost where they were,
  fading in about 3 s. The status bar says how many moved. Ctrl+Z once:
  your raw timing is back; again: the take is gone.
- Same with Snap key on and a wrong note or two: they move into the key on
  Stop; the drum track never changes.
- Turn Snap time off (Ctrl+T): click in the roll between grid lines, the
  note starts right there; drag it a little, it moves a little. Record
  with it off: nothing moves on Stop.
- Snap key on, click on a C# row in the roll: the note lands on D and the
  status bar says `C#4 → D4 (Snap key)`. Step entry (Ctrl+E) does the same.
- Start jamming: neither snap is turned on for you; every key sounds as
  pressed. Restart the app: both toggles are as you left them.
- On the tablet: the two toggles fit in the tools row; recording with the
  on-screen piano snaps on Stop the same way.
