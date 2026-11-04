# Wave L: the roll's mouse editing works as documented

Written 2026-11-04. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy`, never adb, never the Android repo, no
sudo, no git push, no `cargo clean`, decide instead of asking, commit per
logical step with the trailers in that file, append `## Report` here when
done). Never open a real MIDI port (no `--midi-out`, no `MidiOut::open`).

## Why

Carlos tested the desktop app (2026-11-04) and found: there is no way to
resize a note with the mouse; notes selected with the box cannot be moved
together; Ctrl+click does not add to the selection; Ctrl+wheel does not
zoom the roll the way the tablet's pinch does. The F1 list and the manual
say all of this works. The root cause of the first two is in
`app/src/roll.rs` around "mouse: drag": the hit test at `drag_started()`
uses `interact_pointer_pos()`, which is where the pointer is *after* egui's
drag threshold (6 points), not where the button went down. A grab on a
note's right edge moved to the right is already outside the note, and a
vertical grab has already left its 10-point row, so the drag becomes a
selection box instead of a resize or a move. The box then replaces the
selection, which is why the box-selected notes never move together.

## What to build

1. **Hit-test at the press origin.** At drag start use
   `ui.input(|i| i.pointer.press_origin())` (fall back to the interact
   position) for the note hit test, the edge test and the lane tests
   (automation points and velocity), so a drag that starts on a note moves
   it, one that starts on its right edge resizes it, and one that starts on
   a selected note keeps the selection and moves or resizes every selected
   note (the actions `MoveSelected` / `ResizeSelected` already apply to the
   whole selection). The edge zone: the right 6 points of the note, but
   never more than half the note's drawn width, so a 16th at the default
   zoom can still be moved. Dragging past the left edge of the roll or
   above a note's row keeps the drag kind that was decided at the start.
   The drag preview (the outlined notes drawn while dragging) must follow
   the same kind.

2. **Ctrl+click toggles a note in the selection**, like Shift+click does
   today (keep Shift). A Ctrl+drag that starts on a note that is not yet
   selected adds it and moves the whole selection; a plain drag on an
   unselected note replaces the selection as today. Ctrl+click on empty
   space does not add a note (Ctrl is reserved for selection).

3. **Ctrl+wheel zooms time about the pointer**, as the pinch does on the
   tablet (`zoom_time(f, anchor_x)` exists; the current Ctrl+wheel branch
   scales `px_per_beat` without an anchor, so the view jumps). One wheel
   notch is a fixed factor of about 1.15 (SDL reports a notch as an 8-point
   `MouseWheel` and egui turns Ctrl+wheel into `zoom_delta`; measure what
   egui gives for one notch and derive the factor from it so that one
   notch is one step, not several). Ctrl+Shift+wheel keeps zooming the
   rows, also about the pointer. Plain wheel scrolls pitch, Shift+wheel
   scrolls time, as today. The same anchored behaviour for a trackpad
   pinch on the desktop (`zoom_delta` without Ctrl).

4. **Box selection then move/resize.** After a selection box, a drag on
   any of the selected notes moves them all; a drag on the right edge of
   one of them lengthens them all. The status bar hint while hovering a
   selected note says so ("drag moves the N selected notes · edge drag
   resizes them").

5. **Tests through egui.** `app/src/usability_tests.rs` builds an
   `egui::Context` (line ~250): drive the roll with `RawInput` pointer
   events (press on a note's right edge, move 12 points right, release)
   and assert the `RollAction`; the same for a vertical move of a short
   note, for a box then a move of two notes, for Ctrl+click toggling, and
   for a Ctrl+wheel notch (`px_per_beat` changes by the factor and the tick
   under the pointer stays put). Every one of these fails on the code as
   it is today except the Ctrl+wheel factor; make sure they do before the
   fix.

6. **Docs.** The F1 list in `app/src/ui.rs`, `docs/manual.md` and the
   tutorial text if it mentions dragging (`app/src/tutorial.rs`). Touch
   behaviour (long press, Select toggle, pinch) must not change; run the
   tablet geometry screenshot (`--scale 2 --size 1056x660`) once to check
   the roll still draws.

## Report

(append here)
