# Wave K: the last MIDI device leftovers, and the Check tab

Written 2026-11-04. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy`, never adb, never the Android repo, no
sudo, no git push, no `cargo clean`, decide instead of asking, additive
score-format changes only, commit per logical step with the trailers in
that file, append `## Report` here when done). Previous wave and its
report: `wave-i-midi-device-leftovers.md`; the rename since then is in
`wave-j-rename.md` (binary `retromusiclab`, env `RML_MIDI_LOG`, virtual
port "Retro Music Lab in").

**Never open a real MIDI port.** A DoReMidi cable on this PC drives a
hardware synth. Tests go through the `rtrb` ring (`Command::SetMidiOut`),
never `MidiOut::open`, never `--midi-out`; a Setup screenshot that needs a
port name uses one that does not exist.

## Why

These are the items `docs/plans/next-round.md` lists under "MIDI device
output" and "Platform and UI" after wave I. Each is small; together they
make the device path and the speakers agree, and the Check tab readable.

## What to build

1. **Chip tracks' pan on the speakers.** Today the pan lane and `pan=`
   move SoundFont tracks and every track on a MIDI device, but a chip
   track is not panned on the speakers: the rack (`crates/chips/src/rack.rs`)
   shares units between tracks and each unit mixes its voices in mono
   (only the Game Boy core has a per-voice `pan=l|r|c`). Make a chip
   track's pan audible: give a track whose pan is not centre (the track's
   `pan=` or a pan lane that is not flat) its own unit(s), never shared
   with another track, and pan that unit's mix at `render_add` with an
   equal-power law (centre = both at 1/√2 relative, so a centred song
   sounds exactly as today: regression test that a centred render is
   bit-identical before and after). The pan lane's value reaches the rack
   per block through the same path the device's CC 10 takes (find it in
   `crates/engine/src/sequencer.rs` where CC 10 is sent). In `strict: 1`
   (`Rack::accurate`) the hardware has one unit, so pan is not applied on
   the speakers; the checker says so as info when a strict song has a
   panned chip track. Fixed-size state only: the per-unit pan is a field,
   the per-track pan lives in the existing `live` array or next to it; keep
   `crates/engine/tests/audio_thread.rs` at zero allocations. The Game Boy
   core's own `pan=` keeps working on top. `--render` is the test bed: a
   score with one track at `pan=-100` renders with the right channel near
   silent.

2. **Device delay in milliseconds.** Setup tab > Output > Device delay is
   `auto (N ms)` / `0 ms` today (`settings.device_delay_off`,
   `Command::SetDeviceDelay(Option<u32>)`). Replace the two-way switch with
   a choice of `auto` or a millisecond value: a `DragValue` 0..=250 ms that
   appears when "custom" is chosen, saved as `device_delay=auto|<ms>`
   (`0` still parses as 0 ms, so old files keep their meaning). The engine
   converts ms to frames at the sample rate. Keep the hover text short: it
   should say the auto value is the audio buffer and that a larger value
   makes the device wait so it lines up with speakers that add their own
   latency (PipeWire, Bluetooth). Settings round-trip test.

3. **Section swaps to a percussion sound on a melodic track.** A section
   that swaps a melodic track's sound to a percussion chip sound plays the
   drum ladder keys on the track's melodic channel with its program. Send
   those events on channel 10 instead: compute the device channel per
   event next to `Event::dev_key` (`crates/engine/src/playable.rs`), so a
   note-on and its note-off go to the same channel and the `active` list
   and the device arps match on it. A test through the ring: a swap to a
   noise kit sound in bar 2 sends kick/snare on channel 10, bar 1 stays on
   the track's channel, and every note-off finds its note-on.

