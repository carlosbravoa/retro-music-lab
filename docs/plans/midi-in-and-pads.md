# MIDI input and pads (numpad / touch / MIDI pads)

Written 2026-11-01. Implementation brief for an agent working in
`/home/carlos/extended/devel/retro-music-maker`. Read `README.md`,
`docs/plans/usability-wave-1.md` (ground rules and orientation still apply),
`app/src/lib.rs` (the `App` struct, `press`, `release`, `pitches_for_raw`,
`key_down`, the main loop in `run`), `app/src/midi.rs`, `app/src/keys.rs`,
`app/src/keyboard_strip.rs` and `crates/engine/src/theory.rs` before
starting.

## Ground rules (same as wave 1, plus)

- Scope is the `app/` crate. No engine, chips, score, sf2 or mcp changes.
  Everything here is input handling: it ends in the existing
  `Command::NoteOn / NoteOff` and the existing recording path (`press` /
  `release` / `pending` / `take`). If something seems to need an engine
  change (pitch bend, live CC, sample loading), leave it out and say so.
- `midir` is already a dependency, gated `cfg(not(target_os = "android"))`.
  Keep the Android stub pattern of `midi.rs`: every function exists on both
  platforms, Android lists no ports.
- No new crates unless unavoidable. `rtrb` is available for rings.
- Android must keep compiling. Touch gets the on-screen pads (item 3); the
  numpad and MIDI parts simply do nothing there.
- Tests, clippy `-D warnings`, release build, one commit per item, commit
  trailer lines as in wave 1 (`Co-Authored-By: Claude Opus 5.5
  <noreply@anthropic.com>` is fine since that is who does the work, plus the
  `Claude-Session` line from the wave 1 plan). Screenshot check with
  `--screenshot out.ppm` at `--size 1280x800` (see wave 1 report) for any
  layout change.
- Final report as in wave 1: commits, left out, decisions, what the plan got
  wrong, and the touch behaviours for the Android README.

## Orientation: how live input works today

- A PC key goes `key_down(scancode)` → `note_down` → `pitches_for(sc)` →
  `press(HeldKey::Key(sc), pitches)`. `press` sends `Command::NoteOn` per
  pitch with `self.keymap.velocity`, and when recording live stores
  `pending[pitch] = (pos, vel)`; `release` sends `NoteOff` and moves the
  pending note into `take`. Step record is also in `press`. Touch uses
  `HeldKey::Finger(id)` through `touch_down` / `touch_up`.
- `pitches_for_raw(raw, snap)` applies scale lock (when `snap`) and chord
  mode, and bypasses both on a drum track.
- The main loop idles in `event_pump.wait_event_timeout(ms)` when nothing is
  busy. The MCP server wakes it by pushing an `Event::User` with a type id
  from `register_event()` (see the `chipsmith-mcp-wake` thread in `run`).
  MIDI input must wake the loop the same way, or notes arrive late.
- `held: HashMap<HeldKey, Vec<u8>>` keeps the loop busy while anything is
  down (`busy` includes `!app.held.is_empty()`).
- MIDI out lives in `midi.rs` (midir thread draining an rtrb ring). The port
  picker is in `ui.rs` `song_tab`, section "Output". Settings are in
  `settings.rs` (`midi_port`).
- Drum pitches are General MIDI numbers everywhere (kick 36, snare 38,
  closed hat 42, open hat 46...). `score::notes::drum_name(pitch)` names
  them; the chip kits map the same numbers.
- Machine facts: ALSA sequencer is available (`aconnect`, `aplaymidi`,
  `aseqdump` are installed). The only hardware MIDI device is the DOREMiDi
  USB interface, which is output only, so **test input through a virtual
  port**: midir on Linux implements `create_virtual` (trait
  `midir::os::unix::VirtualInput`).

## Item 1: MIDI input port

**`midi.rs`.** Add, in both the desktop and Android modules:

