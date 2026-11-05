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
