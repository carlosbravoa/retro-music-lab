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
