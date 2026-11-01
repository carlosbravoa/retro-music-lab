# Polish wave 2: touch precision, undo in view, cleaner engine output

Written 2026-11-01. Implementation brief for an agent working in this repo
(`/home/carlos/extended/devel/retro-music-maker`) and, for the APK, in
`/home/carlos/extended/devel/chipsmith-android`. The items come from
`docs/plans/next-round.md`, collected while the author tested the last
waves on a Samsung tablet with a USB MIDI keyboard. Read
`docs/plans/usability-wave-1.md` first for the ground rules and commit
style, then `app/src/ui.rs` (transport bar near line 525, status bar near
line 630, the bottom panels near line 700, the Edit menu near line 370),
`app/src/roll.rs`, `app/src/pads_ui.rs`, `app/src/tracks_ui.rs`,
`crates/engine/src/document.rs`, `crates/engine/src/sequencer.rs` (the
`Status` struct and the block loop near line 530), `crates/chips/src/rack.rs`
and `crates/chips/src/cores/nes.rs`.

Out of scope, on purpose: the NES DPCM voice (it needs the sample import of
the sampler wave) and anything on the MIDI path.

## Ground rules

- Desktop behaviour stays as it is unless an item says otherwise; touch
  builds (`crate::platform::touch_first()`) get the finger-sized variants.
- The audio thread allocates nothing per block and takes no blocking locks:
  follow the `Status::scope` pattern (`try_lock` on both sides, buffers
  reused). Engine changes are limited to items 6, 7 and 8 and must come
  with unit tests.
- Every item: `cargo test --workspace`, `cargo clippy --workspace
  --all-targets -- -D warnings`, `cargo build --release`, and for UI items a
  1280x800 screenshot looked at before committing:
  `./target/release/chipsmith --demo nes --no-mcp --pads --size 1280x800
  --screenshot out.ppm`, converted with PIL (`python3 -I -c "from PIL import
  Image; Image.open('out.ppm').save('out.png')"`). A settings file under
  `XDG_CONFIG_HOME` switches touch-only states (`show_pads=1`, `pads_open=0`).
- One commit per item, message explaining the why, trailers
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` and
  `Claude-Session: https://claude.ai/code/session_018TWASZemamQ87AcjiEVTWw`.
- Android: `cargo check -p chipsmith --lib --target aarch64-linux-android`
  after each item, `./gradlew assembleRelease` at the end. The tablet
  (SM-X400, Wireless debugging, `adb` at
  `~/extended/devel/android/sdk/platform-tools/adb`) may be used for a
  final `adb install -r` and screenshots (`adb exec-out screencap -p`,
  2112x1320; scripted taps use those pixel coordinates). Do not open or
  change the user's songs; test on the demo (welcome screen, "Hear a demo"),
  and when done `am force-stop` and start the app again so it comes back
  clean. Say in the report exactly what was tapped.
- Final report: per item what changed, where, how it was verified (quote
  test names and screenshot paths), what the user should try, and anything
  left out with the reason. Remove the landed items from
  `docs/plans/next-round.md` in the last commit.

## Items

### 1. Status bar: fixed widths

Right end of the bottom bar, `ui.rs` near line 641. The load label and the
chip counts are one label laid out right to left, so a change from `9%` to
`10%` or a chip appearing shifts velocity, octave and the scope. Split it:
a monospace small label for `load {:>3}%` with a `min_size` wide enough for
three digits, then one monospace label per chip with its own fixed width
(`NES  2v x3` style, padded), so nothing to the left moves. Keep the dim
colour and the small size. Screenshot at low and at 100 % load is not
possible to force; check the width stays the same between `--frames 1` and
`--frames 60` captures instead.

### 2. One-tap undo and redo

Transport bar, after the record button or at the far right before the
title: two buttons `↶` and `↷` with `min_size` matching the transport
buttons (34x30), `add_enabled` on `doc.can_undo()` / `can_redo()`, hover
text `Undo <label>` / `Redo <label>` from `undo_labels()` /
`redo_labels()`. They call the existing `App::undo(1)` / `redo(1)` paths
(see `lib.rs` near line 1216) so the status line and view follow (item 3).
Must not wrap the transport at 1280 wide: if it does, show them only on
touch builds and say so. Mention them in the help window's shortcut list
and the README's editing paragraph.

### 3. Undo, redo and seek bring the change into view