```rust
pub fn list_input_ports() -> Vec<String>;
pub struct MidiIn { pub name: String, /* connection(s) kept alive */ }
impl MidiIn {
    /// Open the input whose name contains `name`, or every input when `name`
    /// is "all". Received bytes are pushed to `tx` and `wake()` is called
    /// after each push.
    pub fn open(name: &str, tx: rtrb::Producer<MidiInMsg>, wake: Box<dyn Fn() + Send + Sync>) -> Result<MidiIn>;
    /// A virtual ALSA input port "Chipsmith in" that other apps and
    /// `aconnect` can route to. Same delivery as `open`.
    pub fn open_virtual(tx: ..., wake: ...) -> Result<MidiIn>;
}
/// Up to three bytes and the number that are valid (SysEx is ignored).
pub type MidiInMsg = ([u8; 3], u8);
```

Use `MidiInput::new("chipsmith")`, `input.ignore(Ignore::Sysex | Ignore::Time | Ignore::ActiveSense)`,
and `connect(&port, "chipsmith-in", callback, ())`. The callback runs on
midir's thread: copy the bytes into the ring, call `wake`. "all" opens one
connection per port and keeps every `MidiInputConnection` in a `Vec`.
Android: `list_input_ports` empty, `open` and `open_virtual` bail like the
out stub.

**Wake-up.** In `run`, build the wake closure from the same `register_event`
mechanism the MCP wake thread uses (factor the small `(EventSender, type id)`
pair into a helper so both use it; keep the MCP behaviour unchanged). The
pushed `Event::User` needs no payload; the UI thread drains the ring every
frame regardless of why it woke.

**App state and plumbing.**
- `App.midi_in: Option<MidiIn>`, `App.midi_in_rx: Option<rtrb::Consumer<MidiInMsg>>`,
  `App.midi_in_ports: Vec<String>`, `App.midi_in_activity: Option<Instant>`
  (last message time, for the indicator).
- `App::open_midi_in(&mut self, name: &str)` / `close_midi_in()`, mirroring
  the out functions, with status messages `MIDI in: <port>` / errors.
- `App::poll_midi_in(&mut self)` called every frame next to `poll_recording`
  (find where that is called in `run`): pops every message and calls
  `self.midi_message(bytes)` (item 2).
- On startup: always try `open_virtual` on desktop (so the port exists for
  `aconnect` and PipeWire; ignore failure silently), then open the saved
  `settings.midi_in_port` if non-empty. Keep both: the virtual port and the
  chosen hardware port can be open together (`midi_in` becomes a small
  struct holding both, or a `Vec<MidiIn>`; keep it simple).
- Settings: `midi_in_port` (string, "" = none, "all" = every port),
  `midi_ch10_drums: bool` (default true), persisted like the others.
- CLI: `--midi-in <name>` sets the port for this run (document it in the
  usage line next to `--midi-out`).

**UI.** In `song_tab`, a new `theme::section(ui, "Input")` above "Output":
a combo `MIDI in` with `none`, `all inputs`, each port, and a `⟳` rescan
button; a checkbox `Channel 10 plays the drum track` (item 2); a dim label
`Virtual port "Chipsmith in" is open` when it is, or the error otherwise.
In the status bar, right of the oct/vel controls, a small round indicator
that lights `ACCENT` for 120 ms after a MIDI message when any input is
open (`midi_in_activity`), dim grey otherwise; hover text names the open
ports. Request a repaint when it is lit so it goes out.

**Tests.** Pure parsing is tested in item 2; here add a test that
`MidiInMsg` ring + `poll_midi_in` path delivers a note to `press` (push a
note-on into the ring by hand with `App` built as in the existing tests,
call `poll_midi_in`, assert `held` contains `HeldKey::Midi(..)`). The
midir connection itself is not unit-tested.

