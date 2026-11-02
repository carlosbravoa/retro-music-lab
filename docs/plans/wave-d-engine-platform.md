# Wave D: engine and platform

Rules: `docs/plans/overnight-roadmap.md`. Goal: the MIDI keyboard's wheels
do something, the audio thread is proven clean, the app starts fast and
never loses a song, and the app crate has tests where it regresses.

## Item 1: live controller path

MIDI in today ignores pitch bend, mod wheel, aftertouch, program change and
CCs (`app/src/midi_in.rs`). Add `Command::Control { track, ctl, value }`
with `ctl` an enum: `Bend(i16)` (±8192, range ±2 semitones by default,
setting `bend_range` in the Song tab 1–12), `Mod(u8)` (vibrato depth on
chips, CC1 on GM), `Volume(u8)` (CC7 → live track gain, not saved),
`Expression(u8)`, `Sustain` already exists. Chips: the rack applies bend as
a frequency multiplier per unit per track (store the current bend per track
in the rack, applied at the per-sample frequency computation; no allocation)
and mod as added vibrato depth. GM: pass through to the synth. Program
change on a GM track becomes an undoable edit of the track's program;
on a chip track it is ignored. The on-screen keyboard strip gets a pitch
bend ribbon on touch (a horizontal slider that springs back) and the mod
wheel as a vertical slider; desktop gets them under View > Wheels. Tests:
bend math, the command path (sequencer test with `engine::create` and a
fake block), program change edit.

## Item 2: audio thread audit

Write a test in `crates/engine` with a counting global allocator
(`#[global_allocator]` in the test binary) that creates an engine with a
song using all four chips plus GM, starts playback, sends note-ons and a
`SetSong` swap mid-block, renders 200 blocks and asserts zero allocations
and that no `Mutex::lock` (only `try_lock`) is reachable from the callback
(grep-based check in the test is acceptable for the lock part). Fix whatever
the test finds. Document the invariants at the top of `sequencer.rs`.

## Item 3: startup time

Measure `chipsmith --demo gm --frames 1` wall time with `SDL_AUDIODRIVER=dummy`
and a timestamp log at window creation. Load the SoundFont on a thread: the
window and chip tracks are live immediately, GM tracks are silent with a
status line "Loading SoundFont…" until the synth arrives through a `Command`
(the sequencer swaps it in without allocation at the swap point: the heavy
object is built off thread and moved in an `Arc`/`Box`). Report before and
after numbers.

## Item 4: crash safety

A panic hook that writes the current song to the recovery slot used by the
autosave (find it in `app/src/lib.rs`) before the default hook runs; the
song lives behind the `App`, so keep an `Arc<Mutex<Option<String>>>` with the
latest serialized song updated at each autosave tick and on each undo step
commit (cheap: serialize only when the document changed). A test triggers a
panic in a thread and checks the file. On Android the same path writes to
the private storage dir.

## Item 5: app state-machine tests

Add tests in `app/src/` for: live recording (count-in, quantize, loop
wrap, the take commits), step record (advance, chord entry, rest), the
tutorial state machine (each tutorial reaches its last step via the
events it waits for), the pad target rule, and the MIDI-in message
dispatcher (note, channel 10, sustain, Start/Stop, the new controllers).
Use the audio-less `App` setup from `lib.rs` tests.

## Item 6: Android parity leftovers

In `~/extended/devel/chipsmith-android/README.md` "What differs from the
desktop", close what needs no hardware: the first-beat tutorial mentions
the pads on touch (shorten the step text if needed), the file browser
accepts `.wav` (if wave B did not), and anything listed there as missing
that is a small UI change. Build the APK (no install). Then the report under
`## Report` here.

## Report

Commits, in order (main, on top of b5f3e79):

