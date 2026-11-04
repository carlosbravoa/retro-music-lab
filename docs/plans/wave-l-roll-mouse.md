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

Commits, in order:

1. `roll: a drag is decided where the button went down, ...` (items 1, 2, 4
   and the four drag tests of item 5).
2. `roll: Ctrl+wheel zooms time about the pointer, 1.15 a notch, ...`
   (item 3 and its test).
3. `docs: the F1 list, the manual and the editing tutorial ...` (item 6).
4. This report.

Tests first: the five roll tests in `app/src/usability_tests.rs`
(`roll_drag_on_a_notes_right_edge_resizes_it`,
`roll_vertical_drag_moves_a_short_note`,
`roll_box_then_drag_moves_and_resizes_every_selected_note`,
`roll_ctrl_click_toggles_and_ctrl_drag_adds_then_moves`,
`roll_ctrl_wheel_notch_zooms_time_about_the_pointer`) were written against
the old roll and all five failed (the wheel one too: one notch scaled time
by 1.0408, unanchored). They drive `RollView::show` in a bare
`egui::Context` (a `CentralPanel` with no frame, 1000x600) with
`PointerMoved` / `PointerButton` / `MouseWheel` events, moving in 4-point
steps as a real mouse does, so the drag threshold is crossed between
frames. The app crate now has 95 lib tests (90 before, 5 new; a hover
assertion was also added to `hints_follow_the_state`); `cargo test --workspace`, clippy with
`-D warnings` and the release build are green.

Decisions where the brief was open:

- The press position is `pointer.press_origin()` (falling back to
  `interact_pointer_pos()`), taken once per frame and used at drag start for
  the note / edge hit test, the pan / key column / header test, the
  automation lane hit test and the velocity lane test. The `Drag` origin is
  the press origin too, so a move or resize counts the first 6 points
  (before, a 24-point drag moved only 16-18 points' worth).
- Edge zone: `min(6, drawn width / 2)` points from the right end.
- A drag that starts in the velocity lane now keeps setting velocities
  until release even if the pointer leaves the lane (new `vel_drag` flag);
  before, the lane only reacted while the pointer was inside it, and a note
  drag that wandered into the lane stopped updating. A note drag that
  wanders into an automation lane also keeps going now (the lane's click
  handling requires no roll drag in progress).
- Shift+drag on an unselected note adds it like Ctrl+drag, to match
  Shift+click (which already toggled).
- Ctrl+click on empty space does nothing (no note, selection kept).
- Ctrl+wheel: egui 0.33.3 turns a Ctrl+wheel event into
  `zoom_factor_delta *= exp(scroll_zoom_speed * delta)` with
  `scroll_zoom_speed = 1/200`; egui_sdl2_gl 0.33.2 reports a notch as an
  8-point `MouseWheel` (`unit: Point`), and 8 points is not "smooth", so egui
  spreads exp(0.04) = 1.0408 over several frames. Rather than rescale that
  smeared value, the roll reads the raw `MouseWheel` events with Ctrl
  (`ctrl || command`) itself: points / 8 is the notch count (a `Line` or
  `Page` unit counts as one notch per unit), and time scales by
  `WHEEL_ZOOM_STEP.powf(notches)` with `WHEEL_ZOOM_STEP = 1.15` through
  `zoom_time(f, pointer_x)` in the frame of the event. Ctrl+Shift goes to
  `zoom_rows` the same way. A small-delta trackpad scroll with Ctrl zooms
  proportionally (2 points = a quarter step). `Event::Zoom` (a desktop
  trackpad pinch, where the backend sends one) scales time by its factor
  about the pointer. `i.zoom_delta()` is no longer read on the mouse path;
  the touch pinch path (two fingers, `multi_touch()`) is unchanged.
- Status bar hint: `RollView::hover_selected` is set while the pointer
  rests on a selected note (desktop only); the hint reads "Drag moves the N
  selected notes · edge drag resizes them" ("the selected note · ... it"
  for one), and wins over the general "N notes: drag to move, ..." hint.

Left out:

- No real-mouse end-to-end run (xdotool on a live window): the egui-driven
  tests cover the input path down to the `RollAction`, and the brief did not
  ask for it.
- View > Zoom in / Zoom out (menu buttons) still scale `px_per_beat`
  without an anchor; they are buttons, there is no pointer to anchor to.
- The pan drag still starts from egui's drag threshold (`drag_delta`), as
  before, so touch panning feels exactly as it did.

What the brief got wrong about the code:

- "Every one fails except the Ctrl+wheel factor": the wheel test failed
  too, because with Ctrl held egui reports no `smooth_scroll_delta` at all,
  so the old `ctrl && scroll.y != 0.0` branch never ran; only the generic
  `zoom != 1.0` branch scaled time, by 1.0408 a notch, smeared over frames
  and unanchored.
- The box-then-move failure also needed a vertical component: a purely
  horizontal drag from the middle of a wide note stayed inside the note
  after the threshold and already moved the selection (but measured from
  the late origin, so 6 points short).

Screens: `--size 1280x800` and `--scale 2 --size 1056x660` both draw the
roll as before (desktop builds; the touch paths are only reachable on
Android).

What to try with the mouse:

- Grab a note's right end (cursor turns ↔) and drag right or left: it
  resizes, even with a fast flick. Grab a 16th in its left half and drag up
  or down a row or two: it moves.
- Draw a box over a few notes, then drag one of them (diagonally too): they
  all move; drag one's right edge: they all resize. Hover one: the status
  bar says so.
- Click a note, Ctrl+click two more, Ctrl+click one again (it drops out);
  Ctrl+click empty space (no note appears). Ctrl+drag an unselected note:
  it joins and the whole selection moves.
- Ctrl+wheel over a bar line: one notch zooms by 15 % and the bar line
  stays under the pointer; Ctrl+Shift+wheel does the rows about the pointer.
- Start a drag in the velocity lane and leave the lane upward: the
  velocities keep following.
