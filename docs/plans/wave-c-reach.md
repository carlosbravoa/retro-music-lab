# Wave C: reach

Rules: `docs/plans/overnight-roadmap.md`. Goal: a finished chiptune leaves
the app as a real chip file, long songs stay maintainable, the roll is cheap
to draw on a tablet, and the project has CI and a manual.

## Item 1: NSF export

File > Export NSF… for songs whose chip tracks are all NES (GM tracks are
left out with a status warning). Approach: register-stream NSF. Run the song
through the NES core on the main thread with a frame clock (60 Hz NTSC), log
every APU register write per frame ($4000–$4017 as the core would issue
them; if the core does not expose register writes, add a `RegisterLog` sink
to `crates/chips/src/cores/nes.rs` that mirrors its internal state changes
into writes), compress the stream (per frame: count, then address/value
pairs; run-length of empty frames), and embed it in an NSF with a small
hand-assembled 6502 driver (INIT sets up pointers, PLAY reads one frame of
writes per call, loops the song). Keep the driver tiny and verify it with a
minimal 6502 interpreter written in `crates/chips/tests` (enough opcodes for
the driver; the test runs INIT and N PLAYs and asserts the writes land on
the APU addresses in order). The NSF header fields: load/init/play
addresses, song name from the title, artist "Chipsmith", NTSC, no bankswitch
when the stream fits under 32 KB, else bankswitched 4 KB banks. GBS: only if
the NSF path is done and clean; otherwise write what a GBS export would need
in the report.

## Item 2: section repeats play and show

`Section.repeat` exists but only `arrange::unroll_repeats` acts on it. Make
repeats real: the Playable expands repeated sections in time (the song
length grows; later sections shift), the bar header draws the repeated bars
as ghosted copies with an `x2` badge, the playhead walks through them, seeks
and loops work on expanded time, and editing happens in source bars only.
Provide a tick mapping `source_tick ↔ played_tick` in one place
(`crates/engine/src/arrange.rs`) used by the roll, the grid, the status bar
and MIDI export (export writes the expanded song). "Unroll" stays. Tests:
mapping both ways, playback length, export length.

## Item 3: roll render caching

Measure first: add an env var `CHIPSMITH_FRAME_STATS=1` that prints UI frame
CPU time every second. Then cache the static layer of the roll (grid, ghost
notes, notes, key names) into an egui texture (`ctx.load_texture` from a
`ColorImage` painted by a small software rasterizer, or `egui::Shape`
batching kept across frames if the paint cost is in tessellation rather than
shape building: decide from the measurement and say which) that is
invalidated by document changes, scroll, zoom and selection; redraw only the
playhead, selection outline and hover each frame. Target: at least a 2×
drop in frame CPU time while playing the NES demo at 1280x800 with
`SDL_AUDIODRIVER=dummy ... --play --frames 600`; report the numbers before
and after. Pixel check: a screenshot before and after the change at the same
state must be visually identical (compare with PIL, allow tiny differences).

## Item 4: CI

`.github/workflows/ci.yml`: Ubuntu, stable Rust, SDL2 dev packages, cache,
`cargo fmt --check` only if the tree already passes it (check; if not, skip
fmt), `cargo test --workspace`, clippy `-D warnings`, `cargo build
--release`, `--check` on every example score, and the Android
`cargo check` with the NDK from `android-actions/setup-android` or skipped
with a comment if that needs more than ten lines. Mirror the same steps in
`scripts/ci.sh` and run that script locally as the proof.

## Item 5: manual

Split `README.md`: a short README (what it is, screenshot, install, run,
link to the manual) and `docs/manual.md` with every feature in the order a
user meets them, with PNG screenshots taken with `--screenshot` through PIL
into `docs/img/` (keep each under 300 KB, 1280x800, a handful of them). Each
tutorial in `app/src/tutorial.rs` gets a link to its manual section in its
last step if a step text has room. Then the report under `## Report` here.