**End-to-end check (do this, report the output).** Build release, run
`./target/release/chipsmith --demo nes --no-mcp` on `DISPLAY=:0` with the
env var `CHIPSMITH_MIDI_LOG=1` (add it: when set, `midi_message` prints
each message to stderr with its channel and type). In another shell:
`aconnect -l` must list a `Chipsmith in` client. Write a tiny Standard MIDI
File with a few note-on/offs (python3 stdlib, bytes by hand, or
`chipsmith --demo nes --save x.score` then export MIDI through the app is
not scriptable; prefer the hand-written SMF) and `aplaymidi -p "Chipsmith in" notes.mid`.
The app's stderr must show the messages. Kill the app afterwards.

## Item 2: MIDI message semantics

`App::midi_message(&mut self, msg: MidiInMsg)` and a pure
`fn parse_midi(bytes: &[u8]) -> Option<MidiEvent>` in a new `app/src/midi_in.rs`:

```rust
pub enum MidiEvent {
    NoteOn { ch: u8, key: u8, vel: u8 },   // vel 0 is reported as NoteOff
    NoteOff { ch: u8, key: u8 },
    Control { ch: u8, cc: u8, value: u8 },
    ProgramChange { ch: u8, program: u8 },
    Start, Continue, Stop,                  // 0xFA 0xFB 0xFC
    Other,
}
```

Behaviour:
- **Notes** go through the existing path with a new `HeldKey::Midi(u8)`
  (the key number; channels are not distinguished for holding). NoteOn:
  `press_with_vel(HeldKey::Midi(key), pitches_for_raw(key, true), vel)`.
  Add the velocity parameter to `press` (rename the existing to take
  `vel: u8` and have the keyboard call it with `self.keymap.velocity`).
  NoteOff releases. Also set `tut.keys_played = true`.
- **Target track.** The selected track, except when `midi_ch10_drums` is
  on and `ch == 9`: then the first percussion track of the song, if any.
  `press` currently uses `self.selected` for both the engine route and
  recording/step record. Add an explicit `track: usize` parameter to the
  internal press/release so the drum route records into the drum track
  while the user is editing another track. Make sure `pending`/`take`
  commit into the right track: today `commit_take` writes to
  `self.selected`; the cleanest fix is to store the track with each pending
  note (`pending: HashMap<u8, (Tick, u8, usize)>`, `take: Vec<(usize, Note)>`)
  and commit per track. Keep the existing tests passing.
- **Sustain (CC 64).** Value ≥ 64 holds: NoteOffs for sustained keys are
  deferred into `App.sustained: HashSet<u8>`; value < 64 releases them all.
  Pure logic in `midi_in.rs` (`SustainState`), tested.
- **CC 123 / CC 120** (all notes off / all sound off): `release_all()` plus
  `Command::Panic`.
- **Start / Continue** start playback if stopped (`toggle_play` semantics:
  Start also seeks to 0), **Stop** stops. Ignore when the message comes
  while recording count-in is running (check `countin`).
- **Program change, pitch bend, other CCs:** ignored (engine has no live
  CC path; note it in the report, not in code).
- Mod wheel and aftertouch are ignored too.

**Tests.** `parse_midi` on note on/off, running-status-free messages only
(midir delivers complete messages), realtime bytes, vel-0 note-on; sustain
state; channel 10 routing picks the drum track; a note-on while recording
live lands in `pending` with the message's velocity.

## Item 3: pads (numpad, on-screen, touch)

A pad controller: 16 pads that the numeric keypad plays on the desktop and
fingers play on the tablet. A pad is a sound, not a pitch, so the same pad
layout works for drums and for notes in key.

**Model, `app/src/pads.rs` (pure, tested).**