4. **Shared channels.** Tracks that share a device channel (two drum
   tracks on 10, more than 15 melodic tracks) get CC 7 / CC 10 from the
   first one and fold their own volume into velocity; their pan lane is
   not sent. MIDI cannot do better on one channel, so make it visible
   instead: the checker reports an info finding naming the two tracks and
   what is folded ("Drums 2 shares device channel 10 with Drums: its
   volume goes into velocity and its pan lane is not sent to the device"),
   only when the song has more than one track on a channel; and the
   Channels tab shows the shared channel number on both tracks. Manual
   line.

5. **`arpspeed=` as a note effect.** The checker lists it
   (`NOTE_EFFECTS` in `crates/engine/src/check.rs`) but neither the rack
   nor the device reads it; both use the sound's `arpspeed=`. Make a
   note's `arpspeed=` override the sound's for that note on the rack and
   on the device (`Arp::new` in `playable.rs` already takes the speed; the
   rack's note-on parses `arp=` per note, do the same for the speed).
   Format doc and the skill's `chips.md` get the one line that says a note
   may carry it. Test: a note with `arpspeed=1` on a sound with
   `arpspeed=3` steps every frame on both paths.

6. **The Check tab clips a two-line finding when compact.** The dock sizes
   the Check tab to `check_content_h` (`app/src/check_ui.rs`,
   `app/src/dock.rs`), measured from the scroll area's content, but a
   finding that wraps to two lines is measured after the wrap of the
   previous frame's width, and the first frame after a change or a resize
   shows it cut. Fix the measurement so the panel fits the wrapped
   findings (measure with the width the panel will have, or let the panel
   grow one more frame until the content fits, capped at `HEIGHT`), and
   when the panel is at its cap the last line must not be half visible:
   the scroll area shows whole rows. Verify with a song that produces at
   least one finding longer than the dock width at 1280x800 (a long track
   name does it) and a screenshot before and after. Also at the tablet
   geometry (`--scale 2 --size 1056x660`).

## Docs

`docs/manual.md`, the F1 list in `app/src/ui.rs`, `docs/score-format-v2.md`
and `skills/retromusiclab-score/chips.md` for item 5, `docs/mcp-tools.md`
only if a tool's output changes, `docs/plans/next-round.md` (delete what
lands, add anything new you leave out). The Android README is Carlos's.

## Report

(append here)

Wave K, built 2026-11-04 by an agent, unattended and silent (every launch
with `SDL_AUDIODRIVER=dummy` and a scratch `XDG_CONFIG_HOME`; no MIDI port
opened: the engine tests read the `rtrb` ring, the Setup screenshot names
`zz-no-such-port-zz`; no adb, the Android repo not touched).

### Commits

1. `a4057bb` rack: a chip track that is not centred plays on units of its
   own, panned on the speakers (item 1, with its docs).
2. `c6cba4d` setup: the device delay is auto or a custom number of
   milliseconds (item 2).
3. `fb8ce5c` device: a section swap to a percussion sound plays its drums
   on channel 10 (item 3).
4. `0d5c82c` check: name tracks that share a MIDI device channel; the
   Channels tab marks them (item 4).
5. `a57ea11` arp: a note's arpspeed= overrides the sound's on the chips and
   on the device (item 5).
6. `5343b43` check: the panel fits wrapped findings in the frame they
   change and stops at a whole row (item 6).
7. this report.

Tests: 270 in the workspace, all green (16 new or extended this wave); clippy
`-D warnings` clean on the host and `--lib --target aarch64-linux-android`;
release build; `--check` OK on every `skills/retromusiclab-score/examples/*.score`
(`dpcm-kit.score` has its two existing warnings: its `dpcm-kit.samples/`
WAVs are not in the repo). There is no `examples/` folder at the repo root.

### Decisions where the brief left room

- **Chip pan, who is panned.** `Route::panned` (built in
  `Playable::with_samples`): the track's `pan=` is not 0, or it has a pan
  lane with any point off 0 (a lane that is flat at 0 is centred). It is a
  per-song property, so a track whose lane crosses the centre keeps its own
  units for the whole song, and units never change hands while a note of
  the track sounds.
- **Rack.** `Unit::owner: Option<u16>` and `Unit::gain: [f32; 2]`;
  `Rack::pans: Vec<Option<f32>>` (256 entries, next to `live`, allocated in
  `new`), `Rack::scratch` (one 60 Hz frame, like `mix`).
  `set_track_pan(track, Some(p) | None)`, `track_pan`, `clear_track_pans`.
  `allocate` takes the owner: (1) a free voice in a unit with the same
  owner, (1b) an all-silent unit of another owner is taken over, (2) spawn
  a unit with that owner, (3) steal only among the same owner's units.
  With every track centred all owners are None and 1b never matches, so the
  allocation, the mix order and the samples are exactly as before.
  `render_add`: shared units render into `mix` as before; an owned unit
  renders into `scratch` and is added with gains ramped linearly over the
  chunk from the last chunk's gains to the current pan (no zipper on a
  lane). DC blockers and the limiter stay after the sum.
