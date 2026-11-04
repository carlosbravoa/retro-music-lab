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
