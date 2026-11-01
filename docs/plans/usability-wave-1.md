# Usability wave 1: editing basics (UI only)

Written 2026-11-01. Implementation brief for an agent working in
`/home/carlos/extended/devel/retro-music-maker` (Rust workspace, SDL2 + egui
app in `app/`). Read `README.md`, `SCOPE.md` and `app/src/lib.rs` (the `App`
struct and its `impl`) before starting.

## Ground rules

- **Scope is the `app/` crate.** The only file outside it you may touch is
  `crates/engine/src/document.rs` (UI-side undo document, not the audio
  path), and only to add the accessors listed in item 4. Do not change
  `crates/chips`, `crates/score`, `crates/sf2`, `crates/mcp`, or
  `crates/engine/src/{sequencer,playable,assist,arrange,theory,check,presets}.rs`.
  You may *call* anything in those crates.
- **The audio thread is off limits.** Nothing here adds engine `Command`s or
  changes what the callback does.
- **Android must keep compiling and behaving.** `app/` is also linked by
  `../chipsmith-android`. Every new interaction needs a touch answer, decided
  by `crate::platform::touch_first()`, and no desktop-only crate may be pulled
  in unconditionally (see how `rfd` is gated in `ui.rs`). You cannot build the
  APK here; keep the Android branches simple and obviously correct.
- **Match the house style.** Long lines are fine (there is no rustfmt.toml;
  the code is formatted with `cargo fmt` defaults but with wide lines, so do
  not reflow existing code). Doc comments on every new pub item and module.
  Undo labels are short lowercase phrases (`"paste 12 notes"`).
- **Every item ends with:** `cargo test --workspace`, `cargo clippy --workspace
  --all-targets -- -D warnings` clean, `cargo build --release` succeeds, and
  one commit. Commit messages follow the repo style: `area: what changed` in
  lowercase, a blank line, a few sentences of why. End each commit message
  with these two lines exactly:

  ```
  Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_018TWASZemamQ87AcjiEVTWw
  ```

- **Tests.** `app/src/lib.rs` already has a `#[cfg(test)] mod tests` that
  drives `App` without an audio device (`engine::create(48000, 256, None)`,
  `App::new(handle, "none".into())`, `app.load_song(engine::presets::new_song("nes"), None, String::new())`).
  Add tests there (or in a new `app/src/tests.rs` module if the file gets
  crowded) for every pure or state-level behaviour listed under "Tests" in
  each item. UI drawing is not unit-tested; keep logic out of `show()` so it
  can be.
- **Do the items in order.** Each is independently shippable. If an item turns
  out to need an engine change, stop that item, leave a note in the final
  report, and continue with the next.
- **Final report.** When done, reply with: the list of commits, anything left
  out and why, and anything you noticed that the plan got wrong about the
  code. Do not pad it.

## How the pieces fit today (orientation)

- `App` (`lib.rs`) owns `doc: Document` (song + undo), `roll: RollView`,
  `grid: GridView`, `selected: Option<usize>` (track index), `quant`,
  `status_line`, `settings`, `keymap` (PC keys: `octave`, `velocity`).
- `RollView::show` (`roll.rs`) is one big function: input handling first,
  then drawing. It returns a `RollAction` that `ui.rs` (around line 630)
  turns into `doc.edit(...)` calls. `roll.selection: HashSet<usize>` holds
  note indices into the selected track; every edit re-sorts notes
  (`Document::edit` calls `song.sort_all()`), so after an edit the selection
  must be rebuilt by matching notes (see `move_selected` for the pattern).
- Drag on empty roll space currently pans (`DragKind::Pan`); drag on a note
  moves, drag on its right edge resizes. Other tracks are already drawn as
  faint ghost notes.
- Keyboard shortcuts live in `App::key_down` (`lib.rs`). egui gets key events
  only when `wants_keyboard_input()` (text fields) is true; otherwise SDL
  events go to `key_down`.
- Menus and the transport bar are in `ui.rs` (`show()`); the welcome screen
  is `App::welcome`; the F1 help list is `help_window`.
- `settings.rs` is a flat `key=value` file; add a field in the struct, in
  `load()` and in `save()`.
- `tutorial.rs` has text that mentions the current interactions; update it
  where an item changes them.

## Item 1: clipboard (Ctrl+C / Ctrl+X / Ctrl+V)

Today there is no clipboard at all. Add one.

**Model.** New module `app/src/clipboard.rs`:

```rust
/// Notes copied from one track, stored relative to the start of the bar that
/// held the earliest note, so a paste lands on the same beat of another bar.
pub struct Clip {
    pub notes: Vec<Note>,        // starts are relative to `anchor_bar_start`
    pub span_ticks: Tick,        // whole bars covered, rounded up (>= 1 bar)
    pub percussion: bool,        // source track was a drum track
}
```