- **Pan law.** `pan_gains(p)`: angle (p+1)·π/4, gains cos/sin × √2, so the
  centre is exactly 1/1 (returned literally for p = 0) and hard left is
  √2/0 (+3 dB on one side, equal power). The limiter catches a hard-panned
  loud track.
- **Engine.** `Sequencer::rack_pans` at song swap (every panned track's pan
  at the playhead, the others cleared); `lanes()` updates a panned track
  with a lane every block, before the `shares_channel` skip (sharing a
  device channel does not matter to the speakers). Live keys of a panned
  track use its units too.
- **Strict.** `owner_for` returns None when `accurate`, so a strict song
  shares one unit and is centred; owned units left from a loose song are
  taken over when silent (a song swap silences everything). The checker
  says, as info, "track N "name": strict: 1 plays one real chip with one
  mono mix, so its pan is not applied on the speakers (a MIDI device still
  gets it)".
- **Bit-identical proof.** `centred_chip_songs_render_bit_identical_to_before_track_pan`
  hashes 3 s of the four chip demos with FNV over the sample bits; the
  hashes were taken with the old rack (stashed) before wiring the engine.
  Also every example score rendered for 12 s before and after: `cmp`
  identical WAVs.
- **Device delay.** `Settings::device_delay: Option<u32>` (None = auto),
  `device_delay=auto|<ms>`, 0..=250 (`MAX_DEVICE_DELAY_MS`), larger values
  clamped, anything unparsable is auto. `Command::SetDeviceDelay(Option<u32>)`
  now carries milliseconds; `Synths::device_delay` converts at the sample
  rate (25 ms = 1200 frames at 48 kHz). UI: "Device delay  [auto (5 ms)]
  [custom]", and with custom a second row "the device waits [40 ms]"
  (DragValue). Choosing custom starts at the rounded buffer. One shared
  hover text (`DEVICE_DELAY_HELP`).
- **Swap to a percussion sound.** `Event::dev_channel` next to `dev_key`
  (9 when a section swaps in a sound `gm_for_sound` calls percussion, else
  the track's channel). `DevNote` got `channel`; the `active` list and
  `Synths::note_off` carry a `DevKey { key, channel }`, so the note-off,
  stop, mute and the device arps (matched on channel) use the note-on's
  channel. On channel 10 the track's volume folds into velocity (as for a
  shared channel). No program change is sent for it.
- **Shared channels.** `playable::device_channels(song)` (routes without
  loading samples). The checker's text is the brief's: "Drums 2 shares
  device channel 10 with Drums: its volume goes into velocity and its pan
  lane is not sent to the device"; with no lane but a `pan=` it says "its
  pan= is not sent", with neither only the volume part. It points at the
  track (Go). Channels tab: `VoiceNote` carries the track now, the column
  shows that track's name (instead of the sound's users) and, for every
  track on a channel more than one track uses (the first one too, as the
  brief asked "both tracks"), an amber "MIDI ch 10 shared" line, with a
  hover sentence. Cached per document revision (`App::device_channels`).
- **arpspeed=.** `NoteEffects::arp_speed` in the rack (works with the
  note's `arp=` or the sound's), and `Arp::for_note` reads it for the
  device; at least 1.