`Document` (`crates/engine/src/document.rs`) stores `(label, Song)` per
step. Add an `EditSpan { tracks: Vec<usize>, lo: Tick, hi: Tick, pitch_lo:
u8, pitch_hi: u8 }` computed when a step is pushed, by diffing the song
before and after: notes present in one but not the other, per track (songs
are small, a sorted comparison per track is fine; coalesced edits recompute
against the original of the step). Non-note edits (tempo, instrument, track
attributes) give a span with no notes: tracks only, or nothing.
`undo()`/`redo()`/`undo_n`/`redo_n` return the label and the span of the
step that was undone/redone (the span is the same in both directions: the
union of before and after). Update the callers in `lib.rs`, `ui.rs` and the
MCP bridge if it reaches them.

In the app, after an undo or redo with a non-empty span: select the first
track of the span (`selected`, `grid.col`), and reveal it:

- `RollView::reveal(lo, hi, pitch_lo, pitch_hi)`: if the tick range is not
  already fully visible, set `scroll_x` so `lo` sits at 10 % of the width
  (or centre a range that fits); if the pitches are not visible, set
  `scroll_pitch` so they are centred. Follow is left as it is.
- Grid: set `grid.col`/`grid.row` to the span's track and first step and
  `scroll_to_cursor = true` (`grid.rs` line 78 already handles it).

Seeks: ◀◀ (`Command::Seek(0)`), Home/End, and the section buttons that seek,
should set a `roll.reveal_playhead = true` flag; the roll consumes it on its
next frame by scrolling so the playhead is at 10 % from the left, even with
Follow off. Clicking the ruler does not need it (the user is looking there).

Tests: engine unit tests for the span of an add, a move, a delete across two
tracks, and a tempo change; an app test in `usability_tests.rs` that undoes
an edit far right of the view and checks `roll.scroll_x` moved.

### 4. Piano roll zoom for fingers

`RollView` (`roll.rs`): `row_h` is a constant 10 pt and only `px_per_beat`
zooms. Make `row_h` zoomable in 6..=40 pt:

- Desktop: `Ctrl+Shift+wheel` (or `Alt+wheel`) scales `row_h` about the
  pointer's pitch; `Ctrl+wheel` keeps scaling time. View menu: "Zoom rows
  in/out" next to the existing Zoom in/out.
- Touch: egui's `zoom_delta_2d()` gives per-axis pinch; apply x to
  `px_per_beat` and y to `row_h`, together with the two-finger translation
  (`multi_touch().translation_delta`), so a pinch and a pan are one
  gesture. Check the existing `DragKind::Pan` and the piano strip's
  two-finger pan (`App::finger`) do not fight it: the strip only sees
  fingers that landed on it.
- Touch builds also get three small buttons in the roll header, right side
  near the Select toggle: `−`, `+` (row zoom) and `⤢ Fit` which sets
  `row_h` to 36 pt and `px_per_beat` so one grid step is at least 28 pt.
  Touch default `row_h` is 18 pt; desktop default stays 10.
- The key column must follow: at `row_h >= 14` draw the note name on every
  white key, not only on C; its width can grow a little. `pitch_at`/`y_of`
  already use `row_h`; check the velocity lane, marquee, drag-move
  (`dp` from `row_h`) and in-key shading still line up at both extremes.
- Persist `row_h` in settings as `roll_row_h` (and `px_per_beat` is not
  persisted today; leave that).

Screenshots at 10 and 36 pt rows.

### 5. Pads header tap target

`pads_ui::header`. On touch the whole header line is the tap target: one
`ui.interact` over the row registered before its content (see the track
row pattern in `tracks_ui.rs`), with the chevron drawn bigger (size 16
text) and the row 40 pt tall; the `✕` gets a 40x40 hit area. Desktop keeps
the 22 pt row but also toggles on a click anywhere in the header. Factor the
header + resizable panel + collapsed panel logic out of `ui.rs` into a
`dock.rs` helper `section(ctx, id, title, open: &mut bool, show: &mut bool,
default_h, min_h, |ui| ...)` so item 8 can add a second section with the
same look.

### 6. Limiter at the rack output

`Rack::render_add` sums units linearly and the sequencer hard-clamps at
±1.0 (`sequencer.rs` line 530). Add a peak limiter on the rack mix, after
the DC blockers, before adding to `out`: envelope follower on the block's
absolute peak, attack within 1 ms, release ~200 ms, gain = min(1, 1/peak)
with the threshold at 1.0, so a mix that never exceeds full scale is
untouched sample for sample. State lives in `Rack`; no allocation. Tests: a
single full-scale unit renders bit-identically with and without the
limiter (threshold not reached); two NES units playing a full-volume pulse
each stay under 1.0 with no sample at the clamp; the gain recovers after the
second note ends. Mention in README's "Not bound to the hardware" sentence
that the mix of several chips is limited rather than clipped.