- `850aa32` midi: pitch bend, mod wheel, aftertouch, CC 7 / CC 11 and program change play live (item 1)
- `5e1748b` engine: the audio callback is proven not to allocate, free or block (item 2)
- `563728e` startup: the SoundFont loads on a thread after the window opens (item 3)
- `999d9f3` crash: a panic writes the unsaved song to the autosave slot first (item 4)
- `b7982c3` tests: recording, step record, every tutorial and the pad rule as state machines (item 5)
- `d5a1e88` tutorial: steps about the PC keyboard read as pads and buttons on touch (item 6)
- `6a212f0` dock: Check song sizes to its list, and the open sections leave the roll a third (item 7)
- `168447e` transport: two deliberate rows on touch or when one row does not fit (item 8)
- `3baed01` mcp: song_info gives played_seconds next to duration_seconds when sections repeat
- chipsmith-android `4457ee1` docs: wheels, step rests, background SoundFont, crash autosave, dock and transport on the tablet

Every commit passed `cargo test --workspace`, clippy `-D warnings`, `cargo
build --release` and the Android `cargo check` + clippy. `./gradlew
assembleRelease -q` builds (APK not installed). Every skill example passes
`--check`. `rust/Cargo.lock` in chipsmith-android is still the old
uncommitted change.

### Numbers

**Allocation audit** (`crates/engine/tests/audio_thread.rs`): a counting
global allocator over 200 blocks of 256 frames, counting only inside
`AudioEngine::render`. The song uses all four chips, a sampler, two chip
kits and GM (TimGM6mb); during the run come live notes, a 10-note chord on
the NES (needs a second unit), bend / mod / volume, a bend range change, the
GM synth arriving by command, a `SetSong` swap, a seek and a panic.
Before: **255 allocations and 298 frees**. After: **0 and 0**. The lock part
is a source check that `.lock()`, `.read()`, `.write()`, `.recv()` and
`Condvar` do not appear in the audio-side files.

**Startup** (`--demo gm --no-mcp --frames 1`, `SDL_AUDIODRIVER=dummy`,
FluidR3 148 MB, file in the page cache, three runs):

| | window | first frame | wall |
|---|---|---|---|
| before | 59–87 ms | 208–236 ms | 0.24–0.27 s |
| after | 60–69 ms | 94–103 ms | 0.12–0.13 s |

The SoundFont is ready about 114 ms later on its thread. A cold disk, and
the tablet, should gain much more (the whole 148 MB read was in front of
the first frame); I could not drop the page cache without sudo.

### Left out, and why

- **Bend on drum hits.** Kit sounds keep their pitch under bend and mod;
  volume and expression do apply to them.
- **Per-sample bend.** The brief said "applied at the per-sample frequency
  computation"; the rack has no per-sample frequency, only the 60 Hz frame
  and the voice state. Bend is applied to every frame and also pushed at
  once when the controller moves, so it is heard without waiting a frame.
- **Old MIDI-out ring and sample data.** A replaced MIDI ring goes back
  through the trash ring. Sample data is kept alive by the app's sample
  bank, so the test does the same; a library caller that builds playables
  without a bank and swaps songs while a sample plays can still free one on
  the audio thread (documented at the top of `sequencer.rs`).
- **README.** Wave C made the README short and moved features to
  `docs/manual.md`; the new actions went into the manual and the F1 list.

### Decisions where the brief was open

- **Bend range is an app setting** (`bend_range`, 1–12, default 2), shown in
  Song tab > Input, not a song property: it describes the controller, and a
  format change was not needed. It goes to the SoundFont as RPN 0 on every
  channel. Wheels are saved as `show_wheels` (default on for touch).
