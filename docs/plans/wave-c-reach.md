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

## Report

Commits, in order (main, on top of 6eb696e):

- `a192b6e` nsf: export the NES tracks as a looping register-stream NSF (item 1)
- `5a9f741` sections: repeat=n plays the section n times, and the roll shows the passes (item 2)
- `cfd5054` roll: draw the piano keys after the pitch rows, and measure UI frames (item 3)
- `b0b7f13` ci: a GitHub workflow and scripts/ci.sh with the same steps (item 4)
- `f61c7ed` docs: a manual in the order a user meets things, and a short README (item 5)
- chipsmith-android `d05b302` docs: repeats, NSF export and the manual links on the tablet

Every commit passed `cargo test --workspace`, clippy `-D warnings`, `cargo
build --release` and the Android `cargo check` + clippy. `scripts/ci.sh`
ran clean locally. `./gradlew assembleRelease -q` builds (APK not
installed). `rust/Cargo.lock` in chipsmith-android was already modified
before this wave and is left uncommitted.

### Frame times (item 3)

`CHIPSMITH_FRAME_STATS=1 SDL_AUDIODRIVER=dummy ./target/release/chipsmith
--demo nes --no-mcp --play --size 1280x800 --frames 600`, CPU time per UI
frame (shapes + tessellation + paint), three runs each:

| | cpu / frame | paint | meshes |
|---|---|---|---|
| before | 1.365–1.415 ms | 0.735–0.764 ms | 149 |
| after | 0.913–0.974 ms | 0.277–0.282 ms | 39 |
| no roll at all (measurement only) | 0.76 ms | 0.25 ms | 36 |

The roll's own cost went from about 0.60 ms to 0.15 ms (4x). The whole
frame went down 1.48x, not the 2x of the brief: the frame without any roll
costs 0.76 ms, so no change to the roll can halve it. Screenshots before
and after (1280x800 and the tablet proportions) are pixel-identical.

### Left out, and why

- **GBS export.** Not started, to keep time for items 2 to 5. What it needs:
  a register shadow in `cores/gb.rs` like `Nes::apu_shadow` (NR10–NR52 and
  the wave RAM; a wavetable change needs the channel off, the 32 bytes, then
  a retrigger), the same per-frame diff in `engine::nsf` generalised over the
  chip, a Z80-flavoured (LR35902) driver with the same stream format writing
  `$FF10 + offset`, a GBS header (`GBS`, version 1, load/init/play, stack
  pointer, timer modulo/control for 60 Hz or the vblank interrupt), and MBC
  banking at `$4000–$7FFF` for long songs. A test interpreter like the 6502
  one would cover the driver.
- **No MCP tool for NSF export**: it is an export, not a song feature; the
  CLI has `--nsf`.
- **PCM on the DMC** is left out of the NSF (it needs `$4011` writes at the
  sample rate, not 60 times a second); the status bar says so.
- **Repeats in the lanes**: the velocity lane, the volume lane and the echo
  outlines draw the first pass only; the ghost passes show the notes.
- **No texture cache for the roll**: the measurement showed the cost was
  draw calls, not shapes or tessellation (see below).
- **No `cargo fmt --check`** in CI: the tree does not pass it (wide lines).

### Decisions where the brief was open

- **NSF capture**: the export plays the song through the engine on a worker
  thread with Hardware accurate forced (one NES), renders 800 samples per
  frame at 48 kHz so the rack's 60 Hz clock ticks exactly once a frame, and
  after each frame diffs the core's register shadow against the last frame.
  That puts every write one frame after the engine's own tick. Frame 0 writes
  the whole state (`$4015 = $0F`, `$4017 = $40`, the DMC's resting level).
  Volumes use constant-volume mode with halted length counters; `$4003`,
  `$4007` and `$400B` are written only when the timer's high bits change (no
  phase resets on held notes); the triangle mutes through its linear counter
  (`$4008 = $80` / `$FF`); the sweep units are off with negate set, so they
  never mute a channel. A DPCM note-on writes `$4015` off, `$4010`, `$4011 =
  64`, `$4012`, `$4013`, `$4015` on, so a sample still playing restarts.
- **NSF layout**: driver at `$8000` (about 90 bytes), stream after it. With
  DPCM, the samples sit at `$C000` (64-byte aligned, padded with `$55` to
  `16n + 1` bytes, cut at 4081 bytes, up to `$FFF9`; those that do not fit
  are dropped with a warning) and the stream must end before `$C000`.
  Otherwise the file is bankswitched: bank 0 driver, banks 1–4 the samples
  mapped at `$C000`, the stream paged through 4 KB banks at `$9000`
  (`$5FF9`), up to 256 banks. The song length is rounded up to whole bars,
  and the file loops to its first frame. The header speed is the standard
  NTSC 16639 µs; the engine's frame clock is 60.0 Hz, so on a console the
  NSF plays 0.16 % faster.