```rust
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PadSound {
    Drum(u8),            // GM drum pitch (36 kick, 38 snare, ...)
    Degree(i32),         // scale degree offset from the key's tonic: 0 = I, 1 = II, 7 = I an octave up, -1 = VII below
    Chord(i32),          // diatonic triad on that degree (uses theory::Key::chord)
    Note(u8),            // fixed MIDI pitch
    Empty,
}
pub struct PadBank { pub name: &'static str, pub pads: [PadSound; 16] }
pub struct Pads { pub bank: usize, pub banks: Vec<PadBank>, pub accent: bool, pub soft: bool }
```

Numpad scancodes to pad index, laid out like the physical keypad:
row 0 `Kp7 Kp8 Kp9 KpMinus`, row 1 `Kp4 Kp5 Kp6 KpPlus`, row 2 `Kp1 Kp2 Kp3 KpEnter`,
row 3 `Kp0 KpPeriod KpMultiply KpDivide` (index = row * 4 + col). `NumLockClear`
cycles the bank. Hold `KpPlus` = accent (velocity 127) and `KpMinus` = soft
(velocity 55) **instead of** those pads playing a sound, since the keypad
has no velocity. So pads 3 (`KpMinus`) and 7 (`KpPlus`) are modifiers in
every bank; draw them as such.

Built-in banks:
1. **Drums** (the default on a drum track): `Kp1` kick 36, `Kp2` snare 38,
   `Kp3` closed hat 42, `Kp4` low tom 45, `Kp5` mid tom 47, `Kp6` open hat 46,
   `Kp7` crash 49, `Kp8` high tom 50, `Kp9` ride 51, `Kp0` clap 39,
   `KpPeriod` rimshot 37, `KpEnter` cowbell 56, `KpMultiply` tambourine 54,
   `KpDivide` ride bell 53.
2. **Scale** (default on a melodic track): `Kp1..Kp9` degrees 0..8 (I to II
   an octave up), `Kp0` degree -7 (I below), `KpPeriod` degree -1 (VII below),
   `KpEnter` degree -3 (V below), `KpMultiply` degree 9, `KpDivide` degree 11.
   Degrees resolve with `theory::Key::step(tonic_pitch, steps)` from a tonic
   in the keymap's current octave (`keymap.base(false)` gives C of the
   current octave; use the key's tonic pitch class in that octave). No key
   set: C major.
3. **Chords**: `Kp1..Kp7` = `Chord(0..6)` (I to vii°), `Kp8` `Chord(7)`,
   `Kp9` `Chord(8)`, `Kp0` `Chord(-7)`, `KpPeriod` `Chord(-1)`, `KpEnter`
   `Chord(-3)`, `KpMultiply`/`KpDivide` empty.

`Pads::resolve(&self, pad: usize, key: Option<&Key>, base_octave_pitch: u8, percussion_track: bool) -> Vec<u8>`
returns the pitches to play. On a drum track a `Degree`/`Chord` pad plays
nothing (status: `Pads: switch to the Scale bank on a melodic track`); on a
melodic track a `Drum` pad plays nothing. The default bank follows the
selected track type until the user picks a bank by hand (`Pads.user_bank: bool`).

**Input.**
- `key_down`: before `note_down`, when `!ctrl` and the scancode is a keypad
  key, route to `pad_down(index)`; `key_up` likewise. `NumLockClear` cycles
  the bank. Pads use a new `HeldKey::Pad(u8)` so a pad and a piano key never
  collide. Velocity: `keymap.velocity`, or 127 / 55 with the modifiers held.
  Pads bypass scale lock (they are already in key) but `Degree` pads honour
  chord mode? No: chord mode is what the Chords bank is for; pads ignore
  `chord_mode`.
- Pads record and step-record exactly like keys (they go through `press`).
- Existing `Ctrl+Kp...` UI-scale shortcuts keep working (they take the
  `ctrl` branch first).