Functions (pure, tested): `Clip::from_notes(song, notes: &[Note]) -> Option<Clip>`,
`Clip::paste_at(&self, anchor: Tick) -> Vec<Note>` (anchor is a bar start),
`Clip::as_score_lines(&self, song) -> String` (one `.score` note line per
note using `score::write::fmt_pos` and `fmt_beats`, with positions rebased
to bar 1, so the text is pasteable into a `.score` file or readable by an
agent).

**App state.** `App.clip: Option<Clip>`. Also push `as_score_lines` to the
system clipboard through `ctx.copy_text(..)` at copy time (egui has this on
all platforms; nothing to gate).

**Operations on `App`:**
- `copy_selection()`: roll view, selected track, `roll.selection` non-empty.
  Status: `Copied 12 notes (Ctrl+V pastes at the playhead bar)`. Nothing
  selected: status `Select notes first (drag a box or Shift+click)`.
- `cut_selection()`: copy, then the existing delete path, one undo step
  labelled `cut N notes`.
- `paste(anchor: Option<Tick>)`: target is the selected track. Anchor
  default: start of the bar containing the playhead (`song.tick_of_bar(bar)`
  from `song.bar_beat(pos)`); when the roll was right-clicked on empty space,
  the context menu's "Paste here" passes the start of that bar. Paste never
  merges or deletes existing notes. After the edit, the pasted notes become
  the selection (rebuild by matching, as `move_selected` does). Pasting a
  melodic clip onto a drum track or vice versa is allowed; status says so
  (`Pasted 12 notes into Drums (pitches kept)`). If `clip` is None, status
  `Nothing to paste`.
- Grid view: Ctrl+C copies the notes of the cursor cell, Ctrl+V pastes the
  clip with the cursor tick as anchor (not bar-aligned; the clip's offset is
  from its first note here). Keep this small; if it complicates the model,
  make grid paste bar-aligned too and say so.

**Wiring.**
- `key_down`: `Ctrl+C`, `Ctrl+X`, `Ctrl+V`. Also `Ctrl+Shift+V` = paste at
  the start of the bar after the last note of the selected track ("append"),
  useful for building a song by repetition.
- Edit menu: Cut / Copy / Paste / Paste at end, with shortcut labels through
  the `sc()` helper, disabled when not applicable.
- Roll context menu (`roll.rs`, the `secondary_clicked() || long_touched()`
  block): when the click is on empty space, open a smaller menu with
  "Paste here" (if a clip exists) and "Select all in this bar". When on a
  note, add Cut / Copy at the top of the existing menu. This gives touch
  users the whole feature through long-press.
- Status bar selection hint (`ui.rs`, the `notes selected` label): mention
  Ctrl+C.

**Tests.** `Clip::from_notes` rebases to the bar start and computes span;
`paste_at` shifts correctly across bars; copy then paste at a later bar
produces notes at the same beat offsets; cut is one undo step and undo
restores the notes; paste onto another track keeps pitches;
`as_score_lines` output round-trips through `score::parse` note-line parsing
if a public parser for a single line exists (if not, assert the text shape
instead).

## Item 2: marquee selection in the roll

**Desktop.** Left-drag on empty roll space draws a selection rectangle and,
on release, selects every note of the selected track that intersects it
(any overlap in time and the pitch row inside the rectangle). Shift held at
drag start adds to the selection; Ctrl held toggles. Panning moves to
middle-drag and to Alt+left-drag (egui `modifiers.alt`), and wheel /
Shift+wheel keep working as before. Update the module doc comment at the top
of `roll.rs`.

**Touch (`touch_first()`).** One-finger drag on empty space keeps panning
(unchanged). Add a `Select` toggle button in the roll header area (draw it
as a small selectable button at the right end of the bar header; `RollView`
gets a `pub select_mode: bool`). While on, one-finger drag draws the
marquee. The toggle is also useful with a mouse, so show it on desktop too.

**Implementation.** New `DragKind::Marquee`; store the origin and current
pointer in `Drag` (add a `cur: Pos2` field or reuse `origin` plus
`resp.interact_pointer_pos()`). Draw the rectangle as a translucent
`ACCENT` fill with a 1 px stroke, on top of notes. Selection happens in
`drag_stopped()`. Put the hit test in a pure function
`fn notes_in_rect(notes: &[Note], t0: Tick, t1: Tick, p_lo: u8, p_hi: u8) -> Vec<usize>`
so it is testable. Clamp the time range at 0.

Also: `Esc` currently sends `Command::Panic` (all notes off). Keep that, but
additionally clear the roll selection when nothing is sounding (held is
empty). Mention in F1 help.