- **Check panel.** `check_panel` records where each row ends; the body is
  the whole list up to `HEIGHT`, else the end of the last whole row that
  fits (`fit_rows`). When that differs from the height the panel was given
  this frame, it calls `ctx.request_discard`, so egui lays the frame out
  again at the right height (egui's default two passes) instead of showing
  the cut list until the next repaint. Test drives the real `dock_panel`
  in an `egui::Context` at 1600 then 420 points wide: the narrow frame
  takes two passes and ends at the wrapped height, the next frame takes
  one.

### Verified

- `--render` of a score with a NES track at `pan=-100` and a Game Boy
  track at `pan=100`: bar 1 left peak 7707, right exactly 0; bar 2 the
  right side carries the GB note (the left only the NES release tail).
  Engine tests: a `pan=-100` pulse is silent on the right while a centred
  triangle stays even, the same song strict is centred, a pan lane moves a
  pulse from left to right. Rack tests: own units, takeover of a silent
  unit, equal-power gains. `audio_thread.rs` now has two more panned chip
  tracks (`pan=-60` GB, `pan=30` kit) besides the arp track's lane: zero
  allocations.
- Ring tests: 100 ms and 25 ms device delays; a swap to a noise sound in
  bar 2 sends 36 38 36 on 10 with matching note-offs, bar 1 and 3 on the
  lead's channel, no program on 10, Stop releases a held drum on 10; a
  note's `arpspeed=1` on a sound with `arpspeed=3` steps every 1/60 s on
  the device and every frame on the chip.
- Screenshots (looked at): Setup > Output with Both and custom 40 ms at
  1280x800 and the tablet geometry; the Channels tab playing two kit
  tracks on 10 ("MIDI ch 10 shared" on Drums 2); the Check tab with a
  finding that wraps to two lines and six findings at frames 1, 2, 3 and
  40, at 1280x800 and `--scale 2 --size 1056x660`: whole rows, the wrapped
  finding complete from the first frame.

### Left out

- Nothing of the six items. Not done: a measured device delay (auto is
  still the nominal SDL buffer; next-round keeps it).
- The checker's "needs N chips" info does not count the extra units a
  panned track takes (it counts voices per chip, not per owner). In loose
  mode this is info only; left as is.
- A section that swaps a *drum* track (channel 10) to a melodic chip
  sound still plays it on 10; the brief only asked for the other way.

### What the brief got wrong or glossed

- "the first frame after a change or a resize shows it cut": a headless
  start does not show it (the first frame uses the full `HEIGHT`), and the
  cut came from egui not repainting after a frame laid out at the old
  height; the before/after screenshots at start look the same, the unit
  test is the reproduction.
- There is no `examples/*.score` at the repo root; only the skill's.
- The Channels tab is the chip channel view, not a per-track list; "shows
  the shared channel number on both tracks" became a line on the voices
  those tracks play, which needed the rack snapshot to carry the track.
- `Command::SetDeviceDelay` was in frames; it is milliseconds now (the
  only sender is the app, the engine test uses 0 and None, unchanged).

### What to try on the hardware

1. Speakers, headphones: give a chip track `pan=-60` in the track line, or
   draw a pan sweep on the NES lead (Pan, under Vol): it moves; other
   tracks stay where they were. Put `strict: 1` in the header: it centres,
   and Check song says why.
2. Game Boy song: a sound with `pan=r` on a track panned left goes quiet,
   one with `pan=l` stays: the GB per-voice pan still works inside.
3. Setup > Output > DOREMiDi, Also play on the speakers, Device delay
   custom: start at the buffer value and raise it until the synth and the
   speakers land together (Bluetooth headphones need 150-250 ms).
4. A song whose chorus section swaps the lead to the noise sound (`inst=`
   on the SECTION line): on the synth the chorus plays GM drums, the verse
   the lead program; stop in the middle: nothing hangs.
5. `skills/retromusiclab-score/examples/midi-device.score`: Check song now
   says Snare shares channel 10 with Noise; the Channels tab shows it on
   both while playing.
6. Write `arpspeed=1` on one note of the Arp chord track: that note
   arpeggiates three times faster, on the chip and on the synth.
7. Check song tab with a long track name: shrink the window; the panel
   grows with the wrap at once, and with many findings ends on a whole row.