### 7. Triangle release click

`cores/nes.rs` line 262: `ch.on = volume4(state) > 0` switches the triangle
off at whatever step it is on, a click at the end of every triangle note.
Make the channel stop only when its 32-step sequencer passes the waveform's
midpoint (output 7 or 8), and start a new note from that same point unless
it is already running. Keep the `TriangleCh` cycle-exact otherwise. Test: a
rendered note-off produces no step larger than one triangle step (|Δ| over
one sample at the release stays below 2/15 of full triangle amplitude).

### 8. Channel view (read-only)

What a tracker user expects: the hardware channels of each chip, side by
side, with what is on them. A second bottom accordion section "Channels"
(View > Channels, item 5's `dock.rs`), default hidden on both platforms,
height 110 pt, resizable.

- Data: `Rack::snapshot_into(&mut Vec<VoiceInfo>)` filling a caller buffer
  with one entry per voice of every unit: `chip`, `unit`, `kind`,
  `Option<(inst, key, vel, gate, volume 0..15)>` (from `ActiveNote` and its
  `state`). `Status` gets `voices: Mutex<Vec<VoiceInfo>>` filled with
  `try_lock` once per block like `scope`; the UI `try_lock`s to read and
  keeps its last copy when it misses.
- Drawing: one group per unit, titled with the chip name and `#n` when
  there is more than one unit of it; one column per channel in hardware
  order with its name (`Pulse 1`, `Pulse 2`, `Triangle`, `Noise`; GB `Wave`;
  SID `Voice 1-3`; POKEY `Ch 1-4`), the sound's name (instrument name from
  the song) and the track name when exactly one track uses that sound
  (else "n tracks"), the note name, and a vertical level bar from `volume`
  (gate off drawn dimmer). Empty channels show only the name. Groups lay
  out horizontally and wrap; a horizontal scroll area if they do not fit.
- Hardware accurate mode shows exactly one group per chip; loose mode shows
  the extra units, which is the point: the user sees when a song needs
  more than the real chip.
- README section "Channels" (three sentences) and a help line.

### 9. Docs and list

README, the in-app help list (`ui.rs` near line 1318), the Android README's
"What differs" bullets (zoom buttons, undo buttons, Channels section), and
`docs/plans/next-round.md` with the landed items removed (DPCM stays).

### 10. Pads play on their own track

Today a pad plays on the selected track (`App::pad_down` → `press_to(.., track)` with the selection), so drums on the pads and the lead on the keyboard cannot happen at once. Give the pads their own target:

- `Pads` (app/src/pads.rs) gets `target: PadTarget` with `Auto` and `Track(usize)`. Persist it in settings as `pads_track=auto|<n>`; on song load, a `Track(n)` beyond the track count falls back to `Auto`.
- Auto rule, decided per pad press from the pad's sound: a `Drum` pad goes to the selected track if it is percussion, else to the first percussion track of the song (none → the selected track, as now). A `Degree`, `Chord` or `Note` pad goes to the selected track if it is melodic, else to the first melodic track. So on a fresh NES song with Lead selected, the keyboard plays the lead and the Drums bank plays the Drums track with no setup.
- `Track(n)` sends every pad there.
- UI: in the pads panel header line (after the title, before the ✕) a small combo `plays: Auto ▾` listing Auto and the song's tracks by name, on both platforms; hover text explains the Auto rule. Keep the header's fixed height (item 5) so the panel does not drift.
- The dim "silent pad" drawing in `pads_ui::draw_pad` and `App::selected_is_percussion()` uses must follow the target: a Drum pad is dim only when the track it would play on is melodic (Auto with no percussion track and a melodic selection), and vice versa.
- `pads.follow_track(..)` (bank auto-pick on selection change) stays as it is.
- Recording and step record already commit per track through `pending`/`take: Vec<(usize, Note)>`; make sure a pad hit during recording lands in its target track, including note repeat and the keypad path (`pads::is_modifier`, `pad_down`/`pad_up` from scancodes).
- Update the hint in app/src/hints.rs that says drum pads need a drum track, the help line, the README Pads section and the Android README bullet.
- Tests in app/src/input_tests.rs: with Lead (melodic) selected and a Drums track present, a Drum pad press goes to the Drums track and a Degree pad to Lead; with `Track(1)` set both go to track 1; recording commits the pad note on the target track.

## Order

1, 2, 3 (small, touch-first wins), 5 (needed by 8), 4, 6, 7, 8, 10, 9.