- **Repeats**: `engine::arrange::RepeatMap` maps written and played ticks;
  `played_song` writes repeats out (notes, tempo changes, automation;
  sections cover all passes) and the Playable plays that, so every
  consumer of the transport is in played time and the app converts at its
  edges (`App::play_pos`, `App::seek_src`, `apply_loop`, recording,
  `RollView::repeats`). The roll's time axis is played time; a pointer in a
  ghost pass maps to the written bar, so editing there edits the written
  notes (all passes change). A header click seeks to the played position.
  A repeated section that overlaps an earlier one plays once. Unroll now
  writes out `played_song` (it also copies tempo changes inside the
  section, which the old unroll did not). The checker still reads the
  written song.
- **Transport display**: the bar:beat shown is the written bar; a small
  `2/2` after it says which pass is playing.
- **Render caching**: the roll drew each pitch row on its painter and then
  that row's key on a painter clipped to the key column; every clip switch
  starts a new mesh (one GL draw), 113 of the 149 per frame. The keys now
  draw in a second loop. Stats turn vsync off (`CHIPSMITH_FRAME_STATS`), and
  `--frames N` without `--screenshot` quits after N frames.
- **CI**: the Android check needs only `rustup target add
  aarch64-linux-android` (nothing links), so no NDK setup step.
- **Manual**: six screenshots (start page, main window, grid, pads with the
  channel view while playing, volume lane with Check song, a repeated
  section), 75–134 KB each. Each tutorial has a `manual` anchor; the last
  step shows a link to `https://github.com/carlosbravoa/chipsmith/blob/main/docs/manual.md#…`,
  opened with SDL's `open_url` (if the repository is private the page will
  not load; the text names the section either way). A test checks the
  anchors, the links in the README and the manual, and the image sizes.

### What the brief got wrong about the code

- The NES core is not register-level in the sense of issuing writes: it is
  driven by `VoiceState`s and keeps channel state (timer, duty, volume,
  LFSR mode, DMC rate). The "RegisterLog" became `Nes::apu_shadow`, which
  derives the registers from that state, plus a DPCM note-on log that is
  only on during an export.
- `--frames` only counted with `--screenshot`; the timing command in the
  brief would never have exited.
- On this machine (Wayland, XWayland window not in front) a vsynced window
  runs at about one frame per second, so timings need vsync off.
- The brief expected shape building or tessellation to dominate; shape
  building of the roll was 0.03 ms and the cost was paint, per mesh.
- egui_sdl2_gl does not open links (`OutputCommand::OpenUrl`); the main loop
  now does.
- `cargo fmt --check` does not pass on the tree.

### What to try (desktop and tablet)

1. File > Export > NSF (NES music) on `skills/chipsmith-score/examples/song-building.score`
   and on the NES demo; open the `.nsf` in an NSF player (GME, NSFPlay, a
   PowerPak or Everdrive) and compare with Hardware accurate playback. The
   status bar names what was left out; try a song with a GM track too.
2. Put two WAVs in `dpcm-kit.samples/` next to `dpcm-kit.score`, export
   the NSF and listen for the kick and snare on the DMC.
3. `chipsmith song.score --nsf out.nsf` on a long song (several minutes):
   the status line says "bankswitched"; it should still play and loop.
4. In the Sections strip set A to x2: the roll shows A's later pass ghosted
   with an "A 2/2" header and an x2 badge, the transport shows `2/2` during
   the repeat, the song is longer, and later sections play later. Edit a
   note in the ghost pass and watch both passes change; click the bar
   header inside the ghost pass to seek there.
5. Loop a repeated section (tap it): both passes loop. Record over the
   second pass: the notes land in the written bars.
6. Export MIDI and WAV of a song with repeats: both are longer by the
   repeated bars. Unroll and compare.
7. On the tablet, scroll and zoom the roll while playing and check it feels
   at least as smooth as before (113 fewer draw calls a frame; mobile GPUs
   feel draw calls more than this desktop does).
8. Finish a tutorial and tap its Manual link on both desktop and tablet.
9. Read `docs/manual.md` on GitHub (or any Markdown viewer) and the new
   README; say what is missing or wrong.