**Tests.** `notes_in_rect` with notes partially overlapping the rectangle in
time, notes fully outside, pitch boundaries inclusive on both ends.

## Item 3: in-key row shading

When the song has a key (`App::key()` returns `Some`) and the selected track
is not percussion, tint the roll rows whose pitch class is in the scale.
Use `engine::theory::Key` (check what it exposes for scale membership; `assist`
already computes out-of-key notes, so a helper exists or is one line away).
Tonic rows get a slightly stronger tint. Keep the black/white alternation
visible underneath (blend a low-alpha `ACCENT_2` over the existing greys,
roughly alpha 18 for scale tones and 34 for the tonic; tune by eye).

Add `View > Shade scale rows` (checkbox), default on, persisted as
`key_rows` in `settings.rs`. Pass the flag and the key into `RollView::show`
(add fields on `RollView` set by the caller each frame rather than more
arguments; the function already has too many).

Also tint the key column labels: the tonic's name is drawn on every C row
today (`p % 12 == 0`); additionally draw the tonic's name on tonic rows when
the key is set, so the user sees "A" markers in A minor.

**Tests.** A pure `fn in_scale(key: &Key, pitch: u8) -> bool` and
`fn is_tonic(...)` (or whatever `theory` already offers) checked for A minor
and C major.

## Item 4: undo history

Make undo visible and jumpable.

- `document.rs` (the one allowed engine file): add `pub fn redo_labels(&self) -> impl Iterator<Item=&str>`
  (most recent first) and `pub fn undo_n(&mut self, n: usize) -> Option<String>` /
  `pub fn redo_n(&mut self, n: usize) -> Option<String>` that step n times
  and return the last label. No other changes.
- `Edit > History` submenu: up to 20 undo entries (most recent first, each
  labelled `↶ paste 12 notes`), a separator, then up to 10 redo entries
  (`↷ ...`). Clicking an undo entry at position k undoes k+1 steps; a redo
  entry at position k redoes k+1 steps. Status shows `Undid 3 steps to
  before "paste 12 notes"`.
- The Undo / Redo menu items already show the label of the next step; keep
  that.
- Agent edits arrive labelled with the MCP tool name (see `bridge.rs`); make
  sure the label is prefixed `agent: ` if it is not already, so the history
  distinguishes them. Check what `bridge.rs` passes before changing anything.

**Tests.** `undo_n(3)` after five edits leaves two undo entries and three
redo entries; `redo_labels` order.

## Item 5: contextual hint bar

The status line (`App.status_line`) is overwritten by events and otherwise
sits there forever. Make it two-layered: event messages show for a while,
then a context-dependent hint takes over.

- Add `App.status_set_at: Instant`, updated by a new `pub fn set_status(&mut self, msg: impl Into<String>)`.
  Replace every `self.status_line = ...` assignment in `app/` with
  `set_status` (there are many; a mechanical sed is fine, then fix the
  few that build the string first). Keep the field pub so `ui.rs` reads it.
- `fn hint(&self) -> Option<String>` in a new `app/src/hints.rs`, pure over
  `&App`, picks the first rule that applies:
  1. No track selected: `Click a track on the left to edit it`.
  2. Selected track has no notes and transport stopped: desktop `Click in the roll to add a note, play Z-/ to try sounds, ● records` / touch `Tap the roll to add a note, tap the piano to play, ● records`.
  3. Recording and loop off: `Loop is off: recording extends the song. Ctrl+L loops instead`.
  4. Step record on: `Step: keys write a note at the playhead and advance by the grid (Ctrl+E off)`.
  5. Scale lock on with no song key: `Scale lock is on but the song has no key. Type one in the transport bar (e.g. A minor)`.
  6. Selection non-empty: `N notes: drag to move, arrows nudge, Ctrl+C copies, Ctrl+D duplicates, Delete removes` (touch wording without shortcuts).
  7. Song longer than the loop and loop on: `Looping bars a-b. Ctrl+L to play the whole song`.
  8. Otherwise none (show the last event message).
- Display rule in `ui.rs` status panel: show `status_line` if it was set less
  than 8 s ago or `hint()` is None, else the hint in `TEXT_DIM` with a small
  `?` glyph in front. The `notes selected` label that exists today moves
  into rule 6 (remove the old label).
- `View > Hints` checkbox, default on, persisted as `hints`.
- Rules 1 and 2 are the ones a newcomer sees; make them read naturally.

**Tests.** `hint()` for: empty song after `load_song(new_song)` with
`selected = None`; selected empty track; recording with `looping=false`;
selection of 3 notes returns the count.

## Item 6: "Start jamming" on the welcome screen

One button that gets sound out within seconds, beside "▶ Hear a demo" in
`App::welcome` (`ui.rs`). Label `🎹 Start jamming`, hover text `A looping
NES beat you can play over right away`.