- **Controllers are per track in the rack** (256 tracks), so a section's
  sound swap and live notes on that track both follow them. Mod wheel = up
  to ±0.5 semitone of vibrato at 5.5 Hz. CC 7 on chips is a gain of value /
  100 (100 = as written, like GM's default); CC 11 is value / 127. Channel
  aftertouch drives the mod depth too (the larger of wheel and pressure).
  Panic (Esc, Back) puts every controller back at rest (CC 121 on GM).
- **Program change** on a GM track edits the track's SoundFont instrument
  program if it has one, else the track program; undo label `program N`.
  Drum, chip, sampler and MIDI-out tracks ignore it.
- **The wheels** sit left of the on-screen piano (180 pt): a mod slider and a
  horizontal bend ribbon. Fingers on them never play; the mouse drags them
  too; the ribbon follows an incoming MIDI bend.
- **Unit pool**: `Rack::new` builds 16 spare units of each chip (80 cores,
  about 50 KB once the POKEY poly tables became one shared static instead of
  128 KB per core); spawning moves one from the pool. Units never go back.
- **Trash ring**: the audio thread hands the old `Playable`, the rack's old
  instrument map, a replaced MIDI ring and a replaced GM synth to the
  control thread, which drops them in `EngineHandle::reclaim` (every `send`
  and once per UI frame).
- **SoundFont loading** also serves File > Load SoundFont…, which no longer
  asks for a restart. Status: "Loading SoundFont…", then "SoundFont ready:
  name". Every run prints `startup:` lines to stderr.
- **Crash slot**: the existing autosave file; refreshed when (revision,
  dirty) changes; cleared after a save, so a crash after saving writes
  nothing.
- **Step record rest**: there was none; Enter, or a Rest button that shows
  beside Step while it is on.
- **Dock order**: "shrink from the bottom one up" taken literally: Pads (the
  lowest) gives way first, then Channels, then Check song; first down to
  their smallest size, then to a scrolling sliver. On the tablet this
  squeezes the pads first; if Carlos prefers the pads to keep their size,
  reverse the order in `ui.rs` (one array). Check song's maximum is its old
  120 pt body.
- **Transport**: one row when the two groups fit side by side (decided from
  last frame's widths), else two; always two on touch.

### What the brief got wrong about the code

- `--scale 2 --size 1056x660` does not give tablet proportions on this
  machine: the window is capped to the display (1896x976 px, 948x488 pt),
  and `touch_first()` is Android-only, so desktop screenshots never show the
  touch styling (40 pt headers, bigger controls). I also took `--scale 1
  --size 1056x660 big_keys=1` shots for the true point geometry.
- `Sequencer::set_song` no longer parsed defs, but it still cloned every
  `InstrumentDef` and rebuilt the rack's `HashMap` on the audio thread, and
  collected the mutes into a new Vec. `Rack::note_on` cloned the kit sound
  (with its params Vec) and parsed `arp=` into a Vec. The status voice and
  scope buffers, the rack mix and the GM scratch grew on the first block,
  and DPCM bytes were encoded per playable, so a voice could hold the last
  reference after a swap.
- `snapshot_into`'s doc said it never allocates once grown, but the reserve
  happened in the callback.
- The first-beat tutorial's Fill step waited for a change in bar 4, while
  Fill in writes the playhead's bar: a user anywhere else could not finish
  that step. The step now waits for the fill (and the text says press End).
- Item 6's Android README listed nothing small left to close besides the
  tutorial text: `.wav` in the file browser was already done by wave B, and
  what remains (Bluetooth MIDI, a virtual port) needs hardware.
- Most of item 5 already existed (recording, step record, MIDI dispatcher,
  pads); the new tests fill the gaps (count-in, eighths, two passes, chords,
  rests, every tutorial, the target rule, controllers).

### What to try (desktop and tablet)

1. MIDI keyboard on a chip track: move the bend wheel (±2 semitones, then
   Song tab > Input > 12), the mod wheel (vibrato), aftertouch, a CC 7
   fader. Esc puts everything back. Then a GM track: same, plus a program
   change; Ctrl+Z undoes it.
2. Tablet: the Bend ribbon and Mod slider left of the piano. Hold a chord
   with one hand and bend with the other; the ribbon springs back on lift.
   Desktop: View > Wheels, drag them with the mouse.
3. Start the tablet app with a GM song: the window and chip tracks should
   come up noticeably faster; "Loading SoundFont…" then "SoundFont ready".
   File > Load SoundFont… a second one without restarting.
4. Step record (Step): play notes, tap Rest (Enter) between them, turn
   Chord on and enter a triad.
5. Open Check song, Channels and Pads together at 1280x800 and on the
   tablet: the roll keeps a third of the height; Check song is one line tall
   when the song is clean. Say whether the pads should give way last
   instead of first.
6. Tablet: the transport bar is two tidy rows; desktop 1280x800 stays one
   row; narrow the desktop window and watch it switch to two.
7. Walk "Your first beat" on the tablet: the steps talk about pads and
   buttons, not Z and Space. Fill in now ticks off wherever the playhead is.
8. Long sampler or DPCM songs: play, edit while playing (song swaps), and
   listen for glitches; the audio thread no longer allocates or frees.