**On-screen pads.** A new bottom panel `pads` shown with `View > Pads`
(checkbox; persisted `show_pads`; on touch default **on** and the keyboard
strip default stays on too, stacked, pads above the piano). A 4×4 grid of
buttons, each at least 44 pt tall (64 on touch), labelled with the keypad key
in small dim text at the top-left and the sound name centred (`Kick`,
`I`, `ii`, `V`, `A4`...; roman numerals via `theory::Key::roman`). Lit with
the track colour while held (`held` contains `HeldKey::Pad(i)`), the
modifier pads drawn as toggles. A bank selector (`Drums · Scale · Chords`)
at the left edge, and `+ / −` for octave on the Scale and Chords banks.
Mouse: press and release play (`Sense::drag` like the keyboard strip). Touch:
register the pad rects in `App.pad_hits: Vec<(u8, Rect)>` and extend
`App::finger` so a finger landing on a pad plays `pad_down` and lifting
releases; several fingers at once must work (one `HeldKey::Finger` already
exists per finger: reuse it, with the pad's pitches). Pads and the piano
strip must not both claim one finger: pad rects are checked first.
- Right-click (long-press on touch) a pad: a menu to assign a sound:
  submenu of drums (every `drum_name`), degrees (I..VII, octave ±),
  chords, `Empty`. Edits write into the current bank; built-in banks become
  user-modified copies. Persist all banks in settings as one line
  `pads=<bank>:<16 comma-separated tokens>|...` with tokens like `d36`, `g0`,
  `c4`, `n60`, `-` (write a parser/writer in `pads.rs`, tested round-trip).
  A `Reset bank` entry restores the built-in layout.

**Tests.** keypad scancode → index mapping (all 16 + NumLock), drum bank
default pitches, Scale bank in A minor: `Kp1` = A, `Kp3` = C, `Kp8` = A an
octave up, `Kp0` = A below; Chords bank `Kp1` in C major = `[60, 64, 67]`
for the right octave; accent/soft velocities; settings round-trip; the
default bank follows the track type until `user_bank`.

## Item 4: note repeat (optional, do it if items 1–3 land cleanly)

Holding `KpDivide`... no: `KpDivide` is a pad. Use **`Shift` held with a
pad** on the desktop, and a `Repeat` toggle in the pads panel on touch:
while a pad is held with repeat active, it retriggers every grid step
(`quant.ticks()`) in time with the transport when playing (align to the
next step boundary using `status.position()`), or at the tempo's step rate
when stopped. Implement in a per-frame `poll_pads()`: for each held
repeating pad, if the position crossed a step boundary since the last
trigger, send `NoteOff` then `NoteOn` and, when recording live, close and
reopen the pending note so each hit is recorded. The loop is already busy
while anything is held, so the frame rate is adequate (check the FPS log
env var mentioned in `run` if unsure). Tests: a pure
`fn repeat_due(last: Tick, now: Tick, step: Tick) -> bool`.

## Item 5: docs

- F1 help: MIDI in, pads (keypad layout, NumLock bank, `+`/`−` accent/soft,
  Shift repeat), View > Pads.
- README: a "MIDI input" paragraph (ports, `all`, the virtual `Chipsmith in`
  port with an `aconnect` example, channel 10 to drums, sustain, Start/Stop)
  and a "Pads" paragraph. Update the Status list and the Keys paragraph.
- `SCOPE.md`: MIDI-in is no longer "designed but not built"; one line in
  the status paragraph is enough, do not rewrite the document.
- Tutorials: do not add one. Mention pads in the `first-beat` tutorial's
  "Play hi-hats live" step text only if it stays under 300 characters.

## Verification before the final report

1. `cargo test --workspace`, clippy `-D warnings`, `cargo build --release`.
2. The item 1 end-to-end check with `aplaymidi` to the virtual port, output
   quoted in the report.
3. Screenshots at 1280x800 with `View > Pads` on (use `--screenshot`; if a
   CLI flag is needed to show the pads for the screenshot, add
   `--pads` next to `--grid`), one on a drum track and one on a melodic
   track; look at them for clipped labels and transport wrapping.
4. `git status` clean, one commit per item.