What it does, in one function `App::start_jamming()` in `lib.rs`:
1. `load_song(engine::presets::new_song("nes"), None, ..)`.
2. Write a 2-bar drum pattern into the percussion track using
   `engine::assist::drum_pattern(song, "rock", (1, 2))` (check the signature
   and the style names in `assist.rs`; pick the simplest four-on-the-floor
   or rock style). One undo step `start jamming`.
3. Select the first melodic track; `looping = true`, `loop_custom = Some((0, tick_of_bar(3)))`, `apply_loop()`.
4. `scale_lock = true`; the NES template should already have a key, if not
   set `A minor`.
5. Show the keyboard strip (`uist.show_keys = true`), `metronome = false`.
6. Start playback (`toggle_play()` if not playing).
7. `set_status(desktop: "Play Z-/ or Q-] over the beat. Scale keeps you in key. ● records a pass." / touch: "Tap the piano over the beat. ● records a pass.")`.

Also add it as `File > New > Start jamming` so it is reachable after the
welcome screen is gone, and as the first step suggestion in the
`first-beat` tutorial text if that reads naturally (do not restructure the
tutorial).

**Tests.** After `start_jamming()`: drums have notes in bars 1-2, a melodic
track is selected, `looping` true, `loop_range()` covers exactly two bars,
`scale_lock` true.

## Item 7: follow-playhead control

`roll.follow` exists and goes false on manual time scroll with no way back
except restarting. Add:
- A small selectable `Follow` button in the transport, right of `Roll`/`Grid`,
  bound to `roll.follow`. Hover: `Scroll the roll with the playhead`.
- Starting playback (`toggle_play` when it starts) re-enables follow if the
  user had it on before the manual scroll. Implement as `roll.follow_pref`
  (sticky, the button toggles it) plus the existing `roll.follow` (the
  runtime flag), set `follow = follow_pref` on play start.
- Grid view: when playing, keep the play row visible if `follow_pref`
  (the grid has `scroll_to_cursor`; add the equivalent for the play row,
  cheaply: if the play row leaves the visible range, scroll to it).

**Tests.** `follow` comes back on after a manual scroll when play starts.

## Item 8: octave and velocity in the transport

`keymap.octave` and `keymap.velocity` are only visible in the status bar and
only changeable with PageUp/PageDown and F2/F3. Add to the transport bar,
left of the `Grid` combo: `Oct` with `-` / `+` buttons and the value
(`+1`), and `Vel` as a `DragValue` 1..=127. Remove `oct`/`vel` from the
status bar text (keep load and chip voices). On touch, make the buttons at
least 30 pt tall like the transport buttons.

No tests needed beyond compiling; it binds existing fields.

## Item 9: pattern grid polish

`grid.rs` is minimal. Improvements, all local to the file plus the
`GridAction` handling in `ui.rs`:
- Column header shows the track name on one line and the instrument name
  (`song.instrument_for_track(tr).map(|i| i.name)` or `GM <program>`) in a
  small dim line under it; clicking a header selects the track and moves
  the cursor column (`GridAction::SetCursor(self.row, ti)`).
- A note with effects shows a trailing `*` (`C-5  100*`).
- Beat rows get the gray-38 background that bar rows have today, bar rows a
  slightly lighter one, so the pulse is readable.
- Ctrl+C / Ctrl+V in the grid as specified in item 1.
- The `step` field (rows to advance after a note) has no UI; add a small
  `Step N` DragValue in the grid header row.

## Item 10: docs and help

- F1 `help_window`: add Ctrl+C / X / V / Shift+V, drag-box selection,
  Alt-drag / middle-drag pan, Esc clears selection, Edit > History, Follow,
  Oct/Vel controls.
- README "Keys" paragraph and the piano-roll bullet: mention clipboard and
  box selection; mention Start jamming in "Learning the app".
- `tutorial.rs`: the "Edit in the roll" step text should mention drag-box
  select and Ctrl+C/Ctrl+V. Keep each `text` under about 300 characters.
- `../chipsmith-android/README.md` is outside this repo; do not edit it.
  Instead list in your final report the touch behaviours you added (Select
  toggle, long-press paste) so the Android README can be updated separately.

## Verification before the final report

1. `cargo test --workspace` green.
2. `cargo clippy --workspace --all-targets -- -D warnings` clean.
3. `cargo build --release`, then run `./target/release/chipsmith --demo nes --no-mcp`
   for a few seconds if a display is available (`echo $DISPLAY`); it must
   open and not panic. Close it with `pkill chipsmith`. If there is no
   display, say so in the report.
4. `git status` clean, one commit per item (items 8 and 9 may share one,
   item 10 may be folded into the last commit).
